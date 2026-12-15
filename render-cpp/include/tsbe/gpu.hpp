#pragma once
// GPU backend selection and vertex-stream packing.
//
// The viewport in the web shell uses WebGL2. The desktop path needs the same
// scene on a real device, so this layer exposes three things:
//   1. probeGpu: a no-window look at Vulkan 1.3 / OpenGL/EGL availability.
//   2. buildGpuFrame: one interleaved buffer plus draw items, shared by every
//      backend and by the software reference.
//   3. renderWithGpu: OpenGL 3.2 drawing when the host has a current context,
//      otherwise the CPU rasteriser, with the reason recorded rather than
//      hidden.
//
// No GL or Vulkan headers are included: the libraries are loaded with dlopen so
// the renderer still builds on a machine with no development packages.

#include <cstdint>
#include <string>
#include <vector>

#include "tsbe/scene.hpp"

namespace tsbe {

enum class GpuApi : std::uint8_t { None = 0, OpenGl32 = 1, Vulkan13 = 2 };

struct GpuProbe {
  GpuApi api = GpuApi::None;
  std::string device;
  std::string version;
  std::string reason;

  bool available() const { return api != GpuApi::None; }
  std::string summary() const;
};

/// Enumerates a Vulkan device (preferring 1.3) or an EGL/OpenGL display.
/// Never creates a window and never throws.
GpuProbe probeGpu();

enum class GpuPath : std::uint8_t { Software = 0, OpenGl32 = 1, Vulkan13 = 2 };

/// 32 bytes: position, normal, uv. The layout is asserted by the tests and
/// matches the attribute offsets passed to glVertexAttribPointer.
struct GpuVertex {
  float position[3];
  float normal[3];
  float uv[2];
};

struct GpuDrawItem {
  std::uint32_t firstIndex = 0;
  std::uint32_t indexCount = 0;
  Mat4 model;
  Material material;
};

struct GpuFrame {
  std::vector<GpuVertex> vertices;
  std::vector<std::uint32_t> indices;
  std::vector<GpuDrawItem> draws;
  std::uint64_t triangleCount = 0;
};

/// Flattens every visible mesh into one vertex/index buffer. Local coordinates
/// stay local; the model matrix travels per draw, which is what a GPU wants.
GpuFrame buildGpuFrame(const Scene& scene);

const char* gpuVertexShader();
const char* gpuFragmentShader();

struct GpuRenderResult {
  GpuPath path = GpuPath::Software;
  RenderStats stats;
  /// Why the GPU path was not taken, or empty when it was.
  std::string note;
};

/// Draws the scene. `contextCurrent` may only be true when the caller has made
/// an OpenGL 3.2+ context current on this thread; without it the software
/// rasteriser runs, which is also the CI and headless path.
GpuRenderResult renderWithGpu(Framebuffer& target, const Scene& scene, const GpuProbe& probe,
                              bool contextCurrent = false);

}  // namespace tsbe
