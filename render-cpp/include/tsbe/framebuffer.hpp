#pragma once
// A CPU framebuffer and software rasteriser.
//
// Why this exists in a GPU renderer: it is the reference path. The viewport
// draws through WebGL2, but thumbnails, CI image tests and headless capture need
// to produce a pixel without a driver. Both paths share the same mesh data and
// the same lighting model, so a mismatch is a real bug rather than a style
// difference.
//
// Design notes:
//  - Colour is stored as 8-bit sRGB plus alpha, in row-major order from the top
//    left, which is the orientation a PNG encoder expects.
//  - Depth is a float buffer in [0, 1] with 0 at the near plane, matching the
//    NDC z that the projection matrix produces after the viewport transform.
//  - Triangles use the edge-function fill rule with a top-left tie break, so
//    adjacent triangles cannot leave a seam or draw a pixel twice.
//  - Interpolation is perspective-correct: 1/w and attribute/w are interpolated
//    linearly in screen space, then divided per pixel.

#include <cstdint>
#include <vector>

#include "tsbe/camera.hpp"
#include "tsbe/math.hpp"
#include "tsbe/mesh.hpp"

namespace tsbe {

struct Rgba {
  std::uint8_t r = 0;
  std::uint8_t g = 0;
  std::uint8_t b = 0;
  std::uint8_t a = 255;

  static Rgba fromLinear(const Vec3& linear, float alpha = 1.0f);
  static Rgba fromHex(std::uint32_t hex);
  // 0xRRGGBB packed, for cheap comparisons in tests.
  std::uint32_t packed() const {
    return (static_cast<std::uint32_t>(r) << 16) | (static_cast<std::uint32_t>(g) << 8) |
           static_cast<std::uint32_t>(b);
  }
};

struct Material {
  Vec3 albedo{0.46f, 0.46f, 0.50f};
  float metallic = 0.0f;
  float roughness = 0.6f;
};

// A local light with an inverse-square falloff and a smooth range cut-off.
//
// `intensity` is in the renderer's arbitrary radiometric unit; the same number
// in the CPU reference and the GPU uniform keeps the two paths comparable.
struct PointLight {
  Vec3 position{3.0f, 5.0f, 4.0f};
  Vec3 color{1.0f, 0.92f, 0.82f};
  float intensity = 12.0f;
  float range = 12.0f;
  bool enabled = true;
};

// A key directional light, a softer fill, a constant ambient term and any
// number of point lights. The studio scene starts with one of each; a scene
// with no point lights costs nothing extra in the shader loop.
struct Lighting {
  Vec3 keyDirection = normalize(Vec3{-0.45f, -0.82f, -0.36f});  // travel direction
  Vec3 keyColor{1.0f, 1.0f, 1.0f};
  float keyIntensity = 2.6f;
  Vec3 fillDirection = normalize(Vec3{0.5f, -0.3f, 0.6f});
  // Treated as a directional intensity, not a fraction: the fill is a real
  // second light so a rough surface reads as rough from both sides.
  float fillAmount = 0.55f;
  float ambient = 0.16f;
  std::vector<PointLight> pointLights;
  Vec3 accent{0.29f, 0.62f, 1.0f};
  float fresnelStrength = 0.05f;
};

enum class CullMode { None, Back, Front };

struct RenderStats {
  std::uint64_t trianglesSubmitted = 0;
  std::uint64_t trianglesDrawn = 0;
  std::uint64_t trianglesCulled = 0;
  std::uint64_t fragmentsShaded = 0;
  std::uint64_t pixelsCovered = 0;
};

class Framebuffer {
 public:
  Framebuffer(int width, int height);

  int width() const { return width_; }
  int height() const { return height_; }
  float aspect() const {
    return height_ > 0 ? static_cast<float>(width_) / static_cast<float>(height_) : 1.0f;
  }

  void clear(const Rgba& colour = Rgba{10, 10, 11, 255});
  // Fills the depth buffer with 1 (far) and leaves colour untouched.
  void clearDepth();

  // Direct pixel access. Bounds-checked in debug builds only; the rasteriser
  // clips before it reaches here.
  Rgba& pixel(int x, int y) { return colour_[static_cast<std::size_t>(y) * width_ + x]; }
  const Rgba& pixel(int x, int y) const {
    return colour_[static_cast<std::size_t>(y) * width_ + x];
  }
  float& depth(int x, int y) { return depth_[static_cast<std::size_t>(y) * width_ + x]; }
  float depth(int x, int y) const { return depth_[static_cast<std::size_t>(y) * width_ + x]; }

  const std::vector<Rgba>& colour() const { return colour_; }
  const std::vector<float>& depthBuffer() const { return depth_; }

  // Writes the colour buffer as a binary PPM (P6). Dependency-free and easy to
  // diff or convert; used by the image tests and the thumbnail tool.
  bool writePpm(const char* path) const;

  // Renders one mesh with the given model matrix. Returns the number of
  // triangles that passed culling, for the caller's stats.
  void drawMesh(const Mesh& mesh, const Mat4& model, const Camera& camera, const Material& material,
                const Lighting& lighting, CullMode cull = CullMode::Back);

  // A depth-tested screen-space line, used for the ground grid and the
  // selection wireframe.
  void drawLine(const Vec3& a, const Vec3& b, const Rgba& colour, const Mat4& viewProjection,
                float widthPixels = 1.0f);

  RenderStats& stats() { return stats_; }
  const RenderStats& stats() const { return stats_; }
  void resetStats() { stats_ = RenderStats{}; }

 private:
  // A vertex before clipping: clip space plus the attributes that are
  // interpolated in screen space afterwards.
  struct ClipVertexIn {
    Vec4 clip;
    Vec3 world;
    Vec3 normal;
    Vec2 uv;
  };

  struct ScreenVertex {
    float x = 0.0f;
    float y = 0.0f;
    float z = 0.0f;
    float invW = 0.0f;
    Vec3 world;
    Vec3 normal;
    Vec2 uv;
  };

  // Clips a triangle against the near plane in clip space, then emits one or two
  // screen-space triangles. Keeping this separate means the fill loop never
  // divides by a w at or behind zero.
  void submitTriangle(const ClipVertexIn& a, const ClipVertexIn& b, const ClipVertexIn& c,
                      const Material& material, const Lighting& lighting, const Vec3& eye,
                      CullMode cull);

  void rasterise(const ScreenVertex& a, const ScreenVertex& b, const ScreenVertex& c,
                 const Material& material, const Lighting& lighting, const Vec3& eye,
                 bool frontFacing);

  Vec3 shade(const Vec3& albedo, const Vec3& normal, const Vec3& world, const Vec3& eye,
             const Material& material, const Lighting& lighting, float selected) const;

  int width_;
  int height_;
  std::vector<Rgba> colour_;
  std::vector<float> depth_;
  RenderStats stats_;
};

}  // namespace tsbe
