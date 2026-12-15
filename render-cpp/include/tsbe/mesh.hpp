#pragma once
// Mesh storage and procedural primitives.
//
// A Mesh owns interleaved-free attribute arrays: positions, normals, uvs and a
// 32-bit index buffer. Vertices are plain floats so the data can be uploaded
// straight into a GL buffer or copied into a wasm heap without conversion.
//
// Every primitive returns a mesh with outward-facing triangles wound
// counter-clockwise when viewed from outside, which is what the viewport's
// GL_CULL_FACE/GL_CCW state expects.

#include <cstdint>
#include <string>
#include <vector>

#include "tsbe/math.hpp"

namespace tsbe {

struct Vertex {
  Vec3 position;
  Vec3 normal;
  Vec2 uv;
};

struct Mesh {
  std::string name;
  std::vector<Vertex> vertices;
  std::vector<std::uint32_t> indices;

  std::size_t vertexCount() const { return vertices.size(); }
  std::size_t triangleCount() const { return indices.size() / 3; }
  bool empty() const { return vertices.empty() || indices.empty(); }

  // Axis-aligned bounds in local space. Returns a unit box for an empty mesh so
  // callers that frame a camera on it still get a finite target.
  Aabb bounds() const {
    if (vertices.empty()) return Aabb{};
    Aabb box;
    box.minimum = Vec3{1e30f, 1e30f, 1e30f};
    box.maximum = Vec3{-1e30f, -1e30f, -1e30f};
    for (const Vertex& v : vertices) {
      box.minimum = min(box.minimum, v.position);
      box.maximum = max(box.maximum, v.position);
    }
    return box;
  }

  // Geometric area summed over triangles, in local units. Used by the studio's
  // sculpt budget readout and by tests that check primitive sizes.
  float surfaceArea() const {
    float total = 0.0f;
    for (std::size_t i = 0; i + 2 < indices.size(); i += 3) {
      const Vec3& a = vertices[indices[i]].position;
      const Vec3& b = vertices[indices[i + 1]].position;
      const Vec3& c = vertices[indices[i + 2]].position;
      total += 0.5f * length(cross(b - a, c - a));
    }
    return total;
  }

  // Recompute per-vertex normals by area-weighted face averaging. Imported OBJ
  // files often omit normals; this fills them in without needing a tangent
  // basis, which the lambert material does not use.
  void recomputeNormals() {
    for (Vertex& v : vertices) v.normal = Vec3{};
    for (std::size_t i = 0; i + 2 < indices.size(); i += 3) {
      Vertex& va = vertices[indices[i]];
      Vertex& vb = vertices[indices[i + 1]];
      Vertex& vc = vertices[indices[i + 2]];
      const Vec3 face = cross(vb.position - va.position, vc.position - va.position);
      va.normal += face;
      vb.normal += face;
      vc.normal += face;
    }
    for (Vertex& v : vertices) v.normal = normalize(v.normal);
  }

  void append(const Mesh& other, const Mat4& transform = Mat4::identity()) {
    const std::uint32_t offset = static_cast<std::uint32_t>(vertices.size());
    const Mat4 normalMatrix = transform.normalMatrix();
    vertices.reserve(vertices.size() + other.vertices.size());
    for (const Vertex& v : other.vertices) {
      Vertex out;
      out.position = transform.transformPoint(v.position);
      out.normal = normalize(normalMatrix.transformDirection(v.normal));
      out.uv = v.uv;
      vertices.push_back(out);
    }
    indices.reserve(indices.size() + other.indices.size());
    for (std::uint32_t index : other.indices) indices.push_back(index + offset);
  }
};

// Shared quad helper: appends two triangles with a flat normal.
inline void appendQuad(Mesh& mesh, const Vec3& a, const Vec3& b, const Vec3& c, const Vec3& d,
                       const Vec3& normal, const Vec2& uvA, const Vec2& uvB, const Vec2& uvC,
                       const Vec2& uvD) {
  const std::uint32_t base = static_cast<std::uint32_t>(mesh.vertices.size());
  mesh.vertices.push_back(Vertex{a, normal, uvA});
  mesh.vertices.push_back(Vertex{b, normal, uvB});
  mesh.vertices.push_back(Vertex{c, normal, uvC});
  mesh.vertices.push_back(Vertex{d, normal, uvD});
  mesh.indices.insert(mesh.indices.end(),
                      {base, base + 1, base + 2, base, base + 2, base + 3});
}

// A subdivided plane on XZ, centred at the origin, facing +Y.
inline Mesh makePlane(float width, float depth, int segments = 1) {
  Mesh mesh;
  mesh.name = "plane";
  const int steps = segments < 1 ? 1 : segments;
  const float hw = width * 0.5f;
  const float hd = depth * 0.5f;
  for (int z = 0; z <= steps; ++z) {
    for (int x = 0; x <= steps; ++x) {
      const float fx = static_cast<float>(x) / static_cast<float>(steps);
      const float fz = static_cast<float>(z) / static_cast<float>(steps);
      mesh.vertices.push_back(Vertex{Vec3{-hw + fx * width, 0.0f, -hd + fz * depth},
                                     Vec3{0.0f, 1.0f, 0.0f}, Vec2{fx, 1.0f - fz}});
    }
  }
  const int stride = steps + 1;
  for (int z = 0; z < steps; ++z) {
    for (int x = 0; x < steps; ++x) {
      const std::uint32_t i0 = static_cast<std::uint32_t>(z * stride + x);
      const std::uint32_t i1 = i0 + 1;
      const std::uint32_t i2 = i0 + static_cast<std::uint32_t>(stride);
      const std::uint32_t i3 = i2 + 1;
      // Wound so the face normal is +Y.
      mesh.indices.insert(mesh.indices.end(), {i0, i2, i1, i1, i2, i3});
    }
  }
  return mesh;
}

// Axis-aligned box centred at the origin. `segments` is per side; 1 gives 12
// triangles, matching the studio's default 2 m cube.
inline Mesh makeBox(float width, float height, float depth, int segments = 1) {
  Mesh mesh;
  mesh.name = "box";
  const float hx = width * 0.5f;
  const float hy = height * 0.5f;
  const float hz = depth * 0.5f;
  const int steps = segments < 1 ? 1 : segments;
  const int stride = steps + 1;

  auto face = [&](Vec3 origin, Vec3 uAxis, Vec3 vAxis, Vec3 normal) {
    for (int v = 0; v <= steps; ++v) {
      for (int u = 0; u <= steps; ++u) {
        const float fu = static_cast<float>(u) / static_cast<float>(steps);
        const float fv = static_cast<float>(v) / static_cast<float>(steps);
        const Vec3 p = origin + uAxis * fu + vAxis * fv;
        mesh.vertices.push_back(Vertex{p, normal, Vec2{fu, fv}});
      }
    }
    const std::uint32_t base = static_cast<std::uint32_t>(mesh.vertices.size()) -
                               static_cast<std::uint32_t>(stride * stride);
    for (int v = 0; v < steps; ++v) {
      for (int u = 0; u < steps; ++u) {
        const std::uint32_t i0 = base + static_cast<std::uint32_t>(v * stride + u);
        const std::uint32_t i1 = i0 + 1;
        const std::uint32_t i2 = i0 + static_cast<std::uint32_t>(stride);
        const std::uint32_t i3 = i2 + 1;
        // uAxis x vAxis is the face normal for every side, so (i0, i1, i2)
        // winds counter-clockwise seen from outside.
        mesh.indices.insert(mesh.indices.end(), {i0, i1, i2, i1, i3, i2});
      }
    }
  };

  face({-hx, hy, hz}, {width, 0, 0}, {0, 0, -depth}, {0, 1, 0});   // +Y
  face({-hx, -hy, -hz}, {width, 0, 0}, {0, 0, depth}, {0, -1, 0});  // -Y
  face({hx, -hy, hz}, {0, 0, -depth}, {0, height, 0}, {1, 0, 0});   // +X
  face({-hx, -hy, -hz}, {0, 0, depth}, {0, height, 0}, {-1, 0, 0}); // -X
  face({-hx, -hy, hz}, {width, 0, 0}, {0, height, 0}, {0, 0, 1});   // +Z
  face({hx, -hy, -hz}, {-width, 0, 0}, {0, height, 0}, {0, 0, -1}); // -Z
  return mesh;
}

// UV sphere with `rings` latitude bands and `segments` longitude slices.
inline Mesh makeSphere(float radius, int rings = 16, int segments = 24) {
  Mesh mesh;
  mesh.name = "sphere";
  const int r = rings < 2 ? 2 : rings;
  const int s = segments < 3 ? 3 : segments;
  for (int ring = 0; ring <= r; ++ring) {
    const float v = static_cast<float>(ring) / static_cast<float>(r);
    const float phi = v * kPi;
    for (int seg = 0; seg <= s; ++seg) {
      const float u = static_cast<float>(seg) / static_cast<float>(s);
      const float theta = u * 2.0f * kPi;
      const Vec3 normal{std::sin(phi) * std::cos(theta), std::cos(phi),
                        std::sin(phi) * std::sin(theta)};
      mesh.vertices.push_back(Vertex{normal * radius, normal, Vec2{u, 1.0f - v}});
    }
  }
  const int stride = s + 1;
  for (int ring = 0; ring < r; ++ring) {
    for (int seg = 0; seg < s; ++seg) {
      const std::uint32_t i0 = static_cast<std::uint32_t>(ring * stride + seg);
      const std::uint32_t i1 = i0 + 1;
      const std::uint32_t i2 = i0 + static_cast<std::uint32_t>(stride);
      const std::uint32_t i3 = i2 + 1;
      if (ring != 0) mesh.indices.insert(mesh.indices.end(), {i0, i1, i2});
      if (ring != r - 1) mesh.indices.insert(mesh.indices.end(), {i1, i3, i2});
    }
  }
  return mesh;
}

// Capped cylinder along Y, centred at the origin.
inline Mesh makeCylinder(float radius, float height, int segments = 24) {
  Mesh mesh;
  mesh.name = "cylinder";
  const int s = segments < 3 ? 3 : segments;
  const float half = height * 0.5f;
  for (int i = 0; i <= s; ++i) {
    const float u = static_cast<float>(i) / static_cast<float>(s);
    const float theta = u * 2.0f * kPi;
    const Vec3 n{std::cos(theta), 0.0f, std::sin(theta)};
    mesh.vertices.push_back(Vertex{Vec3{n.x * radius, half, n.z * radius}, n, Vec2{u, 0.0f}});
    mesh.vertices.push_back(Vertex{Vec3{n.x * radius, -half, n.z * radius}, n, Vec2{u, 1.0f}});
  }
  for (int i = 0; i < s; ++i) {
    const std::uint32_t top0 = static_cast<std::uint32_t>(i * 2);
    const std::uint32_t bot0 = top0 + 1;
    const std::uint32_t top1 = top0 + 2;
    const std::uint32_t bot1 = top0 + 3;
    mesh.indices.insert(mesh.indices.end(), {top0, top1, bot0, top1, bot1, bot0});
  }
  // Caps share the rim vertices through separate centres to keep normals flat.
  const std::uint32_t topCentre = static_cast<std::uint32_t>(mesh.vertices.size());
  mesh.vertices.push_back(Vertex{Vec3{0.0f, half, 0.0f}, Vec3{0, 1, 0}, Vec2{0.5f, 0.5f}});
  const std::uint32_t botCentre = topCentre + 1;
  mesh.vertices.push_back(Vertex{Vec3{0.0f, -half, 0.0f}, Vec3{0, -1, 0}, Vec2{0.5f, 0.5f}});
  const std::uint32_t rimTop = static_cast<std::uint32_t>(mesh.vertices.size());
  for (int i = 0; i <= s; ++i) {
    const float theta = (static_cast<float>(i) / static_cast<float>(s)) * 2.0f * kPi;
    const float cx = std::cos(theta) * radius;
    const float cz = std::sin(theta) * radius;
    mesh.vertices.push_back(Vertex{Vec3{cx, half, cz}, Vec3{0, 1, 0},
                                   Vec2{0.5f + cx / (2 * radius), 0.5f + cz / (2 * radius)}});
    mesh.vertices.push_back(Vertex{Vec3{cx, -half, cz}, Vec3{0, -1, 0},
                                   Vec2{0.5f + cx / (2 * radius), 0.5f - cz / (2 * radius)}});
  }
  for (int i = 0; i < s; ++i) {
    const std::uint32_t t0 = rimTop + static_cast<std::uint32_t>(i * 2);
    const std::uint32_t t1 = t0 + 2;
    const std::uint32_t b0 = t0 + 1;
    const std::uint32_t b1 = t0 + 3;
    mesh.indices.insert(mesh.indices.end(), {topCentre, t1, t0});
    mesh.indices.insert(mesh.indices.end(), {botCentre, b0, b1});
  }
  return mesh;
}

}  // namespace tsbe
