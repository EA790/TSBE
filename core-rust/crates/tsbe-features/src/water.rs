//! Water surface, ported from `games/three/water.ts`.
//!
//! Waves are directional sines summed in world space. The surface normal comes
//! from central differences of the height field, the colour is a depth tint with
//! optional foam, and the sun glint is a fresnel-weighted reflected lobe.

use crate::math3d::{mix3, normalize3};
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

#[derive(Clone, Copy, Debug)]
pub struct Wave {
    pub amplitude: f64,
    pub wavelength: f64,
    pub speed: f64,
    pub direction: Vec3,
    pub phase: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct WaterColors {
    pub shallow: Vec3,
    pub deep: Vec3,
}

#[derive(Clone, Debug)]
pub struct Water {
    pub waves: Vec<Wave>,
    pub colors: WaterColors,
}

impl Water {
    pub fn new(waves: Vec<Wave>) -> Result<Self, String> {
        let mut stored = Vec::with_capacity(waves.len());
        for wave in waves {
            if !(wave.amplitude >= 0.0) {
                return Err("a wave needs a non-negative amplitude".to_string());
            }
            if !(wave.wavelength > 0.0) {
                return Err("a wave needs a wavelength".to_string());
            }
            let len = (wave.direction.x * wave.direction.x + wave.direction.z * wave.direction.z)
                .sqrt();
            let len = if len == 0.0 { 1.0 } else { len };
            stored.push(Wave {
                direction: Vec3::new(wave.direction.x / len, 0.0, wave.direction.z / len),
                ..wave
            });
        }
        Ok(Water {
            waves: stored,
            colors: WaterColors {
                shallow: Vec3::new(0.25, 0.62, 0.6),
                deep: Vec3::new(0.02, 0.11, 0.24),
            },
        })
    }

    pub fn calm(&self) -> bool {
        self.waves.iter().all(|w| w.amplitude == 0.0)
    }

    /// Sum of all wave heights at a world position and time.
    pub fn height_at(&self, x: f64, z: f64, time: f64) -> f64 {
        let mut height = 0.0;
        for wave in &self.waves {
            let k = (std::f64::consts::PI * 2.0) / wave.wavelength;
            let omega = k * wave.speed;
            let along = wave.direction.x * x + wave.direction.z * z;
            height += wave.amplitude * (k * along - omega * time + wave.phase).sin();
        }
        height
    }

    /// Unit normal from central differences of the height field.
    pub fn normal_at(&self, x: f64, z: f64, time: f64, step: f64) -> Vec3 {
        let h = step.max(1e-3);
        let dhdx = (self.height_at(x + h, z, time) - self.height_at(x - h, z, time)) / (2.0 * h);
        let dhdz = (self.height_at(x, z + h, time) - self.height_at(x, z - h, time)) / (2.0 * h);
        normalize3(Vec3::new(-dhdx, 1.0, -dhdz))
    }

    /// Schlick fresnel, `cos_theta` = dot(view, normal).
    pub fn fresnel(&self, cos_theta: f64, f0: f64) -> f64 {
        let c = clamp01(cos_theta);
        f0 + (1.0 - f0) * (1.0 - c).powi(5)
    }

    /// Surface colour for a given water depth below the surface.
    pub fn color_at(&self, depth: f64, max_depth: f64, foam: f64) -> Vec3 {
        let t = clamp01(depth / max_depth.max(1e-3));
        let base = mix3(self.colors.shallow, self.colors.deep, t);
        if foam <= 0.0 {
            return base;
        }
        let white = Vec3::new(0.92, 0.96, 0.98);
        mix3(base, white, clamp01(foam))
    }

    /// Sun glint strength; the highlight is the fresnel-weighted reflected lobe.
    pub fn glint(&self, view_dir: Vec3, normal: Vec3, sun_dir: Vec3, sharpness: f64) -> f64 {
        let n = normalize3(normal);
        let v = normalize3(view_dir);
        let l = normalize3(sun_dir);
        let nl = n.x * l.x + n.y * l.y + n.z * l.z;
        let reflected = Vec3::new(2.0 * n.x * nl - l.x, 2.0 * n.y * nl - l.y, 2.0 * n.z * nl - l.z);
        let facing = clamp01(reflected.x * v.x + reflected.y * v.y + reflected.z * v.z);
        facing.powf(sharpness) * self.fresnel(clamp01(n.x * v.x + n.y * v.y + n.z * v.z), 0.02)
    }

    /// Fraction of the surface covered by foam near a shore.
    pub fn foam_at(&self, shore_distance: f64, width: f64) -> f64 {
        if width <= 0.0 {
            return 0.0;
        }
        let t = shore_distance.abs() / width;
        clamp01(1.0 - t) * (1.0 - clamp01(t))
    }
}

fn wave() -> Wave {
    Wave {
        amplitude: 0.5,
        wavelength: 8.0,
        speed: 1.5,
        direction: Vec3::new(1.0, 0.0, 0.0),
        phase: 0.0,
    }
}

pub struct WaterFeature;

impl Feature for WaterFeature {
    fn key(&self) -> &'static str {
        "water"
    }
    fn name(&self) -> &'static str {
        "Water (waves, fresnel)"
    }
    fn id(&self) -> u32 {
        56
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Water.heightAt", "normalAt", "fresnel", "colorAt", "glint", "foamAt"]
    }

    fn run(&self, c: &mut Checks) {
        let single = Water::new(vec![wave()]).unwrap();
        c.close("a sine crest starts at zero", single.height_at(0.0, 0.0, 0.0), 0.0, 1e-9);
        c.close("a quarter wavelength is the crest", single.height_at(2.0, 0.0, 0.0), 0.5, 1e-9);
        c.close("a half wavelength is back to zero", single.height_at(4.0, 0.0, 0.0), 0.0, 1e-9);
        c.close("three quarters is the trough", single.height_at(6.0, 0.0, 0.0), -0.5, 1e-9);
        c.close("a wave ignores the perpendicular axis", single.height_at(0.0, 5.0, 0.0), 0.0, 1e-9);

        // The crest travels.
        let period = 8.0 / 1.5;
        c.close(
            "the crest advances with time",
            single.height_at(2.0, 0.0, period / 4.0),
            0.0,
            1e-9,
        );
        c.close(
            "the trough arrives where the crest was",
            single.height_at(0.0, 0.0, period / 4.0),
            -0.5,
            1e-9,
        );

        // Superposition is literal addition.
        let two = Water::new(vec![
            wave(),
            Wave {
                amplitude: 0.25,
                wavelength: 4.0,
                speed: 1.0,
                direction: Vec3::new(0.0, 0.0, 1.0),
                phase: 0.0,
            },
        ])
        .unwrap();
        c.close(
            "waves add",
            two.height_at(1.0, 1.0, 0.0),
            single.height_at(1.0, 0.0, 0.0) + 0.25 * ((std::f64::consts::PI * 2.0) / 4.0).sin(),
            1e-9,
        );

        let flat = Water::new(Vec::new()).unwrap();
        c.ok("no waves is calm", flat.calm());
        c.close("calm water is flat", flat.height_at(100.0, -40.0, 3.0), 0.0, 1e-12);
        c.close("calm water has an up normal", flat.normal_at(5.0, 5.0, 0.0, 0.1).y, 1.0, 1e-9);

        let n = single.normal_at(3.0, 1.0, 0.5, 0.1);
        c.close(
            "wave normals are unit length",
            (n.x * n.x + n.y * n.y + n.z * n.z).sqrt(),
            1.0,
            1e-9,
        );
        c.ok("a travelling wave tilts the normal", n.x.abs() > 0.0);
        c.close("a wave along x does not tilt along z", n.z, 0.0, 1e-6);

        // Fresnel: low head-on, high at grazing.
        c.close("head-on reflection is the base reflectance", single.fresnel(1.0, 0.02), 0.02, 1e-9);
        c.close("grazing reflection is total", single.fresnel(0.0, 0.02), 1.0, 1e-9);
        c.ok(
            "fresnel rises as the view flattens",
            single.fresnel(0.2, 0.02) > single.fresnel(0.8, 0.02),
        );

        // Depth tint: shallow is lighter than deep.
        let shallow = single.color_at(0.0, 20.0, 0.0);
        let deep = single.color_at(100.0, 20.0, 0.0);
        c.ok("shallows are brighter than the deep", shallow.y > deep.y);
        c.close("past max depth the colour is the deep colour", deep.y, single.colors.deep.y, 1e-9);
        c.close(
            "max depth is configurable",
            single.color_at(50.0, 50.0, 0.0).y,
            single.colors.deep.y,
            1e-9,
        );
        let foam = single.color_at(0.0, 20.0, 1.0);
        c.ok(
            "foam washes the colour toward white",
            foam.x > shallow.x && foam.y > shallow.y,
        );

        // Glint is brightest when the view mirrors the sun about the surface.
        let mirrored_view = normalize3(Vec3::new(0.0, 1.0, 1.0));
        let sun_low = normalize3(Vec3::new(0.0, 1.0, -1.0));
        c.ok(
            "a mirrored view catches the glint",
            single.glint(mirrored_view, Vec3::new(0.0, 1.0, 0.0), sun_low, 64.0) > 0.01,
        );
        c.close(
            "the glint falls away off-axis",
            single.glint(Vec3::new(1.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), sun_low, 64.0),
            0.0,
            1e-9,
        );

        c.close("foam is strongest at the shoreline", single.foam_at(0.0, 0.6), 1.0, 1e-9);
        c.close("foam fades away from the shore", single.foam_at(5.0, 0.6), 0.0, 1e-9);

        c.ok(
            "zero-wavelength waves are rejected",
            Water::new(vec![Wave { wavelength: 0.0, ..wave() }]).is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::WaterFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
