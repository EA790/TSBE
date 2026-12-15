//! 3D lighting with a directional sun and point lights, ported from
//! `games/three/lighting3d.ts`.
//!
//! Lambert diffuse plus ambient, evaluated on the CPU so the host shader and the
//! gameplay lighting agree. The Lambert term is wrapped: a surface fully turned
//! away still gets a 0.15 floor so silhouettes never crush to black.

use crate::math3d::{dot3, normalize3};
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

pub const AMBIENT: Vec3 = Vec3::new(0.08, 0.09, 0.12);

#[derive(Clone, Copy, Debug)]
pub struct DirectionalLight {
    /// Unit vector pointing toward the light.
    pub direction: Vec3,
    pub color: Vec3,
    pub intensity: f64,
    /// False while the sun sets.
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PointLight {
    pub position: Vec3,
    pub color: Vec3,
    pub intensity: f64,
    pub range: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Material {
    pub albedo: Vec3,
    pub emissive: Vec3,
    /// 0 = matte, 1 = full specular; used by the specular term.
    pub shininess: f64,
}

/// Wrapped Lambert: full 1 when facing the light, a 0.15 floor when turned away.
pub fn lambert(normal: Vec3, direction: Vec3) -> f64 {
    let n = normalize3(normal);
    let d = normalize3(direction);
    let ndl = dot3(n, d);
    0.15 + 0.85 * clamp01(ndl * 0.5 + 0.5)
}

#[derive(Clone, Debug)]
pub struct Lighting3D {
    pub lights: Vec<DirectionalLight>,
    pub points: Vec<PointLight>,
    pub ambient: Vec3,
}

impl Default for Lighting3D {
    fn default() -> Self {
        Lighting3D { lights: Vec::new(), points: Vec::new(), ambient: AMBIENT }
    }
}

impl Lighting3D {
    pub fn new() -> Self {
        Lighting3D::default()
    }

    pub fn add(&mut self, light: DirectionalLight) -> usize {
        self.lights.push(DirectionalLight { direction: normalize3(light.direction), ..light });
        self.lights.len() - 1
    }

    pub fn add_point(&mut self, light: PointLight) -> Result<usize, String> {
        if light.range <= 0.0 {
            return Err("a point light needs a range".to_string());
        }
        self.points.push(light);
        Ok(self.points.len() - 1)
    }

    /// Accumulated light at a surface with unit normal `normal`.
    pub fn shade(&self, normal: Vec3, material: &Material, view_dir: Option<Vec3>) -> Vec3 {
        let n = normalize3(normal);
        let mut r = self.ambient.x * material.albedo.x;
        let mut g = self.ambient.y * material.albedo.y;
        let mut b = self.ambient.z * material.albedo.z;

        for light in &self.lights {
            if !light.enabled {
                continue;
            }
            let k = lambert(n, light.direction) * light.intensity;
            r += light.color.x * material.albedo.x * k;
            g += light.color.y * material.albedo.y * k;
            b += light.color.z * material.albedo.z * k;
            if let Some(view) = view_dir {
                if material.shininess > 0.0 {
                    let half = normalize3(Vec3::new(
                        light.direction.x + view.x,
                        light.direction.y + view.y,
                        light.direction.z + view.z,
                    ));
                    let spec = clamp01(dot3(n, half)).powf((material.shininess * 32.0).max(1.0));
                    let weight = spec * light.intensity * material.shininess * 0.4;
                    r += light.color.x * weight;
                    g += light.color.y * weight;
                    b += light.color.z * weight;
                }
            }
        }

        for point in &self.points {
            let d = point.position.length();
            if d >= point.range {
                continue;
            }
            let direction = Vec3::new(
                point.position.x / d.max(1e-6),
                point.position.y / d.max(1e-6),
                point.position.z / d.max(1e-6),
            );
            let falloff = (1.0 - d / point.range).powi(2);
            let k = lambert(n, direction) * point.intensity * falloff;
            r += point.color.x * material.albedo.x * k;
            g += point.color.y * material.albedo.y * k;
            b += point.color.z * material.albedo.z * k;
        }

        Vec3::new(
            clamp01(r + material.emissive.x),
            clamp01(g + material.emissive.y),
            clamp01(b + material.emissive.z),
        )
    }

    /// Three-band terminator for stylised shading.
    pub fn shaded(&self, normal: Vec3, material: &Material, bands: f64) -> Vec3 {
        let lit = self.shade(normal, material, None);
        let level = (((lit.x + lit.y + lit.z) / 3.0) * bands).round() / bands;
        let level = clamp01(level);
        Vec3::new(level, level, level)
    }

    /// Brightness only, for gameplay visibility checks.
    pub fn luminance(&self, normal: Vec3, material: &Material) -> f64 {
        let c = self.shade(normal, material, None);
        c.x * 0.299 + c.y * 0.587 + c.z * 0.114
    }

    pub fn set_sun(&mut self, intensity: f64) {
        if let Some(sun) = self.lights.first_mut() {
            sun.intensity = intensity.max(0.0);
        }
    }
}

fn sun() -> DirectionalLight {
    DirectionalLight {
        direction: Vec3::new(-0.4, 0.85, 0.35),
        color: Vec3::new(1.0, 0.96, 0.88),
        intensity: 1.0,
        enabled: true,
    }
}

fn white_material() -> Material {
    Material { albedo: Vec3::new(1.0, 1.0, 1.0), ..Default::default() }
}

pub struct Lighting3dFeature;

impl Feature for Lighting3dFeature {
    fn key(&self) -> &'static str {
        "lighting3d"
    }
    fn name(&self) -> &'static str {
        "3D lighting (directional)"
    }
    fn id(&self) -> u32 {
        54
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Lighting3D.add", "addPoint", "shade", "shaded", "luminance", "setSun", "lambert"]
    }

    fn run(&self, c: &mut Checks) {
        let mut world = Lighting3D::new();
        let sun_index = world.add(sun());
        c.ok("sun points upward toward the light", world.lights[sun_index].direction.y > 0.0);

        let white = white_material();
        let up = Vec3::new(0.0, 1.0, 0.0);
        let down = Vec3::new(0.0, -1.0, 0.0);
        let facing = world.shade(up, &white, None);
        let away = world.shade(down, &white, None);
        c.ok("surfaces facing the sun are brighter", facing.y > away.y);
        c.ok("back faces still receive ambient", away.y > 0.0);
        c.ok("channels clamp to one", facing.y <= 1.0);

        let dark = world.luminance(down, &white);
        let bright = world.luminance(up, &white);
        c.ok("contrast between light and shade", bright > dark * 2.0);

        let red = Material { albedo: Vec3::new(1.0, 0.0, 0.0), ..Default::default() };
        let red_lit = world.shade(up, &red, None);
        c.ok("albedo tints the light", red_lit.x > red_lit.y && red_lit.x > red_lit.z);
        c.close("no green in a pure red surface", red_lit.y, 0.0, 1e-9);

        // Intensity scales, zero means ambient only.
        world.lights[sun_index].intensity = 0.0;
        c.close(
            "zero intensity leaves ambient",
            world.shade(up, &white, None).y,
            world.ambient.y,
            1e-9,
        );
        world.lights[sun_index].intensity = 1.0;

        // Disabled lights contribute nothing.
        world.lights[sun_index].enabled = false;
        c.close(
            "disabled light is ignored",
            world.shade(up, &white, None).y,
            world.ambient.y,
            1e-9,
        );
        world.lights[sun_index].enabled = true;

        // A point light fades with distance.
        let mut lamp = Lighting3D::new();
        let torch = lamp
            .add_point(PointLight {
                position: Vec3::new(0.0, 1.0, 0.0),
                color: Vec3::new(1.0, 0.8, 0.5),
                intensity: 1.0,
                range: 10.0,
            })
            .unwrap();
        let close = lamp.shade(up, &white, None);
        lamp.points[torch].position = Vec3::new(0.0, 9.0, 0.0);
        let farther = lamp.shade(up, &white, None);
        c.ok("point light falls off with distance", close.y > farther.y);
        lamp.points[torch].position = Vec3::new(0.0, 40.0, 0.0);
        c.close(
            "point light is silent past its range",
            lamp.shade(up, &white, None).y,
            lamp.ambient.y,
            1e-9,
        );

        // Emissive raises the result.
        let glow = Material {
            albedo: Vec3::ZERO,
            emissive: Vec3::new(0.6, 0.2, 0.0),
            shininess: 0.0,
        };
        c.close("emissive is added", world.shade(up, &glow, None).x, 0.6, 1e-9);

        // Lambert wraps back faces rather than clipping them to black.
        c.ok("back light keeps a little energy", lambert(down, up) > 0.0);
        c.close("full facing is full lambert", lambert(up, up), 1.0, 1e-9);

        let banded = world.shaded(up, &white, 4.0);
        c.ok(
            "banded shading is neutral",
            banded.x == banded.y && banded.y == banded.z,
        );

        c.ok(
            "zero-range point lights are rejected",
            lamp
                .add_point(PointLight {
                    position: Vec3::ZERO,
                    color: Vec3::new(1.0, 1.0, 1.0),
                    intensity: 1.0,
                    range: 0.0,
                })
                .is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::Lighting3dFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
