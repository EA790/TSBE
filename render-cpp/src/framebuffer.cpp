// Software rasteriser implementation.
//
// The pipeline is deliberately the same shape as the GPU one:
//   model -> world -> clip -> (near clip) -> NDC -> screen
// so that a bug found in the reference path is a bug in the shader too, and the
// image tests compare like with like.

#include "tsbe/framebuffer.hpp"
#include "tsbe/pbr.hpp"

#include <algorithm>
#include <cstdio>
#include <limits>

namespace tsbe {

namespace {

inline float clamp01(float v) { return v < 0.0f ? 0.0f : (v > 1.0f ? 1.0f : v); }

inline std::uint8_t toByte(float v) {
  return static_cast<std::uint8_t>(clamp01(v) * 255.0f + 0.5f);
}

// Edge function for the screen-space triangle test. Positive means the sample
// is on the inside of the directed edge a->b for a CCW-ordered triangle.
inline float edgeFunction(float ax, float ay, float bx, float by, float px, float py) {
  return (bx - ax) * (py - ay) - (by - ay) * (px - ax);
}

// A clip-space vertex with the attributes the shader needs.
struct ClipVertex {
  Vec4 clip;
  Vec3 world;
  Vec3 normal;
  Vec2 uv;
};

ClipVertex lerpClip(const ClipVertex& a, const ClipVertex& b, float t) {
  ClipVertex out;
  out.clip = a.clip + (b.clip - a.clip) * t;
  out.world = lerp(a.world, b.world, t);
  out.normal = normalize(lerp(a.normal, b.normal, t));
  out.uv = a.uv + (b.uv - a.uv) * t;
  return out;
}

// Sutherland-Hodgman against the single near plane z >= -w. A scene the studio
// can author is small enough that clipping the other five planes would only
// cost time; the frustum cull already rejects whole meshes behind the near
// plane, and the far plane clips to the depth range rather than to geometry.
int clipNear(const ClipVertex* input, int count, ClipVertex* output) {
  if (count <= 0) return 0;
  int outCount = 0;
  for (int i = 0; i < count; ++i) {
    const ClipVertex& current = input[i];
    const ClipVertex& next = input[(i + 1) % count];
    const float dCurrent = current.clip.z + current.clip.w;
    const float dNext = next.clip.z + next.clip.w;
    const bool inCurrent = dCurrent >= 0.0f;
    const bool inNext = dNext >= 0.0f;
    if (inCurrent) output[outCount++] = current;
    if (inCurrent != inNext) {
      const float denom = dCurrent - dNext;
      const float t = std::fabs(denom) > kEpsilon ? dCurrent / denom : 0.0f;
      output[outCount++] = lerpClip(current, next, clamp01(t));
    }
  }
  return outCount;
}

}  // namespace

Rgba Rgba::fromLinear(const Vec3& linear, float alpha) {
  Rgba out;
  out.r = toByte(std::pow(clamp01(linear.x), 1.0f / 2.2f));
  out.g = toByte(std::pow(clamp01(linear.y), 1.0f / 2.2f));
  out.b = toByte(std::pow(clamp01(linear.z), 1.0f / 2.2f));
  out.a = toByte(alpha);
  return out;
}

Rgba Rgba::fromHex(std::uint32_t hex) {
  Rgba out;
  out.r = static_cast<std::uint8_t>((hex >> 16) & 0xFF);
  out.g = static_cast<std::uint8_t>((hex >> 8) & 0xFF);
  out.b = static_cast<std::uint8_t>(hex & 0xFF);
  out.a = 255;
  return out;
}

Framebuffer::Framebuffer(int width, int height)
    : width_(std::max(1, width)),
      height_(std::max(1, height)),
      colour_(static_cast<std::size_t>(std::max(1, width)) * static_cast<std::size_t>(std::max(1, height))),
      depth_(static_cast<std::size_t>(std::max(1, width)) * static_cast<std::size_t>(std::max(1, height)), 1.0f) {}

void Framebuffer::clear(const Rgba& colour) {
  std::fill(colour_.begin(), colour_.end(), colour);
  clearDepth();
}

void Framebuffer::clearDepth() {
  std::fill(depth_.begin(), depth_.end(), 1.0f);
}

bool Framebuffer::writePpm(const char* path) const {
  std::FILE* file = std::fopen(path, "wb");
  if (!file) return false;
  std::fprintf(file, "P6\n%d %d\n255\n", width_, height_);
  std::vector<std::uint8_t> row(static_cast<std::size_t>(width_) * 3);
  for (int y = 0; y < height_; ++y) {
    for (int x = 0; x < width_; ++x) {
      const Rgba& p = pixel(x, y);
      row[static_cast<std::size_t>(x) * 3 + 0] = p.r;
      row[static_cast<std::size_t>(x) * 3 + 1] = p.g;
      row[static_cast<std::size_t>(x) * 3 + 2] = p.b;
    }
    if (std::fwrite(row.data(), 1, row.size(), file) != row.size()) {
      std::fclose(file);
      return false;
    }
  }
  std::fclose(file);
  return true;
}

Vec3 Framebuffer::shade(const Vec3& albedo, const Vec3& normal, const Vec3& world, const Vec3& eye,
                        const Material& material, const Lighting& lighting,
                        float selected) const {
  const Vec3 n = normalize(normal);
  const Vec3 view = normalize(eye - world);

  Vec3 colour = pbrAmbient(n, view, albedo, material.metallic, material.roughness, lighting.ambient);
  colour += pbrDirect(n, view, normalize(-lighting.keyDirection),
                      lighting.keyColor * lighting.keyIntensity, albedo, material.metallic,
                      material.roughness);
  colour += pbrDirect(n, view, normalize(-lighting.fillDirection),
                      lighting.keyColor * lighting.fillAmount, albedo, material.metallic,
                      material.roughness);

  for (const PointLight& light : lighting.pointLights) {
    if (!light.enabled || light.intensity <= 0.0f) continue;
    const Vec3 toLight = light.position - world;
    const float distance = length(toLight);
    // A light sitting exactly on the surface has no meaningful direction.
    if (distance <= 1e-4f) continue;
    const Vec3 direction = toLight / distance;
    const Vec3 radiance =
        light.color * (light.intensity * pbrPointAttenuation(distance, light.range));
    colour += pbrDirect(n, view, direction, radiance, albedo, material.metallic,
                        material.roughness);
  }

  // A rim that follows the Fresnel curve reads as a highlight on a curved
  // surface instead of an outline; selection strengthens the same term.
  const float edge = std::pow(1.0f - std::max(0.0f, dot(n, view)), 3.0f);
  colour += lighting.accent * (edge * (lighting.fresnelStrength + selected * 0.9f));

  // Reinhard tone map with white at 1.0, then gamma. The GLSL shader carries
  // the identical expression; keep the two in step.
  const Vec3 mapped = colour / (colour + Vec3{1.0f, 1.0f, 1.0f});
  return Vec3{std::pow(clamp01(mapped.x), 1.0f / 2.2f), std::pow(clamp01(mapped.y), 1.0f / 2.2f),
              std::pow(clamp01(mapped.z), 1.0f / 2.2f)};
}

void Framebuffer::submitTriangle(const ClipVertexIn& a, const ClipVertexIn& b,
                                 const ClipVertexIn& c, const Material& material,
                                 const Lighting& lighting, const Vec3& eye, CullMode cull) {
  // The clipper works on the file-local ClipVertex; the public signature uses
  // the nested ClipVertexIn so the header does not leak the helper type.
  const ClipVertex input[3] = {
      ClipVertex{a.clip, a.world, a.normal, a.uv},
      ClipVertex{b.clip, b.world, b.normal, b.uv},
      ClipVertex{c.clip, c.world, c.normal, c.uv},
  };
  ClipVertex clipped[6];
  const int count = clipNear(input, 3, clipped);
  if (count < 3) return;

  auto toScreen = [&](const ClipVertex& v) {
    ScreenVertex out;
    const float invW = 1.0f / v.clip.w;
    out.invW = invW;
    out.x = (v.clip.x * invW * 0.5f + 0.5f) * static_cast<float>(width_);
    out.y = (0.5f - v.clip.y * invW * 0.5f) * static_cast<float>(height_);
    out.z = v.clip.z * invW * 0.5f + 0.5f;
    out.world = v.world;
    out.normal = v.normal;
    out.uv = v.uv;
    return out;
  };

  for (int i = 1; i + 1 < count; ++i) {
    ScreenVertex s0 = toScreen(clipped[0]);
    ScreenVertex s1 = toScreen(clipped[i]);
    ScreenVertex s2 = toScreen(clipped[i + 1]);

    // Screen space has y downward, so a front-facing (CCW in NDC) triangle has a
    // clockwise screen winding and a negative signed area.
    const float area = edgeFunction(s0.x, s0.y, s1.x, s1.y, s2.x, s2.y);
    if (std::fabs(area) < 1e-7f) continue;
    const bool frontFacing = area < 0.0f;
    if (cull == CullMode::Back && !frontFacing) {
      ++stats_.trianglesCulled;
      continue;
    }
    if (cull == CullMode::Front && frontFacing) {
      ++stats_.trianglesCulled;
      continue;
    }
    // Normalise winding so the fill loop's inside test is "all edges positive".
    // A front-facing triangle arrives with negative area in screen space (y is
    // flipped), so that is the case to swap; swapping the other way round would
    // hand `rasterise` a negative area and it would reject every triangle.
    if (area < 0.0f) std::swap(s1, s2);
    rasterise(s0, s1, s2, material, lighting, eye, frontFacing);
  }
}

void Framebuffer::rasterise(const ScreenVertex& a, const ScreenVertex& b, const ScreenVertex& c,
                            const Material& material, const Lighting& lighting, const Vec3& eye,
                            bool frontFacing) {
  const float area = edgeFunction(a.x, a.y, b.x, b.y, c.x, c.y);
  if (area <= 0.0f) return;

  const int minX = std::max(0, static_cast<int>(std::floor(std::min({a.x, b.x, c.x}))));
  const int maxX = std::min(width_ - 1, static_cast<int>(std::ceil(std::max({a.x, b.x, c.x}))));
  const int minY = std::max(0, static_cast<int>(std::floor(std::min({a.y, b.y, c.y}))));
  const int maxY = std::min(height_ - 1, static_cast<int>(std::ceil(std::max({a.y, b.y, c.y}))));
  if (minX > maxX || minY > maxY) return;

  const float invArea = 1.0f / area;

  for (int y = minY; y <= maxY; ++y) {
    const float py = static_cast<float>(y) + 0.5f;
    for (int x = minX; x <= maxX; ++x) {
      const float px = static_cast<float>(x) + 0.5f;
      const float w0 = edgeFunction(b.x, b.y, c.x, c.y, px, py) * invArea;
      const float w1 = edgeFunction(c.x, c.y, a.x, a.y, px, py) * invArea;
      const float w2 = edgeFunction(a.x, a.y, b.x, b.y, px, py) * invArea;
      // A tiny negative tolerance absorbs the rounding difference between the
      // edge functions at a shared edge, so adjacent triangles cannot crack.
      if (w0 < -1e-5f || w1 < -1e-5f || w2 < -1e-5f) continue;

      const float invW = w0 * a.invW + w1 * b.invW + w2 * c.invW;
      if (invW <= 0.0f) continue;
      // NDC depth is already divided, so it interpolates affinely in screen
      // space. Only camera-space attributes need the 1/w weighting below.
      const float z = w0 * a.z + w1 * b.z + w2 * c.z;
      if (z < 0.0f || z > 1.0f) continue;

      float& stored = depth(x, y);
      if (z >= stored) continue;
      stored = z;

      const Vec3 world = (a.world * (w0 * a.invW) + b.world * (w1 * b.invW) +
                          c.world * (w2 * c.invW)) / invW;
      const Vec3 normal = normalize((a.normal * (w0 * a.invW) + b.normal * (w1 * b.invW) +
                                     c.normal * (w2 * c.invW)) / invW);
      const Vec3 facing = frontFacing ? normal : normal * -1.0f;
      const Vec3 colour = shade(material.albedo, facing, world, eye, material, lighting, 0.0f);
      Rgba& out = pixel(x, y);
      out.r = toByte(colour.x);
      out.g = toByte(colour.y);
      out.b = toByte(colour.z);
      out.a = 255;
      ++stats_.fragmentsShaded;
      ++stats_.pixelsCovered;
    }
  }
}

void Framebuffer::drawMesh(const Mesh& mesh, const Mat4& model, const Camera& camera,
                           const Material& material, const Lighting& lighting, CullMode cull) {
  if (mesh.empty()) return;
  const Mat4 viewProjection = camera.viewProjection(aspect());
  const Mat4 normalMatrix = model.normalMatrix();
  const Vec3 eye = camera.eye();

  auto prepare = [&](const Vertex& vertex) {
    ClipVertexIn out;
    const Vec3 world = model.transformPoint(vertex.position);
    out.clip = viewProjection * Vec4(world, 1.0f);
    out.world = world;
    out.normal = normalize(normalMatrix.transformDirection(vertex.normal));
    out.uv = vertex.uv;
    return out;
  };

  for (std::size_t i = 0; i + 2 < mesh.indices.size(); i += 3) {
    ++stats_.trianglesSubmitted;
    ++stats_.trianglesDrawn;
    submitTriangle(prepare(mesh.vertices[mesh.indices[i]]),
                   prepare(mesh.vertices[mesh.indices[i + 1]]),
                   prepare(mesh.vertices[mesh.indices[i + 2]]), material, lighting, eye, cull);
  }
}

void Framebuffer::drawLine(const Vec3& a, const Vec3& b, const Rgba& colour,
                           const Mat4& viewProjection, float widthPixels) {
  const Vec4 ca = viewProjection * Vec4(a, 1.0f);
  const Vec4 cb = viewProjection * Vec4(b, 1.0f);
  float ax = 0.0f, ay = 0.0f, az = 0.0f;
  float bx = 0.0f, by = 0.0f, bz = 0.0f;
  bool aVisible = ca.w > kEpsilon;
  bool bVisible = cb.w > kEpsilon;
  if (aVisible) {
    ax = (ca.x / ca.w * 0.5f + 0.5f) * static_cast<float>(width_);
    ay = (0.5f - ca.y / ca.w * 0.5f) * static_cast<float>(height_);
    az = (ca.z / ca.w) * 0.5f + 0.5f;
  }
  if (bVisible) {
    bx = (cb.x / cb.w * 0.5f + 0.5f) * static_cast<float>(width_);
    by = (0.5f - cb.y / cb.w * 0.5f) * static_cast<float>(height_);
    bz = (cb.z / cb.w) * 0.5f + 0.5f;
  }

  // A line that crosses the near plane is clipped to it rather than dropped.
  if (aVisible != bVisible) {
    const float da = ca.z + ca.w;
    const float db = cb.z + cb.w;
    const float t = std::fabs(da - db) > kEpsilon ? da / (da - db) : 0.0f;
    const Vec4 clipped = ca + (cb - ca) * clamp01(t);
    if (clipped.w <= kEpsilon) return;
    const float cx = (clipped.x / clipped.w * 0.5f + 0.5f) * static_cast<float>(width_);
    const float cy = (0.5f - clipped.y / clipped.w * 0.5f) * static_cast<float>(height_);
    const float cz = (clipped.z / clipped.w) * 0.5f + 0.5f;
    if (aVisible) { bx = cx; by = cy; bz = cz; bVisible = true; }
    else { ax = cx; ay = cy; az = cz; aVisible = true; }
  }
  if (!aVisible || !bVisible) return;

  const float dx = bx - ax;
  const float dy = by - ay;
  const int steps = std::max(1, static_cast<int>(std::max(std::fabs(dx), std::fabs(dy)) * 1.5f));
  const float halfWidth = std::max(0.5f, widthPixels * 0.5f);
  for (int step = 0; step <= steps; ++step) {
    const float t = static_cast<float>(step) / static_cast<float>(steps);
    const float px = ax + dx * t;
    const float py = ay + dy * t;
    const float pz = az + (bz - az) * t;
    for (int oy = -static_cast<int>(halfWidth); oy <= static_cast<int>(halfWidth); ++oy) {
      for (int ox = -static_cast<int>(halfWidth); ox <= static_cast<int>(halfWidth); ++ox) {
        const int x = static_cast<int>(px) + ox;
        const int y = static_cast<int>(py) + oy;
        if (x < 0 || y < 0 || x >= width_ || y >= height_) continue;
        if (pz < 0.0f || pz > 1.0f) continue;
        if (pz > depth(x, y)) continue;
        pixel(x, y) = colour;
      }
    }
  }
}

}  // namespace tsbe
