#version 450
// Vulkan scene vertex shader.
//
// This is the GPU twin of the vertex stage in src/gpu.cpp. The maths is the
// same; only the plumbing differs: camera state arrives in a uniform buffer
// (set 0, binding 0) and per-draw state in a push constant block, which is what
// Vulkan wants and what keeps a multi-mesh frame down to one descriptor bind.
//
// Compile with tools/build_shaders.sh. The output is committed as SPIR-V plus a
// generated C++ header so a build never needs a shader compiler.

layout(location = 0) in vec3 aPosition;
layout(location = 1) in vec3 aNormal;
layout(location = 2) in vec2 aUv;

// Must match CameraBlock in include/tsbe/vulkan.hpp, field for field. The
// static_assert there checks the byte size; the test suite checks the layout
// offsets against std140 rules.
layout(set = 0, binding = 0) uniform CameraBlock {
  mat4 uViewProjection;
  vec4 uEye;              // xyz eye, w unused
  vec4 uKeyDir;           // xyz travel direction, w intensity
  vec4 uKeyColor;         // rgb colour, w fill amount
  vec4 uFillDir;          // xyz travel direction, w ambient
  vec4 uAccent;           // rgb rim colour, w rim strength
  vec4 uPointPosition[4]; // xyz position, w range
  vec4 uPointColor[4];    // rgb colour, w intensity
  vec4 uParams;           // x enabled point light count
} camera;

layout(push_constant) uniform PushDraw {
  mat4 uModel;
  vec4 uAlbedo;   // rgb albedo, w metallic
  vec4 uParams;   // x roughness, yzw unused
} draw;

layout(location = 0) out vec3 vNormal;
layout(location = 1) out vec3 vWorld;
// The vertex format carries a UV today for meshes that will be textured later;
// passing it through keeps the attribute alive instead of letting the compiler
// strip the interface.
layout(location = 2) out vec2 vUv;

void main() {
  const vec4 world = draw.uModel * vec4(aPosition, 1.0);
  // Normal matrix: the model matrices in the scene are rotation + uniform
  // scale, so the upper 3x3 is proportional to the inverse transpose.
  vNormal = mat3(draw.uModel) * aNormal;
  vWorld = world.xyz;
  vUv = aUv;
  gl_Position = camera.uViewProjection * world;
}
