//! Procedural skybox, ported from `games/three/skybox.ts`.
//!
//! A vertical gradient from ground through horizon to zenith, plus a sun disc
//! with a soft edge. `sample` answers "what colour is that direction"; `face_for`
//! also splits a direction into a cube-map face and an in-face UV.

use crate::math3d::{mix3, normalize3, smooth_clamp};
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CubeFace {
    Px,
    Nx,
    Py,
    Ny,
    Pz,
    Nz,
}

impl CubeFace {
    pub fn as_str(&self) -> &'static str {
        match self {
            CubeFace::Px => "px",
            CubeFace::Nx => "nx",
            CubeFace::Py => "py",
            CubeFace::Ny => "ny",
            CubeFace::Pz => "pz",
            CubeFace::Nz => "nz",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CubeTexel {
    pub face: CubeFace,
    pub u: f64,
    pub v: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct SkyOptions {
    pub zenith: Option<Vec3>,
    pub horizon: Option<Vec3>,
    pub ground: Option<Vec3>,
    pub sun_direction: Option<Vec3>,
    pub sun_color: Option<Vec3>,
    pub sun_size: Option<f64>,
    pub sun_intensity: Option<f64>,
}

impl Default for SkyOptions {
    fn default() -> Self {
        SkyOptions {
            zenith: None,
            horizon: None,
            ground: None,
            sun_direction: None,
            sun_color: None,
            sun_size: None,
            sun_intensity: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Skybox {
    pub zenith: Vec3,
    pub horizon: Vec3,
    pub ground: Vec3,
    pub sun_direction: Vec3,
    pub sun_color: Vec3,
    pub sun_size: f64,
    pub sun_intensity: f64,
}

impl Default for Skybox {
    fn default() -> Self {
        Skybox::new(SkyOptions::default()).expect("the default sky is valid")
    }
}

impl Skybox {
    pub fn new(options: SkyOptions) -> Result<Self, String> {
        let mut sky = Skybox {
            zenith: Vec3::new(0.18, 0.35, 0.66),
            horizon: Vec3::new(0.76, 0.8, 0.82),
            ground: Vec3::new(0.24, 0.22, 0.2),
            sun_direction: Vec3::new(0.4, 0.55, -0.73),
            sun_color: Vec3::new(1.0, 0.93, 0.76),
            sun_size: 0.035,
            sun_intensity: 1.0,
        };
        if let Some(zenith) = options.zenith {
            sky.zenith = zenith;
        }
        if let Some(horizon) = options.horizon {
            sky.horizon = horizon;
        }
        if let Some(ground) = options.ground {
            sky.ground = ground;
        }
        if let Some(color) = options.sun_color {
            sky.sun_color = color;
        }
        if let Some(direction) = options.sun_direction {
            let len = (direction.x * direction.x + direction.y * direction.y + direction.z * direction.z)
                .sqrt();
            if !(len > 1e-9) {
                return Err("the sun needs a direction".to_string());
            }
            sky.sun_direction = direction;
        }
        // Always unit length, including the built-in default.
        let sun_len = (sky.sun_direction.x * sky.sun_direction.x
            + sky.sun_direction.y * sky.sun_direction.y
            + sky.sun_direction.z * sky.sun_direction.z)
            .sqrt();
        sky.sun_direction = Vec3::new(
            sky.sun_direction.x / sun_len,
            sky.sun_direction.y / sun_len,
            sky.sun_direction.z / sun_len,
        );
        if let Some(size) = options.sun_size {
            if !(size >= 0.0) {
                return Err("sun size must be non-negative".to_string());
            }
            sky.sun_size = size;
        }
        if let Some(intensity) = options.sun_intensity {
            sky.sun_intensity = clamp01(intensity);
        }
        Ok(sky)
    }

    /// Colour for a view direction; the direction is normalised first.
    pub fn sample(&self, direction: Vec3) -> Result<Vec3, String> {
        let len =
            (direction.x * direction.x + direction.y * direction.y + direction.z * direction.z).sqrt();
        if !(len > 1e-9) {
            return Err("a sky sample needs a direction".to_string());
        }
        let y = direction.y / len;

        let base = if y >= 0.0 {
            // Smoothstep keeps the horizon band wide instead of a hard seam.
            mix3(self.horizon, self.zenith, smooth_clamp(y))
        } else {
            mix3(self.horizon, self.ground, smooth_clamp(-y))
        };

        if self.sun_intensity <= 0.0 {
            return Ok(base);
        }
        let cos_angle = (direction.x * self.sun_direction.x
            + direction.y * self.sun_direction.y
            + direction.z * self.sun_direction.z)
            / len;
        let outer = self.sun_size.cos();
        let inner = (self.sun_size * 0.65).cos();
        if cos_angle <= outer {
            return Ok(base);
        }
        // Soft limb: full disc inside the inner radius, fading out at the edge.
        let t = clamp01((cos_angle - outer) / (inner - outer).max(1e-9));
        let amount = smooth_clamp(t) * self.sun_intensity;
        Ok(mix3(base, self.sun_color, amount))
    }

    /// Brightness of a direction, for exposure and eye adaptation.
    pub fn luminance(&self, direction: Vec3) -> f64 {
        let c = self.sample(direction).unwrap_or(Vec3::ZERO);
        c.x * 0.299 + c.y * 0.587 + c.z * 0.114
    }

    /// Which cube face a direction lands on, and where inside it.
    pub fn face_for(&self, direction: Vec3) -> Result<CubeTexel, String> {
        let len =
            (direction.x * direction.x + direction.y * direction.y + direction.z * direction.z).sqrt();
        if !(len > 1e-9) {
            return Err("a direction is needed to pick a face".to_string());
        }
        let x = direction.x / len;
        let y = direction.y / len;
        let z = direction.z / len;
        let ax = x.abs();
        let ay = y.abs();
        let az = z.abs();

        let (face, sc, tc) = if ax >= ay && ax >= az {
            (if x >= 0.0 { CubeFace::Px } else { CubeFace::Nx }, -z / ax, -y / ax)
        } else if ay >= az {
            (if y >= 0.0 { CubeFace::Py } else { CubeFace::Ny }, x / ay, z / ay)
        } else {
            (if z >= 0.0 { CubeFace::Pz } else { CubeFace::Nz }, x / az, -y / az)
        };
        Ok(CubeTexel { face, u: clamp01((sc + 1.0) / 2.0), v: clamp01((tc + 1.0) / 2.0) })
    }

    /// Renders the sky into a row-major RGB float buffer, for baking.
    pub fn bake(&self, width: usize, height: usize) -> Result<Vec<f32>, String> {
        if width < 1 || height < 1 {
            return Err("a sky bake needs a size".to_string());
        }
        let mut out = vec![0.0f32; width * height * 3];
        for y in 0..height {
            let pitch = std::f64::consts::PI * ((y as f64 + 0.5) / height as f64 - 0.5);
            for x in 0..width {
                let yaw = std::f64::consts::PI * 2.0 * ((x as f64 + 0.5) / width as f64);
                let dir = Vec3::new(
                    pitch.cos() * yaw.cos(),
                    pitch.sin(),
                    pitch.cos() * yaw.sin(),
                );
                let color = self.sample(dir).unwrap_or(Vec3::ZERO);
                let i = (y * width + x) * 3;
                out[i] = color.x as f32;
                out[i + 1] = color.y as f32;
                out[i + 2] = color.z as f32;
            }
        }
        Ok(out)
    }
}

pub struct SkyboxFeature;

impl Feature for SkyboxFeature {
    fn key(&self) -> &'static str {
        "skybox"
    }
    fn name(&self) -> &'static str {
        "Skybox (gradient, sun)"
    }
    fn id(&self) -> u32 {
        57
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Skybox.sample", "luminance", "faceFor", "bake"]
    }

    fn run(&self, c: &mut Checks) {
        let sky = Skybox::new(SkyOptions { sun_size: Some(0.1), ..SkyOptions::default() }).unwrap();
        let up = sky.sample(Vec3::new(0.0, 10.0, 0.0)).unwrap();
        let level = sky.sample(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        let down = sky.sample(Vec3::new(0.0, -10.0, 0.0)).unwrap();
        c.close("straight up is the zenith colour", up.y, sky.zenith.y, 1e-9);
        c.close("the horizon is the horizon colour", level.y, sky.horizon.y, 1e-9);
        c.close("straight down is the ground colour", down.y, sky.ground.y, 1e-9);
        let up_dir = Vec3::new(0.0, 1.0, 0.0);
        let down_dir = Vec3::new(0.0, -1.0, 0.0);
        let side = Vec3::new(1.0, 0.0, 0.0);
        c.ok(
            "the horizon band is brighter than the zenith",
            sky.luminance(side) > sky.luminance(up_dir),
        );
        c.ok(
            "the horizon band is brighter than the ground",
            sky.luminance(side) > sky.luminance(down_dir),
        );
        // Elevation must be fed as a unit vector.
        let at = |t: f64| {
            sky.sample(Vec3::new((1.0 - t * t).max(0.0).sqrt(), t, 0.0))
                .unwrap()
        };
        c.ok("the gradient darkens upward", at(0.2).y > at(0.6).y);
        c.close("the top of the gradient is the zenith", at(1.0).y, sky.zenith.y, 1e-9);

        // Sun disc.
        let sun = sky.sample(sky.sun_direction).unwrap();
        c.ok("the sun is bright", sun.x > 0.95);
        c.ok(
            "the sun outshines the sky",
            sky.luminance(sky.sun_direction) > sky.luminance(Vec3::new(0.0, 0.0, 1.0)),
        );
        let away = sky
            .sample(normalize3(Vec3::new(
                -sky.sun_direction.x,
                -sky.sun_direction.y,
                -sky.sun_direction.z,
            )))
            .unwrap();
        c.ok("the opposite direction is ordinary sky", away.x < 0.9);
        let dark = Skybox::new(SkyOptions { sun_intensity: Some(0.0), ..SkyOptions::default() })
            .unwrap();
        let sy = dark.sun_direction.y;
        let same_elevation = Vec3::new((1.0 - sy * sy).max(0.0).sqrt(), sy, 0.0);
        c.close(
            "zero intensity removes the disc",
            dark.sample(dark.sun_direction).unwrap().x,
            dark.sample(same_elevation).unwrap().x,
            1e-9,
        );

        // Cube faces.
        c.eq_str("+x is the right face", sky.face_for(Vec3::new(1.0, 0.0, 0.0)).unwrap().face.as_str(), "px");
        c.eq_str("-x is the left face", sky.face_for(Vec3::new(-1.0, 0.0, 0.0)).unwrap().face.as_str(), "nx");
        c.eq_str("+y is the top face", sky.face_for(Vec3::new(0.0, 1.0, 0.0)).unwrap().face.as_str(), "py");
        c.eq_str("-y is the bottom face", sky.face_for(Vec3::new(0.0, -1.0, 0.0)).unwrap().face.as_str(), "ny");
        c.eq_str("+z is the front face", sky.face_for(Vec3::new(0.0, 0.0, 1.0)).unwrap().face.as_str(), "pz");
        c.eq_str("-z is the back face", sky.face_for(Vec3::new(0.0, 0.0, -1.0)).unwrap().face.as_str(), "nz");
        let centre = sky.face_for(Vec3::new(1.0, 0.0, 0.0)).unwrap();
        c.close("the face centre is u=0.5", centre.u, 0.5, 1e-9);
        c.close("the face centre is v=0.5", centre.v, 0.5, 1e-9);

        // Every direction lands inside its face.
        let mut inside = true;
        for i in 0..64 {
            let theta = (i as f64 / 64.0) * std::f64::consts::PI * 2.0;
            let dir = Vec3::new(theta.cos(), (theta * 0.7).sin(), theta.sin());
            let texel = sky.face_for(dir).unwrap();
            if texel.u < 0.0 || texel.u > 1.0 || texel.v < 0.0 || texel.v > 1.0 {
                inside = false;
            }
        }
        c.ok("in-face UVs stay in [0,1]", inside);

        let baked = sky.bake(8, 4).unwrap();
        c.eq_usize("a bake produces RGB triples", baked.len(), 8 * 4 * 3);
        c.ok("the bake is not black", baked.iter().any(|v| *v > 0.0));
        c.ok("a zero direction is rejected", sky.sample(Vec3::ZERO).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::SkyboxFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
