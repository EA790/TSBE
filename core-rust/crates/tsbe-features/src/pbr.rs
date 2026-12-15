//! PBR materials (metallic-roughness, Cook-Torrance), ported from
//! `games/three/pbr.ts`.
//!
//! GGX distribution, Smith height-correlated geometry and Schlick fresnel. The
//! host shader mirrors these formulas, so a material shown in the editor is the
//! material the GPU renders. The diffuse lobe is scaled by `(1 - F) * (1 - m)`,
//! so a metal has no diffuse.

use crate::math3d::{dot3, normalize3};
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

const MIN_ROUGHNESS: f64 = 0.04;

#[derive(Clone, Copy, Debug)]
pub struct PbrMaterial {
    pub albedo: Vec3,
    pub metallic: f64,
    pub roughness: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PbrInput {
    pub normal: Vec3,
    pub view_dir: Vec3,
    pub light_dir: Vec3,
    pub material: PbrMaterial,
    pub light_color: Vec3,
    pub intensity: f64,
}

impl PbrInput {
    pub fn new(normal: Vec3, view_dir: Vec3, light_dir: Vec3, material: PbrMaterial) -> Self {
        PbrInput {
            normal,
            view_dir,
            light_dir,
            material,
            light_color: Vec3::new(1.0, 1.0, 1.0),
            intensity: 1.0,
        }
    }
}

/// Schlick fresnel for a vector reflectance `f0`.
pub fn fresnel_schlick(cos_theta: f64, f0: Vec3) -> Vec3 {
    let c = clamp01(cos_theta);
    let k = (1.0 - c).powi(5);
    Vec3::new(
        f0.x + (1.0 - f0.x) * k,
        f0.y + (1.0 - f0.y) * k,
        f0.z + (1.0 - f0.z) * k,
    )
}

/// Base reflectance for a material: 4% for dielectrics, albedo for metals.
pub fn base_reflectance(material: &PbrMaterial) -> Vec3 {
    let m = clamp01(material.metallic);
    Vec3::new(
        0.04 + (material.albedo.x - 0.04) * m,
        0.04 + (material.albedo.y - 0.04) * m,
        0.04 + (material.albedo.z - 0.04) * m,
    )
}

/// GGX / Trowbridge-Reitz normal distribution.
pub fn distribution_ggx(n_dot_h: f64, roughness: f64) -> f64 {
    let r = clamp01(roughness).max(MIN_ROUGHNESS);
    let alpha = r * r;
    let a2 = alpha * alpha;
    let d = clamp01(n_dot_h);
    let denom = d * d * (a2 - 1.0) + 1.0;
    a2 / (std::f64::consts::PI * denom * denom).max(1e-9)
}

fn geometry_one(n_dot: f64, roughness: f64) -> f64 {
    let r = clamp01(roughness).max(MIN_ROUGHNESS);
    let k = ((r + 1.0) * (r + 1.0)) / 8.0;
    let d = clamp01(n_dot);
    d / (d * (1.0 - k) + k).max(1e-9)
}

pub fn geometry_smith(n_dot_v: f64, n_dot_l: f64, roughness: f64) -> f64 {
    geometry_one(n_dot_v, roughness) * geometry_one(n_dot_l, roughness)
}

/// Full Cook-Torrance radiance for one light, clamped per channel to [0,1].
pub fn cook_torrance(input: &PbrInput) -> Vec3 {
    let n = normalize3(input.normal);
    let v = normalize3(input.view_dir);
    let l = normalize3(input.light_dir);
    let material = &input.material;
    let light = input.light_color;

    let n_dot_l = dot3(n, l).max(0.0);
    if n_dot_l <= 0.0 {
        return Vec3::ZERO;
    }
    let n_dot_v = dot3(n, v).max(1e-4);
    let half = normalize3(Vec3::new(v.x + l.x, v.y + l.y, v.z + l.z));
    let n_dot_h = dot3(n, half).max(0.0);
    let v_dot_h = dot3(v, half).max(0.0);

    let f0 = base_reflectance(material);
    let f = fresnel_schlick(v_dot_h, f0);
    let d = distribution_ggx(n_dot_h, material.roughness);
    let g = geometry_smith(n_dot_v, n_dot_l, material.roughness);
    let spec_scale = d * g / (4.0 * n_dot_v * n_dot_l).max(1e-6);

    let m = clamp01(material.metallic);
    let kd = Vec3::new((1.0 - f.x) * (1.0 - m), (1.0 - f.y) * (1.0 - m), (1.0 - f.z) * (1.0 - m));
    let diffuse_scale = 1.0 / std::f64::consts::PI;

    let out = Vec3::new(
        (kd.x * material.albedo.x * diffuse_scale + f.x * spec_scale) * light.x * input.intensity * n_dot_l,
        (kd.y * material.albedo.y * diffuse_scale + f.y * spec_scale) * light.y * input.intensity * n_dot_l,
        (kd.z * material.albedo.z * diffuse_scale + f.z * spec_scale) * light.z * input.intensity * n_dot_l,
    );
    Vec3::new(clamp01(out.x), clamp01(out.y), clamp01(out.z))
}

/// Specular normalised by the light's N·L, for comparing highlight shape.
pub fn specular_only(input: &PbrInput) -> f64 {
    let n = normalize3(input.normal);
    let v = normalize3(input.view_dir);
    let l = normalize3(input.light_dir);
    let n_dot_l = dot3(n, l).max(0.0);
    if n_dot_l <= 0.0 {
        return 0.0;
    }
    let n_dot_v = dot3(n, v).max(1e-4);
    let h = normalize3(Vec3::new(v.x + l.x, v.y + l.y, v.z + l.z));
    let n_dot_h = dot3(n, h).max(0.0);
    let f = fresnel_schlick(dot3(v, h).max(0.0), base_reflectance(&input.material));
    distribution_ggx(n_dot_h, input.material.roughness)
        * geometry_smith(n_dot_v, n_dot_l, input.material.roughness)
        / (4.0 * n_dot_v * n_dot_l).max(1e-6)
        * ((f.x + f.y + f.z) / 3.0)
}

fn white() -> Vec3 {
    Vec3::new(1.0, 1.0, 1.0)
}

pub struct PbrFeature;

impl Feature for PbrFeature {
    fn key(&self) -> &'static str {
        "pbr"
    }
    fn name(&self) -> &'static str {
        "PBR materials (Cook-Torrance)"
    }
    fn id(&self) -> u32 {
        58
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["cookTorrance", "fresnelSchlick", "distributionGgx", "geometrySmith", "baseReflectance"]
    }

    fn run(&self, c: &mut Checks) {
        let dielectric = PbrMaterial {
            albedo: Vec3::new(0.8, 0.7, 0.6),
            metallic: 0.0,
            roughness: 0.4,
        };
        c.close("a dielectric reflects four percent", base_reflectance(&dielectric).x, 0.04, 1e-9);
        let metal = PbrMaterial {
            albedo: Vec3::new(0.9, 0.7, 0.3),
            metallic: 1.0,
            roughness: 0.3,
        };
        c.close("a metal reflects its albedo", base_reflectance(&metal).x, 0.9, 1e-9);

        // Fresnel.
        let f0 = Vec3::new(0.04, 0.04, 0.04);
        c.close("head-on fresnel is F0", fresnel_schlick(1.0, f0).x, 0.04, 1e-9);
        c.close("grazing fresnel is total", fresnel_schlick(0.0, f0).x, 1.0, 1e-9);
        c.ok(
            "fresnel rises at grazing angles",
            fresnel_schlick(0.3, f0).x > fresnel_schlick(0.8, f0).x,
        );

        // GGX peak sharpens as roughness falls.
        let sharp = distribution_ggx(1.0, 0.1);
        let broad = distribution_ggx(1.0, 0.9);
        c.ok("a smooth surface has a much tighter highlight", sharp > broad * 10.0);
        c.ok(
            "the distribution peaks at the half angle",
            distribution_ggx(0.5, 0.5) < distribution_ggx(1.0, 0.5),
        );
        let zero = distribution_ggx(1.0, 0.0);
        c.ok("zero roughness stays finite", zero > 0.0 && zero.is_finite());

        // Geometry term is in (0,1].
        let g = geometry_smith(0.8, 0.8, 0.5);
        c.ok("geometry is a fraction", g > 0.0 && g <= 1.0);
        c.ok("grazing geometry is occluded more", geometry_smith(0.1, 0.1, 0.5) < g);

        let normal = Vec3::new(0.0, 1.0, 0.0);
        let view = normalize3(Vec3::new(0.7, 0.7, 0.0));

        // A metal has no diffuse lobe, so away from the highlight it is darker.
        let fill = normalize3(Vec3::new(-0.1, 1.0, 0.0));
        let dielectric_lit = cook_torrance(&PbrInput::new(normal, view, fill, dielectric));
        let metal_lit = cook_torrance(&PbrInput::new(normal, view, fill, metal));
        c.ok("the dielectric keeps a diffuse lobe", dielectric_lit.y > metal_lit.y);
        c.ok(
            "radiance clamps to one",
            dielectric_lit.y <= 1.0 && metal_lit.y <= 1.0,
        );
        c.ok("a lit dielectric returns light", dielectric_lit.y > 0.0);

        // Light from behind contributes nothing.
        let behind = cook_torrance(&PbrInput::new(
            normal,
            view,
            Vec3::new(0.0, -1.0, 0.0),
            dielectric,
        ));
        c.close("a back light contributes nothing", behind.y, 0.0, 1e-12);

        // The highlight is narrower when smooth.
        let smooth = PbrMaterial { roughness: 0.1, ..dielectric };
        let rough = PbrMaterial { roughness: 0.9, ..dielectric };
        let off_peak = normalize3(Vec3::new(0.85, 1.0, 0.0));
        c.ok(
            "a rough surface spreads its highlight off-peak",
            specular_only(&PbrInput::new(normal, view, off_peak, smooth))
                < specular_only(&PbrInput::new(normal, view, off_peak, rough)),
        );
        c.ok(
            "a smooth surface concentrates the highlight on-peak",
            specular_only(&PbrInput::new(normal, normal, normal, smooth))
                > specular_only(&PbrInput::new(normal, normal, normal, rough)),
        );

        // Intensity scales linearly until the clamp bites.
        let dim = cook_torrance(&PbrInput {
            intensity: 0.5,
            ..PbrInput::new(normal, view, fill, dielectric)
        });
        c.close("intensity scales the result", dim.y, dielectric_lit.y * 0.5, 1e-9);
        let hot = cook_torrance(&PbrInput {
            intensity: 1000.0,
            ..PbrInput::new(normal, view, fill, PbrMaterial { albedo: white(), ..dielectric })
        });
        c.close("extreme intensity clamps to white", hot.y, 1.0, 1e-12);

        // Metallic outside [0,1] is clamped rather than extrapolated.
        let over = PbrMaterial {
            albedo: Vec3::new(0.5, 0.5, 0.5),
            metallic: 5.0,
            roughness: 0.2,
        };
        c.close("metallic is clamped to one", base_reflectance(&over).x, 0.5, 1e-9);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::PbrFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
