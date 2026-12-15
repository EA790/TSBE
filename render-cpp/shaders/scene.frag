#version 450
// Vulkan scene fragment shader.
//
// The lighting maths is a line-for-line twin of the OpenGL string in
// src/gpu.cpp and of render-cpp/include/tsbe/pbr.hpp: GGX distribution,
// Smith-Schlick-GGX geometry, Schlick Fresnel, Lambert diffuse, inverse-square
// point lights with a quartic range window, Reinhard tone map and gamma 1/2.2.
// Three copies of one model is two too many, so the test suite asserts that the
// shared constants (dielectric F0, GGX alpha floor, the attenuation window) are
// identical in all three, and the GPU/CPU parity test compares real pixels.
//
// Compile with tools/build_shaders.sh.

layout(location = 0) in vec3 vNormal;
layout(location = 1) in vec3 vWorld;
layout(location = 2) in vec2 vUv;

layout(location = 0) out vec4 fragColor;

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

const float PI = 3.14159265;
const int MAX_POINT_LIGHTS = 4;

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

// One directional or point light: returns the radiance leaving the surface
// toward the eye. `radiance` already carries intensity and attenuation.
vec3 direct(vec3 n, vec3 v, vec3 l, vec3 radiance, vec3 albedo, float metallic,
            float roughness) {
  float ndotl = max(dot(n, l), 0.0);
  if (ndotl <= 0.0) return vec3(0.0);
  float ndotv = max(dot(n, v), 1e-4);
  vec3 h = normalize(l + v);
  float ndoth = max(dot(n, h), 0.0);
  float vdoth = max(dot(v, h), 0.0);
  float metal = clamp(metallic, 0.0, 1.0);
  float rough = clamp(roughness, 0.0, 1.0);
  vec3 f0 = mix(vec3(0.04), albedo, metal);
  vec3 f = fresnelSchlick(vdoth, f0);
  float d = distributionGgx(ndoth, rough);
  float g = geometrySchlickGgx(ndotv, rough) * geometrySchlickGgx(ndotl, rough);
  vec3 specular = f * (d * g / max(4.0 * ndotv * ndotl, 1e-6));
  vec3 kd = (vec3(1.0) - f) * (1.0 - metal);
  vec3 diffuse = kd * albedo / PI;
  return (diffuse + specular) * radiance * ndotl;
}

// Inverse-square falloff with a smooth cut-off at `range`. Identical to
// pbrPointAttenuation(): the quartic window reaches zero exactly at the range,
// so a light never contributes past its radius.
float pointAttenuation(float distance, float range) {
  float ratio = clamp(distance / max(range, 1e-3), 0.0, 1.0);
  float window = 1.0 - ratio * ratio * ratio * ratio;
  float w = clamp(window * window, 0.0, 1.0);
  return w / (1.0 + distance * distance);
}

void main() {
  vec3 albedo = clamp(draw.uAlbedo.rgb, 0.0, 1.0);
  float metal = clamp(draw.uAlbedo.w, 0.0, 1.0);
  float rough = clamp(draw.uParams.x, 0.0, 1.0);
  float ambient = camera.uFillDir.w;
  float fresnelStrength = camera.uAccent.w;

  vec3 n = normalize(vNormal);
  vec3 v = normalize(camera.uEye.xyz - vWorld);
  float ndotv = clamp(dot(n, v), 0.0, 1.0);
  vec3 f0 = mix(vec3(0.04), albedo, metal);

  // Constant-irradiance ambient, matching pbrAmbient().
  vec3 colour = albedo * (ambient * (1.0 - metal));
  colour += fresnelSchlick(ndotv, f0) * (ambient * (1.0 - rough) * 0.5);

  // Key and fill are directionals; the stored vector is the travel direction,
  // so the direction toward the light is its negation.
  colour += direct(n, v, -normalize(camera.uKeyDir.xyz),
                   camera.uKeyColor.rgb * camera.uKeyDir.w, albedo, metal, rough);
  colour += direct(n, v, -normalize(camera.uFillDir.xyz),
                   camera.uKeyColor.rgb * camera.uKeyColor.w, albedo, metal, rough);

  int pointCount = int(camera.uParams.x + 0.5);
  for (int i = 0; i < MAX_POINT_LIGHTS; ++i) {
    if (i >= pointCount) break;
    vec3 toLight = camera.uPointPosition[i].xyz - vWorld;
    float distance = length(toLight);
    if (distance <= 1e-4) continue;
    float attenuation = pointAttenuation(distance, camera.uPointPosition[i].w);
    colour += direct(n, v, toLight / distance,
                     camera.uPointColor[i].rgb * camera.uPointColor[i].w * attenuation,
                     albedo, metal, rough);
  }

  float edge = pow(1.0 - ndotv, 3.0);
  colour += camera.uAccent.rgb * (edge * fresnelStrength);

  // Reinhard with white at 1.0, then gamma. The CPU reference ends with the
  // identical expression in Framebuffer::shade.
  vec3 mapped = colour / (colour + vec3(1.0));
  fragColor = vec4(pow(clamp(mapped, 0.0, 1.0), vec3(1.0 / 2.2)), 1.0);
}
