#include "tsbe/gpu.hpp"

#include <dlfcn.h>

#include <algorithm>
#include <cstdio>
#include <cstring>
#include <string>

namespace tsbe {
namespace {

// --- dynamic loading -------------------------------------------------------
void* openLibrary(const char* const* names, std::size_t count) {
  for (std::size_t i = 0; i < count; ++i) {
    if (void* handle = dlopen(names[i], RTLD_NOW | RTLD_LOCAL)) return handle;
  }
  return nullptr;
}

template <typename Fn>
Fn symbol(void* handle, const char* name) {
  if (!handle) return nullptr;
  return reinterpret_cast<Fn>(dlsym(handle, name));
}

// --- minimal Vulkan declarations ------------------------------------------
// Only the prefix of VkPhysicalDeviceProperties is read. The driver writes the
// whole struct, so it is given a generously sized buffer instead of a short
// struct that would be overrun.
struct VkApplicationInfo {
  std::uint32_t sType;
  const void* pNext;
  const char* pApplicationName;
  std::uint32_t applicationVersion;
  const char* pEngineName;
  std::uint32_t engineVersion;
  std::uint32_t apiVersion;
};

struct VkInstanceCreateInfo {
  std::uint32_t sType;
  const void* pNext;
  std::uint32_t flags;
  const void* pApplicationInfo;
  std::uint32_t enabledLayerCount;
  const void* ppEnabledLayerNames;
  std::uint32_t enabledExtensionCount;
  const void* ppEnabledExtensionNames;
};

struct VkPropertiesPrefix {
  std::uint32_t apiVersion;
  std::uint32_t driverVersion;
  std::uint32_t vendorID;
  std::uint32_t deviceID;
  std::uint32_t deviceType;
  char deviceName[256];
};

constexpr std::uint32_t kStructureTypeApplicationInfo = 0;
constexpr std::uint32_t kStructureTypeInstanceCreateInfo = 1;
constexpr std::uint32_t kVulkanSuccess = 0;
constexpr std::uint32_t kVulkanApi13 = (1u << 22) | (3u << 12);

std::string vulkanVersion(std::uint32_t encoded) {
  const std::uint32_t major = encoded >> 22;
  const std::uint32_t minor = (encoded >> 12) & 0x3ffu;
  const std::uint32_t patch = encoded & 0xfffu;
  char text[48];
  std::snprintf(text, sizeof(text), "Vulkan %u.%u.%u", major, minor, patch);
  return text;
}

GpuProbe probeVulkan() {
  GpuProbe probe;
  const char* names[] = {"libvulkan.so.1", "libvulkan.so"};
  void* handle = openLibrary(names, 2);
  if (!handle) {
    probe.reason = "libvulkan.so.1 is not installed";
    return probe;
  }

  using CreateInstance = std::int32_t (*)(const VkInstanceCreateInfo*, const void*, void**);
  using EnumerateDevices = std::int32_t (*)(void*, std::uint32_t*, void**);
  using DeviceProperties = void (*)(void*, void*);
  using DestroyInstance = void (*)(void*, const void*);

  auto create = symbol<CreateInstance>(handle, "vkCreateInstance");
  auto enumerate = symbol<EnumerateDevices>(handle, "vkEnumeratePhysicalDevices");
  auto properties = symbol<DeviceProperties>(handle, "vkGetPhysicalDeviceProperties");
  auto destroy = symbol<DestroyInstance>(handle, "vkDestroyInstance");
  if (!create || !enumerate || !properties) {
    probe.reason = "libvulkan.so.1 is present but lacks the instance API";
    dlclose(handle);
    return probe;
  }

  VkApplicationInfo app{};
  app.sType = kStructureTypeApplicationInfo;
  app.pApplicationName = "TSBE Studio";
  app.applicationVersion = 1;
  app.pEngineName = "TSBE";
  app.engineVersion = 1;
  app.apiVersion = kVulkanApi13;

  VkInstanceCreateInfo info{};
  info.sType = kStructureTypeInstanceCreateInfo;
  info.pApplicationInfo = &app;

  void* instance = nullptr;
  const std::int32_t created = create(&info, nullptr, &instance);
  if (created != kVulkanSuccess || instance == nullptr) {
    probe.reason = "Vulkan instance creation failed (code " + std::to_string(created) + ")";
    dlclose(handle);
    return probe;
  }

  std::uint32_t count = 0;
  if (enumerate(instance, &count, nullptr) != kVulkanSuccess || count == 0) {
    probe.reason = "no Vulkan physical device (the sandbox has no /dev/dri)";
    if (destroy) destroy(instance, nullptr);
    dlclose(handle);
    return probe;
  }

  std::vector<void*> devices(count, nullptr);
  if (enumerate(instance, &count, devices.data()) != kVulkanSuccess) {
    probe.reason = "Vulkan device enumeration failed";
    if (destroy) destroy(instance, nullptr);
    dlclose(handle);
    return probe;
  }

  void* best = nullptr;
  std::uint32_t bestApi = 0;
  std::string bestName;
  for (void* device : devices) {
    if (!device) continue;
    alignas(16) unsigned char raw[4096]{};
    properties(device, raw);
    const auto* prefix = reinterpret_cast<const VkPropertiesPrefix*>(raw);
    if (best == nullptr || prefix->apiVersion > bestApi) {
      best = device;
      bestApi = prefix->apiVersion;
      bestName = prefix->deviceName;
    }
  }

  if (best == nullptr) {
    probe.reason = "Vulkan returned no usable device";
  } else {
    probe.api = bestApi >= kVulkanApi13 ? GpuApi::Vulkan13 : GpuApi::OpenGl32;
    probe.device = bestName;
    probe.version = vulkanVersion(bestApi);
    if (bestApi < kVulkanApi13) {
      probe.reason = "device reports " + probe.version + ", below the 1.3 target";
      probe.api = GpuApi::None;
    }
  }

  if (destroy) destroy(instance, nullptr);
  dlclose(handle);
  return probe;
}

GpuProbe probeEgl() {
  GpuProbe probe;
  const char* eglNames[] = {"libEGL.so.1", "libEGL.so"};
  void* egl = openLibrary(eglNames, 2);
  if (!egl) {
    probe.reason = "no Vulkan device and no libEGL display";
    return probe;
  }

  using GetProc = void* (*)(const char*);
  using GetPlatformDisplay = void* (*)(std::uint32_t, void*, const std::int32_t*);
  using Initialize = std::uint32_t (*)(void*, std::int32_t*, std::int32_t*);
  using QueryString = const char* (*)(void*, std::int32_t);
  using Terminate = std::uint32_t (*)(void*);

  auto getProc = symbol<GetProc>(egl, "eglGetProcAddress");
  auto initialize = symbol<Initialize>(egl, "eglInitialize");
  auto query = symbol<QueryString>(egl, "eglQueryString");
  auto terminate = symbol<Terminate>(egl, "eglTerminate");
  GetPlatformDisplay getPlatform = nullptr;
  if (getProc) getPlatform = reinterpret_cast<GetPlatformDisplay>(
      getProc("eglGetPlatformDisplayEXT"));
  if (!getPlatform || !initialize || !query) {
    probe.reason = "libEGL is present but cannot create a surfaceless display";
    dlclose(egl);
    return probe;
  }

  constexpr std::uint32_t kSurfacelessMesa = 0x31dd;
  constexpr std::int32_t kEglVersion = 0x3054;
  void* display = getPlatform(kSurfacelessMesa, nullptr, nullptr);
  if (!display) {
    probe.reason = "EGL has no surfaceless platform";
    dlclose(egl);
    return probe;
  }
  std::int32_t major = 0;
  std::int32_t minor = 0;
  if (initialize(display, &major, &minor) == 0) {
    probe.reason = "EGL display could not be initialised";
    dlclose(egl);
    return probe;
  }

  const char* version = query(display, kEglVersion);
  probe.api = GpuApi::OpenGl32;
  probe.device = "EGL surfaceless";
  probe.version = version ? version : "EGL";
  if (terminate) terminate(display);
  dlclose(egl);
  return probe;
}

// --- OpenGL 3.2 ------------------------------------------------------------
using GlEnum = unsigned int;
using GlUint = unsigned int;
using GlInt = int;
using GlSizei = int;
using GlFloat = float;
using GlSizeiptr = std::ptrdiff_t;
using GlChar = char;

struct Gl {
  GlEnum (*getError)() = nullptr;
  const unsigned char* (*getString)(GlEnum) = nullptr;
  void (*genVertexArrays)(GlSizei, GlUint*) = nullptr;
  void (*bindVertexArray)(GlUint) = nullptr;
  void (*deleteVertexArrays)(GlSizei, const GlUint*) = nullptr;
  void (*genBuffers)(GlSizei, GlUint*) = nullptr;
  void (*bindBuffer)(GlEnum, GlUint) = nullptr;
  void (*bufferData)(GlEnum, GlSizeiptr, const void*, GlEnum) = nullptr;
  void (*deleteBuffers)(GlSizei, const GlUint*) = nullptr;
  void (*enableVertexAttribArray)(GlUint) = nullptr;
  void (*vertexAttribPointer)(GlUint, GlInt, GlEnum, unsigned char, GlSizei, const void*) = nullptr;
  GlUint (*createShader)(GlEnum) = nullptr;
  void (*shaderSource)(GlUint, GlSizei, const GlChar* const*, const GlInt*) = nullptr;
  void (*compileShader)(GlUint) = nullptr;
  void (*getShaderiv)(GlUint, GlEnum, GlInt*) = nullptr;
  GlUint (*createProgram)() = nullptr;
  void (*attachShader)(GlUint, GlUint) = nullptr;
  void (*bindAttribLocation)(GlUint, GlUint, const GlChar*) = nullptr;
  void (*linkProgram)(GlUint) = nullptr;
  void (*getProgramiv)(GlUint, GlEnum, GlInt*) = nullptr;
  void (*useProgram)(GlUint) = nullptr;
  void (*bindFragDataLocation)(GlUint, GlUint, const GlChar*) = nullptr;
  GlInt (*getUniformLocation)(GlUint, const GlChar*) = nullptr;
  void (*uniformMatrix4fv)(GlInt, GlSizei, unsigned char, const GlFloat*) = nullptr;
  void (*uniform3f)(GlInt, GlFloat, GlFloat, GlFloat) = nullptr;
  void (*uniform3fv)(GlInt, GlSizei, const GlFloat*) = nullptr;
  void (*uniform1f)(GlInt, GlFloat) = nullptr;
  void (*uniform1fv)(GlInt, GlSizei, const GlFloat*) = nullptr;
  void (*uniform1i)(GlInt, GlInt) = nullptr;
  void (*viewport)(GlInt, GlInt, GlSizei, GlSizei) = nullptr;
  void (*enable)(GlEnum) = nullptr;
  void (*cullFace)(GlEnum) = nullptr;
  void (*frontFace)(GlEnum) = nullptr;
  void (*depthFunc)(GlEnum) = nullptr;
  void (*clearColor)(GlFloat, GlFloat, GlFloat, GlFloat) = nullptr;
  void (*clear)(GlUint) = nullptr;
  void (*drawElements)(GlEnum, GlSizei, GlEnum, const void*) = nullptr;
  void (*readPixels)(GlInt, GlInt, GlSizei, GlSizei, GlEnum, GlEnum, void*) = nullptr;
  void (*deleteShader)(GlUint) = nullptr;
  void (*deleteProgram)(GlUint) = nullptr;
};

bool loadGl(Gl& gl) {
  const char* names[] = {"libGL.so.1", "libGL.so"};
  void* handle = openLibrary(names, 2);
  if (!handle) return false;

#define TSBE_GL(field, name) gl.field = symbol<decltype(gl.field)>(handle, name)
  TSBE_GL(getError, "glGetError");
  TSBE_GL(getString, "glGetString");
  TSBE_GL(genVertexArrays, "glGenVertexArrays");
  TSBE_GL(bindVertexArray, "glBindVertexArray");
  TSBE_GL(deleteVertexArrays, "glDeleteVertexArrays");
  TSBE_GL(genBuffers, "glGenBuffers");
  TSBE_GL(bindBuffer, "glBindBuffer");
  TSBE_GL(bufferData, "glBufferData");
  TSBE_GL(deleteBuffers, "glDeleteBuffers");
  TSBE_GL(enableVertexAttribArray, "glEnableVertexAttribArray");
  TSBE_GL(vertexAttribPointer, "glVertexAttribPointer");
  TSBE_GL(createShader, "glCreateShader");
  TSBE_GL(shaderSource, "glShaderSource");
  TSBE_GL(compileShader, "glCompileShader");
  TSBE_GL(getShaderiv, "glGetShaderiv");
  TSBE_GL(createProgram, "glCreateProgram");
  TSBE_GL(attachShader, "glAttachShader");
  TSBE_GL(bindAttribLocation, "glBindAttribLocation");
  TSBE_GL(linkProgram, "glLinkProgram");
  TSBE_GL(getProgramiv, "glGetProgramiv");
  TSBE_GL(useProgram, "glUseProgram");
  TSBE_GL(bindFragDataLocation, "glBindFragDataLocation");
  TSBE_GL(getUniformLocation, "glGetUniformLocation");
  TSBE_GL(uniformMatrix4fv, "glUniformMatrix4fv");
  TSBE_GL(uniform3f, "glUniform3f");
  TSBE_GL(uniform3fv, "glUniform3fv");
  TSBE_GL(uniform1i, "glUniform1i");
  TSBE_GL(uniform1f, "glUniform1f");
  TSBE_GL(uniform1fv, "glUniform1fv");
  TSBE_GL(viewport, "glViewport");
  TSBE_GL(enable, "glEnable");
  TSBE_GL(cullFace, "glCullFace");
  TSBE_GL(frontFace, "glFrontFace");
  TSBE_GL(depthFunc, "glDepthFunc");
  TSBE_GL(clearColor, "glClearColor");
  TSBE_GL(clear, "glClear");
  TSBE_GL(drawElements, "glDrawElements");
  TSBE_GL(readPixels, "glReadPixels");
  TSBE_GL(deleteShader, "glDeleteShader");
  TSBE_GL(deleteProgram, "glDeleteProgram");
#undef TSBE_GL

  return gl.createShader && gl.createProgram && gl.drawElements && gl.readPixels;
}

constexpr GlEnum kArrayBuffer = 0x8892;
constexpr GlEnum kElementArrayBuffer = 0x8893;
constexpr GlEnum kStaticDraw = 0x88e4;
constexpr GlEnum kFloat = 0x1406;
constexpr GlEnum kUnsignedInt = 0x1405;
constexpr GlEnum kTriangles = 0x0004;
constexpr GlEnum kVertexShader = 0x8b31;
constexpr GlEnum kFragmentShader = 0x8b30;
constexpr GlEnum kCompileStatus = 0x8b81;
constexpr GlEnum kLinkStatus = 0x8b82;
constexpr GlEnum kRgba = 0x1908;
constexpr GlEnum kUnsignedByte = 0x1401;
constexpr GlEnum kDepthTest = 0x0b71;
constexpr GlEnum kCullFace = 0x0b44;
constexpr GlEnum kBack = 0x0405;
constexpr GlEnum kCcw = 0x0901;
constexpr GlEnum kLess = 0x0201;
constexpr GlEnum kColorBufferBit = 0x4000;
constexpr GlEnum kDepthBufferBit = 0x0100;

GlUint compile(Gl& gl, GlEnum type, const char* source) {
  GlUint shader = gl.createShader(type);
  if (!shader) return 0;
  gl.shaderSource(shader, 1, &source, nullptr);
  gl.compileShader(shader);
  GlInt ok = 0;
  gl.getShaderiv(shader, kCompileStatus, &ok);
  if (!ok) {
    std::fprintf(stderr, "tsbe: GPU shader failed to compile\n");
    gl.deleteShader(shader);
    return 0;
  }
  return shader;
}

/// Draws with a context the host made current. Returns false if the context is
/// not usable, so the caller can fall back without crashing.
bool renderOpenGl(const GpuFrame& frame, Framebuffer& target, const Scene& scene,
                  RenderStats& stats) {
  Gl gl;
  if (!loadGl(gl)) return false;
  // A missing context answers null here; GL entry points after this would be
  // unsafe, so this is the gate for the whole path.
  if (gl.getString(0x1f02) == nullptr) return false;

  const GlUint vertexShader = compile(gl, kVertexShader, gpuVertexShader());
  const GlUint fragmentShader = compile(gl, kFragmentShader, gpuFragmentShader());
  if (!vertexShader || !fragmentShader) {
    if (vertexShader) gl.deleteShader(vertexShader);
    if (fragmentShader) gl.deleteShader(fragmentShader);
    return false;
  }

  const GlUint program = gl.createProgram();
  gl.attachShader(program, vertexShader);
  gl.attachShader(program, fragmentShader);
  gl.bindAttribLocation(program, 0, "aPosition");
  gl.bindAttribLocation(program, 1, "aNormal");
  gl.bindAttribLocation(program, 2, "aUv");
  gl.bindFragDataLocation(program, 0, "fragColor");
  gl.linkProgram(program);
  GlInt linked = 0;
  gl.getProgramiv(program, kLinkStatus, &linked);
  gl.deleteShader(vertexShader);
  gl.deleteShader(fragmentShader);
  if (!linked) {
    gl.deleteProgram(program);
    return false;
  }

  GlUint vao = 0;
  GlUint vbo = 0;
  GlUint ibo = 0;
  gl.genVertexArrays(1, &vao);
  gl.bindVertexArray(vao);
  gl.genBuffers(1, &vbo);
  gl.bindBuffer(kArrayBuffer, vbo);
  gl.bufferData(kArrayBuffer,
                static_cast<GlSizeiptr>(frame.vertices.size() * sizeof(GpuVertex)),
                frame.vertices.data(), kStaticDraw);
  gl.genBuffers(1, &ibo);
  gl.bindBuffer(kElementArrayBuffer, ibo);
  gl.bufferData(kElementArrayBuffer,
                static_cast<GlSizeiptr>(frame.indices.size() * sizeof(std::uint32_t)),
                frame.indices.data(), kStaticDraw);

  constexpr GlSizei stride = static_cast<GlSizei>(sizeof(GpuVertex));
  gl.enableVertexAttribArray(0);
  gl.vertexAttribPointer(0, 3, kFloat, 0, stride, nullptr);
  gl.enableVertexAttribArray(1);
  gl.vertexAttribPointer(1, 3, kFloat, 0, stride,
                         reinterpret_cast<const void*>(3 * sizeof(float)));
  gl.enableVertexAttribArray(2);
  gl.vertexAttribPointer(2, 2, kFloat, 0, stride,
                         reinterpret_cast<const void*>(6 * sizeof(float)));

  gl.viewport(0, 0, target.width(), target.height());
  gl.enable(kDepthTest);
  gl.enable(kCullFace);
  gl.cullFace(kBack);
  gl.frontFace(kCcw);
  gl.depthFunc(kLess);
  gl.clearColor(10.0f / 255.0f, 10.0f / 255.0f, 11.0f / 255.0f, 1.0f);
  gl.clear(kColorBufferBit | kDepthBufferBit);

  gl.useProgram(program);
  const Mat4 viewProjection = scene.camera.viewProjection(target.aspect());
  gl.uniformMatrix4fv(gl.getUniformLocation(program, "uViewProjection"), 1, 0,
                      viewProjection.m);
  const Lighting& light = scene.lighting;
  const Vec3 eye = scene.camera.eye();
  gl.uniform3f(gl.getUniformLocation(program, "uEye"), eye.x, eye.y, eye.z);
  gl.uniform3f(gl.getUniformLocation(program, "uKeyDir"), light.keyDirection.x,
               light.keyDirection.y, light.keyDirection.z);
  gl.uniform3f(gl.getUniformLocation(program, "uKeyColor"), light.keyColor.x, light.keyColor.y,
               light.keyColor.z);
  gl.uniform1f(gl.getUniformLocation(program, "uKeyIntensity"), light.keyIntensity);
  gl.uniform3f(gl.getUniformLocation(program, "uFillDir"), light.fillDirection.x,
               light.fillDirection.y, light.fillDirection.z);
  gl.uniform1f(gl.getUniformLocation(program, "uFillAmount"), light.fillAmount);
  gl.uniform1f(gl.getUniformLocation(program, "uAmbient"), light.ambient);
  gl.uniform3f(gl.getUniformLocation(program, "uAccent"), light.accent.x, light.accent.y,
               light.accent.z);
  gl.uniform1f(gl.getUniformLocation(program, "uFresnelStrength"), light.fresnelStrength);

  // Pack up to four point lights. The shader loops a constant four times and
  // breaks at the count, which every GL 3.2 driver accepts.
  constexpr int kMaxPointLights = 4;
  GlFloat positions[kMaxPointLights * 3] = {0.0f};
  GlFloat colors[kMaxPointLights * 3] = {0.0f};
  GlFloat intensities[kMaxPointLights] = {0.0f};
  GlFloat ranges[kMaxPointLights] = {1.0f, 1.0f, 1.0f, 1.0f};
  int pointCount = 0;
  for (const PointLight& point : light.pointLights) {
    if (pointCount >= kMaxPointLights) break;
    if (!point.enabled || point.intensity <= 0.0f) continue;
    const int i = pointCount++;
    positions[i * 3 + 0] = point.position.x;
    positions[i * 3 + 1] = point.position.y;
    positions[i * 3 + 2] = point.position.z;
    colors[i * 3 + 0] = point.color.x;
    colors[i * 3 + 1] = point.color.y;
    colors[i * 3 + 2] = point.color.z;
    intensities[i] = point.intensity;
    ranges[i] = point.range > 0.0f ? point.range : 1.0f;
  }
  if (gl.uniform1i) gl.uniform1i(gl.getUniformLocation(program, "uPointCount"), pointCount);
  if (gl.uniform3fv) {
    gl.uniform3fv(gl.getUniformLocation(program, "uPointPosition[0]"), kMaxPointLights,
                  positions);
    gl.uniform3fv(gl.getUniformLocation(program, "uPointColor[0]"), kMaxPointLights, colors);
  }
  if (gl.uniform1fv) {
    gl.uniform1fv(gl.getUniformLocation(program, "uPointIntensity[0]"), kMaxPointLights,
                  intensities);
    gl.uniform1fv(gl.getUniformLocation(program, "uPointRange[0]"), kMaxPointLights, ranges);
  }

  for (const GpuDrawItem& draw : frame.draws) {
    gl.uniformMatrix4fv(gl.getUniformLocation(program, "uModel"), 1, 0, draw.model.m);
    gl.uniform3f(gl.getUniformLocation(program, "uAlbedo"), draw.material.albedo.x,
                 draw.material.albedo.y, draw.material.albedo.z);
    gl.uniform1f(gl.getUniformLocation(program, "uMetallic"), draw.material.metallic);
    gl.uniform1f(gl.getUniformLocation(program, "uRoughness"), draw.material.roughness);
    gl.drawElements(kTriangles, static_cast<GlSizei>(draw.indexCount), kUnsignedInt,
                    reinterpret_cast<const void*>(
                        static_cast<std::size_t>(draw.firstIndex) * sizeof(std::uint32_t)));
    stats.trianglesSubmitted += draw.indexCount / 3;
    stats.trianglesDrawn += draw.indexCount / 3;
  }

  std::vector<unsigned char> pixels(static_cast<std::size_t>(target.width()) *
                                    static_cast<std::size_t>(target.height()) * 4);
  gl.readPixels(0, 0, target.width(), target.height(), kRgba, kUnsignedByte, pixels.data());
  // GL's origin is bottom-left; Framebuffer is top-left.
  for (int y = 0; y < target.height(); ++y) {
    for (int x = 0; x < target.width(); ++x) {
      const std::size_t src = (static_cast<std::size_t>(target.height() - 1 - y) *
                                   static_cast<std::size_t>(target.width()) +
                               static_cast<std::size_t>(x)) * 4;
      Rgba& out = target.pixel(x, y);
      out = Rgba{pixels[src], pixels[src + 1], pixels[src + 2], pixels[src + 3]};
    }
  }

  gl.deleteBuffers(1, &vbo);
  gl.deleteBuffers(1, &ibo);
  gl.deleteVertexArrays(1, &vao);
  gl.deleteProgram(program);
  return true;
}

}  // namespace

std::string GpuProbe::summary() const {
  if (available()) {
    return (api == GpuApi::Vulkan13 ? "Vulkan 1.3 · " : "OpenGL 3.2 · ") +
           (device.empty() ? "unknown device" : device) + " · " + version;
  }
  return "software rasteriser · " + (reason.empty() ? "no GPU device" : reason);
}

GpuProbe probeGpu() {
  GpuProbe vulkan = probeVulkan();
  if (vulkan.api == GpuApi::Vulkan13) return vulkan;

  GpuProbe egl = probeEgl();
  if (egl.api != GpuApi::None) return egl;

  GpuProbe none;
  none.reason = vulkan.reason;
  if (!egl.reason.empty()) none.reason += "; " + egl.reason;
  return none;
}

GpuFrame buildGpuFrame(const Scene& scene) {
  GpuFrame frame;
  for (const Node& node : scene.nodes) {
    if (!node.visible || node.kind != NodeKind::Mesh) continue;
    if (node.meshIndex < 0 || node.meshIndex >= static_cast<int>(scene.meshes.size())) continue;
    const Mesh& mesh = scene.meshes[static_cast<std::size_t>(node.meshIndex)];
    if (mesh.empty()) continue;

    GpuDrawItem draw;
    draw.firstIndex = static_cast<std::uint32_t>(frame.indices.size());
    draw.indexCount = static_cast<std::uint32_t>(mesh.indices.size());
    draw.model = scene.worldMatrix(node);
    draw.material = node.material;
    if (node.id == scene.selected) draw.material.albedo = draw.material.albedo * 1.08f;

    for (const Vertex& vertex : mesh.vertices) {
      GpuVertex out{};
      out.position[0] = vertex.position.x;
      out.position[1] = vertex.position.y;
      out.position[2] = vertex.position.z;
      out.normal[0] = vertex.normal.x;
      out.normal[1] = vertex.normal.y;
      out.normal[2] = vertex.normal.z;
      out.uv[0] = vertex.uv.x;
      out.uv[1] = vertex.uv.y;
      frame.vertices.push_back(out);
    }
    for (const std::uint32_t index : mesh.indices) {
      frame.indices.push_back(static_cast<std::uint32_t>(draw.firstIndex) + index);
    }
    frame.triangleCount += mesh.triangleCount();
    frame.draws.push_back(draw);
  }
  return frame;
}

const char* gpuVertexShader() {
  return R"GLSL(#version 150
in vec3 aPosition;
in vec3 aNormal;
uniform mat4 uViewProjection;
uniform mat4 uModel;
out vec3 vNormal;
out vec3 vWorld;
void main() {
  vec4 world = uModel * vec4(aPosition, 1.0);
  vNormal = mat3(uModel) * aNormal;
  vWorld = world.xyz;
  gl_Position = uViewProjection * world;
}
)GLSL";
}

const char* gpuFragmentShader() {
  return R"GLSL(#version 150
in vec3 vNormal;
in vec3 vWorld;
out vec4 fragColor;
uniform vec3 uEye;
uniform vec3 uAlbedo;
uniform float uMetallic;
uniform float uRoughness;
uniform vec3 uKeyDir;
uniform vec3 uKeyColor;
uniform float uKeyIntensity;
uniform vec3 uFillDir;
uniform float uFillAmount;
uniform float uAmbient;
uniform vec3 uAccent;
uniform float uFresnelStrength;
uniform int uPointCount;
uniform vec3 uPointPosition[4];
uniform vec3 uPointColor[4];
uniform float uPointIntensity[4];
uniform float uPointRange[4];

const float PI = 3.14159265;

// Mirrors pbr.hpp: GGX distribution, Smith-Schlick-GGX geometry, Schlick
// Fresnel and a Lambert diffuse lobe. If the CPU reference changes, this
// string must change with it; the shader test asserts the shared constants.
float distributionGgx(float ndoth, float roughness) {
  float alpha = max(1e-3, roughness * roughness);
  float alpha2 = alpha * alpha;
  float d = ndoth * ndoth * (alpha2 - 1.0) + 1.0;
  return alpha2 / max(PI * d * d, 1e-7);
}

float geometrySchlickGgx(float ndot, float roughness) {
  float r = roughness + 1.0;
  float k = (r * r) / 8.0;
  return ndot / max(ndot * (1.0 - k) + k, 1e-7);
}

vec3 fresnelSchlick(float cosTheta, vec3 f0) {
  return f0 + (vec3(1.0) - f0) * pow(clamp(1.0 - cosTheta, 0.0, 1.0), 5.0);
}

vec3 direct(vec3 n, vec3 v, vec3 l, vec3 radiance) {
  float ndotl = max(dot(n, l), 0.0);
  if (ndotl <= 0.0) return vec3(0.0);
  float ndotv = max(dot(n, v), 1e-4);
  vec3 h = normalize(l + v);
  float ndoth = max(dot(n, h), 0.0);
  float vdoth = max(dot(v, h), 0.0);
  float metal = clamp(uMetallic, 0.0, 1.0);
  float rough = clamp(uRoughness, 0.0, 1.0);
  vec3 f0 = mix(vec3(0.04), uAlbedo, metal);
  vec3 f = fresnelSchlick(vdoth, f0);
  float d = distributionGgx(ndoth, rough);
  float g = geometrySchlickGgx(ndotv, rough) * geometrySchlickGgx(ndotl, rough);
  vec3 specular = f * (d * g / max(4.0 * ndotv * ndotl, 1e-6));
  vec3 kd = (vec3(1.0) - f) * (1.0 - metal);
  vec3 diffuse = kd * uAlbedo / PI;
  return (diffuse + specular) * radiance * ndotl;
}

void main() {
  vec3 n = normalize(vNormal);
  vec3 v = normalize(uEye - vWorld);
  float metal = clamp(uMetallic, 0.0, 1.0);
  float rough = clamp(uRoughness, 0.0, 1.0);
  float ndotv = clamp(dot(n, v), 0.0, 1.0);
  vec3 f0 = mix(vec3(0.04), uAlbedo, metal);

  // Constant-irradiance ambient, matching pbrAmbient().
  vec3 colour = uAlbedo * (uAmbient * (1.0 - metal));
  colour += fresnelSchlick(ndotv, f0) * (uAmbient * (1.0 - rough) * 0.5);

  colour += direct(n, v, -normalize(uKeyDir), uKeyColor * uKeyIntensity);
  colour += direct(n, v, -normalize(uFillDir), uKeyColor * uFillAmount);

  for (int i = 0; i < 4; ++i) {
    if (i >= uPointCount) break;
    vec3 toLight = uPointPosition[i] - vWorld;
    float distance = length(toLight);
    if (distance <= 1e-4) continue;
    float ratio = clamp(distance / max(uPointRange[i], 1e-3), 0.0, 1.0);
    float window = 1.0 - ratio * ratio * ratio * ratio;
    float attenuation = clamp(window * window, 0.0, 1.0) / (1.0 + distance * distance);
    colour += direct(n, v, toLight / distance,
                     uPointColor[i] * (uPointIntensity[i] * attenuation));
  }

  float edge = pow(1.0 - ndotv, 3.0);
  colour += uAccent * (edge * uFresnelStrength);
  vec3 mapped = colour / (1.0 + colour);
  fragColor = vec4(pow(clamp(mapped, 0.0, 1.0), vec3(1.0 / 2.2)), 1.0);
}
)GLSL";
}

GpuRenderResult renderWithGpu(Framebuffer& target, const Scene& scene, const GpuProbe& probe,
                              bool contextCurrent) {
  GpuRenderResult result;
  if (probe.available() && contextCurrent) {
    const GpuFrame frame = buildGpuFrame(scene);
    if (renderOpenGl(frame, target, scene, result.stats)) {
      result.path = probe.api == GpuApi::Vulkan13 ? GpuPath::Vulkan13 : GpuPath::OpenGl32;
      return result;
    }
    result.note = "the GPU context rejected the draw; using the software reference";
  } else if (!probe.available()) {
    result.note = probe.reason;
  } else {
    result.note = "no current GL context; using the software reference";
  }
  result.path = GpuPath::Software;
  result.stats = renderScene(target, scene);
  return result;
}

}  // namespace tsbe
