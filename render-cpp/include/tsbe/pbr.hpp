#pragma once
// Physically based shading, shared by the CPU reference path and, by hand, by
// the GLSL fragment shader.
//
// The model is the standard metallic/roughness one used by glTF:
//   - F0 is 0.04 for dielectrics and the albedo for metals,
//   - the specular lobe is Cook-Torrance with a GGX distribution, Smith
//     geometry and a Schlick Fresnel term,
//   - the diffuse lobe is Lambert, scaled by (1 - Fresnel) * (1 - metallic).
//
// Everything here is a pure function of its arguments, so the maths can be
// tested without a framebuffer, and the GPU shader can be checked for the same
// constants. Inputs are linear light; tone mapping and gamma happen once, at
// the end, in the renderer.
//
// Deliberate limits:
//   - No image-based lighting. Ambient is a constant irradiance term, which is
//     honest for a viewport with no environment map.
//   - No multiple-scattering compensation. It changes energy by a few percent
//     at high roughness and is not worth a second approximation here.

#include <algorithm>
#include <cmath>

#include "tsbe/math.hpp"

namespace tsbe {

/// Dielectric reflectance at normal incidence (4%).
constexpr float kPbrDielectricF0 = 0.04f;

/// GGX/Trowbridge-Reitz normal distribution.
///
/// `ndoth` is N·H, `roughness` is the perceptual [0,1] value an artist sets.
/// The alpha term is roughness squared, which is what makes a slider feel
/// linear; clamping alpha keeps a zero-roughness material finite.
inline float pbrDistributionGgx(float ndoth, float roughness) {
  const float alpha = std::max(1e-3f, roughness * roughness);
  const float alpha2 = alpha * alpha;
  const float d = ndoth * ndoth * (alpha2 - 1.0f) + 1.0f;
  return alpha2 / std::max(kPi * d * d, 1e-7f);
}

/// Smith-Schlick-GGX geometry term for one direction.
inline float pbrGeometrySchlickGgx(float ndot, float roughness) {
  const float r = roughness + 1.0f;
  const float k = (r * r) / 8.0f;
  return ndot / std::max(ndot * (1.0f - k) + k, 1e-7f);
}

/// Separable Smith geometry: the product of the view and light terms.
inline float pbrGeometrySmith(float ndotv, float ndotl, float roughness) {
  return pbrGeometrySchlickGgx(std::max(ndotv, 0.0f), roughness) *
         pbrGeometrySchlickGgx(std::max(ndotl, 0.0f), roughness);
}

/// Schlick's approximation to the Fresnel reflectance.
inline Vec3 pbrFresnelSchlick(float cosTheta, const Vec3& f0) {
  const float m = std::pow(clampf(1.0f - cosTheta, 0.0f, 1.0f), 5.0f);
  return f0 + (Vec3{1.0f, 1.0f, 1.0f} - f0) * m;
}

/// Inverse-square falloff with a smooth cut-off at `range`.
///
/// A plain 1/d² term never reaches zero, so a light would keep contributing
/// outside the range an artist set. The quartic window reaches exactly zero at
/// the range and is squared so the derivative is continuous there too; the
/// result is a soft edge rather than a visible circle.
inline float pbrPointAttenuation(float distance, float range) {
  if (!(range > 0.0f)) return 0.0f;
  const float ratio = clampf(distance / range, 0.0f, 1.0f);
  const float window = 1.0f - ratio * ratio * ratio * ratio;
  return clampf(window * window, 0.0f, 1.0f) / (1.0f + distance * distance);
}

/// The two lobes of a single light sample, separately, so a test can say which
/// one a change affected.
struct PbrSample {
  Vec3 diffuse;
  Vec3 specular;
  Vec3 total() const { return diffuse + specular; }
};

/// Cook-Torrance contribution of one light sample.
///
/// `n` is the shading normal, `v` points at the eye, `l` points at the light,
/// `radiance` is colour * intensity, and all vectors must be unit length.
/// Returns linear RGB, split into its diffuse and specular parts.
inline PbrSample pbrSample(const Vec3& n, const Vec3& v, const Vec3& l, const Vec3& radiance,
                           const Vec3& albedo, float metallic, float roughness) {
  const float ndotl = std::max(0.0f, dot(n, l));
  if (ndotl <= 0.0f) return PbrSample{Vec3{0.0f, 0.0f, 0.0f}, Vec3{0.0f, 0.0f, 0.0f}};
  const float ndotv = std::max(1e-4f, dot(n, v));
  const Vec3 halfVector = normalize(l + v);
  const float ndoth = std::max(0.0f, dot(n, halfVector));
  const float vdoth = std::max(0.0f, dot(v, halfVector));

  const float metal = clampf(metallic, 0.0f, 1.0f);
  const Vec3 f0 = lerp(Vec3{kPbrDielectricF0, kPbrDielectricF0, kPbrDielectricF0}, albedo, metal);
  const Vec3 f = pbrFresnelSchlick(vdoth, f0);
  const float d = pbrDistributionGgx(ndoth, clampf(roughness, 0.0f, 1.0f));
  const float g = pbrGeometrySmith(ndotv, ndotl, clampf(roughness, 0.0f, 1.0f));

  const Vec3 specular = f * (d * g / std::max(4.0f * ndotv * ndotl, 1e-6f));
  // Energy that is not reflected specularly is available to the diffuse lobe;
  // metals have no diffuse lobe at all.
  const Vec3 kd = Vec3{1.0f - f.x, 1.0f - f.y, 1.0f - f.z} * (1.0f - metal);
  const Vec3 diffuse = kd * albedo * (1.0f / kPi);
  return PbrSample{diffuse * radiance * ndotl, specular * radiance * ndotl};
}

/// The sum of both lobes: what the shader adds to the pixel.
inline Vec3 pbrDirect(const Vec3& n, const Vec3& v, const Vec3& l, const Vec3& radiance,
                      const Vec3& albedo, float metallic, float roughness) {
  return pbrSample(n, v, l, radiance, albedo, metallic, roughness).total();
}

/// Ambient approximation: constant irradiance, plus a small specular tint.
///
/// A real IBL would convolve the environment; with none available this is the
/// cheapest plausible response and it keeps an unlit face from going black.
inline Vec3 pbrAmbient(const Vec3& n, const Vec3& v, const Vec3& albedo, float metallic,
                       float roughness, float ambient) {
  const float metal = clampf(metallic, 0.0f, 1.0f);
  const float ndotv = clampf(dot(n, v), 0.0f, 1.0f);
  const Vec3 f0 = lerp(Vec3{kPbrDielectricF0, kPbrDielectricF0, kPbrDielectricF0}, albedo, metal);
  const Vec3 fresnel = pbrFresnelSchlick(ndotv, f0);
  const Vec3 diffuse = albedo * (ambient * (1.0f - metal));
  const Vec3 specular = fresnel * (ambient * (1.0f - clampf(roughness, 0.0f, 1.0f)) * 0.5f);
  return diffuse + specular;
}

}  // namespace tsbe
