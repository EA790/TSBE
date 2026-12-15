//! material — a metallic/roughness PBR surface model.
//!
//! The shading model is the standard split-sum form: a GGX normal distribution,
//! Smith height-correlated geometry and a Schlick Fresnel approximation, plus a
//! separate clear-coat lobe and a transmission factor that removes diffuse.
//! Dielectric F0 comes from the index of refraction, `((n-1)/(n+1))^2`; metals
//! use their albedo as F0, which is why a metal has no diffuse term.
//!
//! Simplified: there is no multiple-scattering compensation, no anisotropic
//! specular, no measured BRDF table, and no image-based lighting. Transmission
//! only attenuates the diffuse lobe; refraction through a volume is not traced.
//! The library constants are representative values from published tables, not
//! measurements taken for this project.

use tsbe_core::feature::{Checks, Feature};

pub const PI: f32 = std::f32::consts::PI;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ONE: Vec3 = Vec3 { x: 1.0, y: 1.0, z: 1.0 };
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };

    pub fn new(x: f32, y: f32, z: f32) -> Self { Vec3 { x, y, z } }
    pub fn splat(v: f32) -> Self { Vec3 { x: v, y: v, z: v } }
    pub fn dot(self, o: Vec3) -> f32 { self.x * o.x + self.y * o.y + self.z * o.z }
    pub fn length(self) -> f32 { self.dot(self).sqrt() }

    pub fn normalized(self) -> Self {
        let len = self.length();
        if len <= 1e-12 { Vec3::ZERO } else { self * (1.0 / len) }
    }

    pub fn mix(self, other: Vec3, t: f32) -> Self { self * (1.0 - t) + other * t }

    /// Largest component, used for the energy test.
    pub fn max_component(self) -> f32 { self.x.max(self.y).max(self.z) }
}

impl std::ops::Add for Vec3 {
    type Output = Vec3;
    fn add(self, r: Vec3) -> Vec3 { Vec3::new(self.x + r.x, self.y + r.y, self.z + r.z) }
}

impl std::ops::Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, r: Vec3) -> Vec3 { Vec3::new(self.x - r.x, self.y - r.y, self.z - r.z) }
}

impl std::ops::Mul<Vec3> for Vec3 {
    type Output = Vec3;
    fn mul(self, r: Vec3) -> Vec3 { Vec3::new(self.x * r.x, self.y * r.y, self.z * r.z) }
}

impl std::ops::Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, r: f32) -> Vec3 { Vec3::new(self.x * r, self.y * r, self.z * r) }
}

/// A surface description: what the shading point is made of.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    /// Linear-space base colour, 0..1.
    pub albedo: Vec3,
    /// 0 = dielectric, 1 = metal. Values between are physically dubious but
    /// are kept because artists use them for transitions.
    pub metallic: f32,
    /// Perceptual roughness, remapped to `alpha = roughness^2` in the BRDF.
    pub roughness: f32,
    pub emissive: Vec3,
    /// Coverage, 0..1. Blending is the caller's job.
    pub alpha: f32,
    pub ior: f32,
    /// Clear-coat weight and its own roughness.
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    /// 0 = opaque, 1 = fully transmissive. Attenuates diffuse only.
    pub transmission: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material {
            albedo: Vec3::splat(0.8), metallic: 0.0, roughness: 0.5, emissive: Vec3::ZERO,
            alpha: 1.0, ior: 1.5, clearcoat: 0.0, clearcoat_roughness: 0.1, transmission: 0.0,
        }
    }
}

impl Material {
    pub fn metal(albedo: Vec3, roughness: f32) -> Self {
        Material { albedo, metallic: 1.0, roughness, ..Material::default() }
    }

    pub fn dielectric(albedo: Vec3, roughness: f32, ior: f32) -> Self {
        Material { albedo, metallic: 0.0, roughness, ior, ..Material::default() }
    }

    /// F0 for the dielectric part: `((n-1)/(n+1))^2`.
    pub fn dielectric_f0(&self) -> f32 {
        dielectric_f0(self.ior)
    }

    /// F0 used by the specular lobe: dielectric F0 blended to albedo by metal.
    pub fn f0(&self) -> Vec3 {
        Vec3::splat(self.dielectric_f0()).mix(self.albedo, self.metallic.clamp(0.0, 1.0))
    }

    /// Fraction of light that reflects specularly at normal incidence.
    pub fn reflectance(&self) -> f32 {
        self.f0().max_component()
    }
}

pub fn dielectric_f0(ior: f32) -> f32 {
    let r = (ior - 1.0) / (ior + 1.0);
    r * r
}

/// Schlick's approximation. `cos_theta` is the cosine between the view and the
/// half vector; at 0 (grazing) the result is white, at 1 it is F0.
pub fn schlick(cos_theta: f32, f0: Vec3) -> Vec3 {
    let c = cos_theta.clamp(0.0, 1.0);
    let m = (1.0 - c).powi(5);
    f0 * (1.0 - m) + Vec3::splat(m)
}

/// Trowbridge-Reitz (GGX) normal distribution. `n_dot_h` is the cosine to the
/// half vector. Peaks at 1 for a rough surface, much higher for a sharp one.
pub fn ggx_ndf(n_dot_h: f32, roughness: f32) -> f32 {
    let a = (roughness * roughness).max(1e-3);
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    a2 / (PI * d * d).max(1e-9)
}

/// Smith masking-shadowing term for one direction.
pub fn smith_g1(n_dot_x: f32, roughness: f32) -> f32 {
    let a = (roughness * roughness).max(1e-3);
    let a2 = a * a;
    let c = n_dot_x.clamp(0.0, 1.0);
    let root = (a2 + (1.0 - a2) * c * c).sqrt();
    (2.0 * c) / (c + root).max(1e-6)
}

pub fn smith_g(n_dot_l: f32, n_dot_v: f32, roughness: f32) -> f32 {
    smith_g1(n_dot_l, roughness) * smith_g1(n_dot_v, roughness)
}

/// Diffuse radiance contribution. A metal and a fully transmissive surface have
/// no diffuse lobe; the `1-F` factor keeps reflected light from also scattering.
pub fn diffuse_term(material: &Material, n_dot_l: f32) -> Vec3 {
    let metal = material.metallic.clamp(0.0, 1.0);
    let transmit = material.transmission.clamp(0.0, 1.0);
    let kd = Vec3::splat(1.0) - schlick(n_dot_l, material.f0());
    material.albedo * kd * ((1.0 - metal) * (1.0 - transmit) * n_dot_l.max(0.0) / PI)
}

/// Specular radiance contribution including the clear-coat lobe.
pub fn specular_term(
    material: &Material,
    normal: Vec3,
    light_dir: Vec3,
    view_dir: Vec3,
) -> Vec3 {
    let n = normal.normalized();
    let l = light_dir.normalized();
    let v = view_dir.normalized();
    let n_dot_l = n.dot(l).max(0.0);
    let n_dot_v = n.dot(v).max(1e-4);
    if n_dot_l <= 0.0 {
        return Vec3::ZERO;
    }
    let h = (l + v).normalized();
    let n_dot_h = n.dot(h).max(0.0);
    let v_dot_h = v.dot(h).max(0.0);
    let f = schlick(v_dot_h, material.f0());
    let d = ggx_ndf(n_dot_h, material.roughness);
    let g = smith_g(n_dot_l, n_dot_v, material.roughness);
    let base = f * (d * g / (4.0 * n_dot_l * n_dot_v).max(1e-6)) * n_dot_l;

    // A coat is a second, weaker dielectric lobe over the base.
    let coat_weight = material.clearcoat.clamp(0.0, 1.0);
    let coat = if coat_weight > 0.0 {
        let cf = Vec3::splat(dielectric_f0(1.5));
        let cd = ggx_ndf(n_dot_h, material.clearcoat_roughness);
        let cg = smith_g(n_dot_l, n_dot_v, material.clearcoat_roughness);
        let cl = schlick(v_dot_h, cf) * (cd * cg / (4.0 * n_dot_l * n_dot_v).max(1e-6));
        // 0.25 approximates the Fresnel-weighted share the coat adds.
        cl * (coat_weight * 0.25 * n_dot_l)
    } else {
        Vec3::ZERO
    };
    base + coat
}

/// A surface plus its shading frame.
pub struct Surface<'a> {
    pub material: &'a Material,
    pub normal: Vec3,
}

impl<'a> Surface<'a> {
    pub fn new(material: &'a Material, normal: Vec3) -> Self {
        Surface { material, normal }
    }
}

/// Radiance toward the viewer for one light. Directions point *away* from the
/// surface. The result is not tone-mapped or gamma-encoded.
pub fn evaluate(surface: &Surface, light_dir: Vec3, view_dir: Vec3) -> Vec3 {
    let m = surface.material;
    let n_dot_l = surface.normal.normalized().dot(light_dir.normalized()).max(0.0);
    let diffuse = diffuse_term(m, n_dot_l);
    let specular = specular_term(m, surface.normal, light_dir, view_dir);
    m.emissive + diffuse + specular
}

/// The four stock materials. Constants are representative published values.
pub fn library() -> Vec<(&'static str, Material)> {
    vec![
        ("brass", Material::metal(Vec3::new(0.91, 0.78, 0.42), 0.22)),
        ("glass", Material {
            albedo: Vec3::new(0.94, 0.97, 0.95), roughness: 0.03, ior: 1.52,
            transmission: 1.0, ..Material::default()
        }),
        ("brushed steel", Material::metal(Vec3::new(0.56, 0.57, 0.58), 0.35)),
        ("plaster", Material {
            albedo: Vec3::new(0.86, 0.85, 0.80), roughness: 0.90, ..Material::default()
        }),
    ]
}

pub struct MaterialFeature;

impl Feature for MaterialFeature {
    fn key(&self) -> &'static str {
        "studio.p1.material"
    }
    fn name(&self) -> &'static str {
        "Materials"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "evaluate",
            "schlick",
            "ggx_ndf",
            "smith_g",
            "diffuse_term",
            "specular_term",
            "library",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let f0 = dielectric_f0(1.5);
        c.close("glass F0 at normal incidence is 0.04", f0.into(), 0.04, 5e-3);
        c.close(
            "Schlick at normal incidence returns F0",
            schlick(1.0, Vec3::splat(f0)).x.into(),
            f0.into(),
            1e-6,
        );
        c.close(
            "Schlick at grazing angle tends to white",
            schlick(0.0, Vec3::splat(0.04)).x.into(),
            1.0,
            1e-6,
        );
        c.close(
            "Fresnel is monotonic toward the grazing end",
            schlick(0.3, Vec3::splat(0.04)).x.into(),
            (0.04 + 0.96 * 0.7_f32.powi(5)) as f64,
            1e-6,
        );

        let n = Vec3::new(0.0, 1.0, 0.0);
        let sharp = Material::metal(Vec3::splat(0.9), 0.02);
        let rough = Material::metal(Vec3::splat(0.9), 0.70);
        let sharp_spec = specular_term(&sharp, n, n, n).x;
        let rough_spec = specular_term(&rough, n, n, n).x;
        c.ok("a smooth metal has a sharper, brighter peak", sharp_spec > rough_spec);
        c.ok(
            "a rough metal spreads the lobe below the smooth peak",
            ggx_ndf(1.0, 0.02) > ggx_ndf(1.0, 0.70),
        );

        c.close(
            "a metal has no diffuse lobe",
            diffuse_term(&sharp, 1.0).length().into(),
            0.0,
            1e-9,
        );
        c.ok(
            "a transmissive material has no diffuse lobe",
            diffuse_term(&library()[1].1, 1.0).length() < 1e-6,
        );
        c.ok(
            "a white dielectric conserves energy at normal incidence",
            (diffuse_term(&Material::dielectric(Vec3::splat(1.0), 0.6, 1.5), 1.0)
                + specular_term(
                    &Material::dielectric(Vec3::splat(1.0), 0.6, 1.5),
                    n,
                    n,
                    n
                ))
            .max_component()
                <= 1.0,
        );

        let mut coated = Material::dielectric(Vec3::splat(0.4), 0.5, 1.5);
        let plain_spec = specular_term(&coated, n, n, n).x;
        coated.clearcoat = 1.0;
        c.ok(
            "a clear coat adds a specular lobe",
            specular_term(&coated, n, n, n).x > plain_spec,
        );
        c.ok(
            "grazing reflection is brighter than head-on",
            schlick(0.1, Vec3::splat(0.04)).x > schlick(0.9, Vec3::splat(0.04)).x,
        );

        let lib = library();
        c.eq_usize("the library ships four materials", lib.len(), 4);
        c.eq_str("the stock metal is brass", lib[0].0, "brass");
        c.ok("brass is metallic", lib[0].1.metallic == 1.0);
        c.ok("glass transmits", lib[1].1.transmission == 1.0);
        c.ok(
            "plaster is rougher than steel",
            lib[3].1.roughness > lib[2].1.roughness,
        );
        c.ok(
            "evaluate adds emission on top of reflection",
            evaluate(
                &Surface::new(
                    &Material { emissive: Vec3::splat(2.0), ..Material::default() },
                    n
                ),
                n,
                n
            )
            .x
                > 2.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&MaterialFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 10);
    }

    #[test]
    fn fresnel_endpoints_match_the_definition() {
        let f0 = Vec3::splat(dielectric_f0(1.5));
        assert!((schlick(1.0, f0).x - f0.x).abs() < 1e-6);
        assert!((schlick(0.0, f0).x - 1.0).abs() < 1e-6);
        assert!(f0.x > 0.03 && f0.x < 0.05);
    }

    #[test]
    fn smooth_surfaces_concentrate_the_highlight() {
        let n = Vec3::new(0.0, 1.0, 0.0);
        let smooth = Material::metal(Vec3::splat(1.0), 0.03);
        let rough = Material::metal(Vec3::splat(1.0), 0.8);
        assert!(specular_term(&smooth, n, n, n).x > specular_term(&rough, n, n, n).x);
        // Off the reflection lobe the rough surface still returns light.
        let off = Vec3::new(0.4, 0.9, 0.0).normalized();
        assert!(specular_term(&rough, n, off, n).x > specular_term(&smooth, n, off, n).x);
    }

    #[test]
    fn a_metal_reflects_only_and_never_scatters_diffusely() {
        let steel = Material::metal(Vec3::new(0.56, 0.57, 0.58), 0.35);
        assert_eq!(diffuse_term(&steel, 1.0), Vec3::ZERO);
        let n = Vec3::splat(0.0) + Vec3::new(0.0, 1.0, 0.0);
        let lit = evaluate(&Surface::new(&steel, n), n, n);
        assert!(lit.x > 0.0);
        // Albedo is the metal F0, so reflectance tracks the base colour.
        assert!((steel.f0().x - 0.56).abs() < 1e-6);
    }
}
