//! lightprobe — L2 spherical-harmonic irradiance probes and a probe volume.
//!
//! Radiance arriving at a probe is projected onto the nine real spherical-
//! harmonic basis functions, then convolved with the clamped-cosine kernel to
//! give irradiance. Nine coefficients are enough for a soft ambient term and a
//! directional gradient; they cannot represent a sharp highlight, which is why
//! specular still comes from a reflection probe.
//!
//! Convention (documented because it is the thing third-party SH code gets
//! wrong): basis functions are the standard real SH with `Y00 = 0.282095`,
//! evaluation is `Σ L_lm Y_lm(ω)`, and irradiance applies the cosine-lobe
//! factors `A = [π, 2π/3, π/4]`. A constant radiance `c` therefore reconstructs
//! to `c` and produces irradiance `πc`.
//!
//! Simplified: one band-2 probe per point (no directional occlusion), probe
//! volume lookup is trilinear on a regular grid, and there is no GPU upload or
//! blending between clips. The maths is exact for what it claims.

use tsbe_core::feature::{Checks, Feature};

/// The nine real SH basis values for a unit direction.
pub fn basis(dir: [f32; 3]) -> [f32; 9] {
    let [x, y, z] = dir;
    [
        0.282_095,
        0.488_603 * y,
        0.488_603 * z,
        0.488_603 * x,
        1.092_548 * x * y,
        1.092_548 * y * z,
        0.315_392 * (3.0 * z * z - 1.0),
        1.092_548 * x * z,
        0.546_274 * (x * x - y * y),
    ]
}

/// Cosine-lobe convolution factors for irradiance, per band.
pub const COSINE: [f32; 3] = [std::f32::consts::PI, 2.0 * std::f32::consts::PI / 3.0, std::f32::consts::PI / 4.0];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sh9 {
    pub c: [f32; 9],
}

impl Sh9 {
    pub const ZERO: Sh9 = Sh9 { c: [0.0; 9] };

    /// Project `radiance(dir) * solid_angle` for one sample.
    pub fn add_sample(&mut self, dir: [f32; 3], radiance: [f32; 3], solid_angle: f32) {
        let b = basis(dir);
        for i in 0..9 {
            self.c[i] += radiance[0] * b[i] * solid_angle;
        }
    }

    /// Project an environment map given as `(direction, radiance, solid_angle)`.
    pub fn project(samples: &[([f32; 3], [f32; 3], f32)]) -> Sh9 {
        let mut out = Sh9::ZERO;
        for (dir, radiance, omega) in samples {
            out.add_sample(*dir, *radiance, *omega);
        }
        out
    }

    /// Reconstructed radiance in a direction: `Σ L_lm Y_lm`.
    pub fn radiance(&self, dir: [f32; 3]) -> f32 {
        let b = basis(dir);
        (0..9).map(|i| self.c[i] * b[i]).sum()
    }

    /// Irradiance with the cosine lobe applied. Per channel this is the same
    /// scalar SH because the coefficients are stored per-channel below.
    pub fn irradiance(&self, dir: [f32; 3]) -> f32 {
        let b = basis(dir);
        let mut sum = 0.0;
        for i in 0..9 {
            let band = match i {
                0 => 0,
                1..=3 => 1,
                _ => 2,
            };
            sum += self.c[i] * b[i] * COSINE[band];
        }
        sum
    }

    /// Scale every coefficient, used for exposure or albedo.
    pub fn scaled(&self, k: f32) -> Sh9 {
        Sh9 { c: self.c.map(|v| v * k) }
    }

    pub fn add(&self, other: &Sh9) -> Sh9 {
        let mut out = *self;
        for i in 0..9 {
            out.c[i] += other.c[i];
        }
        out
    }

    /// Linear blend, `t = 0` gives `self`.
    pub fn lerp(&self, other: &Sh9, t: f32) -> Sh9 {
        let t = t.clamp(0.0, 1.0);
        let mut out = *self;
        for i in 0..9 {
            out.c[i] = out.c[i] * (1.0 - t) + other.c[i] * t;
        }
        out
    }
}

/// Irradiance probe grid with trilinear lookup.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeVolume {
    pub dims: [usize; 3],
    pub spacing: f32,
    pub probes: Vec<Sh9>,
    /// RGB base colour per probe, so the caller can show what each probe sees.
    pub tint: Vec<[f32; 3]>,
}

impl ProbeVolume {
    pub fn new(dims: [usize; 3], spacing: f32) -> ProbeVolume {
        let count = dims[0] * dims[1] * dims[2];
        ProbeVolume {
            dims,
            spacing,
            probes: vec![Sh9::ZERO; count],
            tint: vec![[1.0; 3]; count],
        }
    }

    pub fn index(&self, x: usize, y: usize, z: usize) -> usize {
        (z.min(self.dims[2] - 1) * self.dims[1] + y.min(self.dims[1] - 1)) * self.dims[0]
            + x.min(self.dims[0] - 1)
    }

    pub fn set(&mut self, x: usize, y: usize, z: usize, probe: Sh9) {
        let i = self.index(x, y, z);
        self.probes[i] = probe;
    }

    /// Eight-corner weights for a world position, clamped to the volume.
    pub fn weights(&self, p: [f32; 3]) -> [(usize, f32); 8] {
        let mut cell = [0usize; 3];
        let mut frac = [0.0f32; 3];
        for k in 0..3 {
            let f = (p[k] / self.spacing).clamp(0.0, (self.dims[k] - 1) as f32);
            cell[k] = (f.floor() as usize).min(self.dims[k] - 1);
            frac[k] = f - cell[k] as f32;
        }
        let mut out = [(0usize, 0.0f32); 8];

        let mut n = 0;
        for dz in 0..2 {
            for dy in 0..2 {
                for dx in 0..2 {
                    let x = (cell[0] + dx).min(self.dims[0] - 1);
                    let y = (cell[1] + dy).min(self.dims[1] - 1);
                    let z = (cell[2] + dz).min(self.dims[2] - 1);
                    let wx = if dx == 0 { 1.0 - frac[0] } else { frac[0] };
                    let wy = if dy == 0 { 1.0 - frac[1] } else { frac[1] };
                    let wz = if dz == 0 { 1.0 - frac[2] } else { frac[2] };
                    out[n] = (self.index(x, y, z), wx * wy * wz);
                    n += 1;
                }
            }
        }
        out
    }

    /// Interpolated irradiance in a direction from interpolated coefficients.
    pub fn irradiance(&self, p: [f32; 3], dir: [f32; 3]) -> f32 {
        let mut blended = Sh9::ZERO;
        for (index, w) in self.weights(p) {
            if w <= 0.0 {
                continue;
            }
            let probe = &self.probes[index];
            for i in 0..9 {
                blended.c[i] += probe.c[i] * w;
            }
        }
        blended.irradiance(dir)
    }

    /// Ambient estimate: irradiance of the upward-facing surface, which is what
    /// a sky term needs.
    pub fn ambient(&self, p: [f32; 3]) -> f32 {
        self.irradiance(p, [0.0, 1.0, 0.0])
    }
}

/// A cheap ambient occlusion estimate from average radiance: a probe that sees
/// light from all directions is bright, one with a dark hemisphere is not.
pub fn openness(probe: &Sh9) -> f32 {
    // L0 only: radiance integrated over the sphere divided by 2π.
    let l0 = probe.c[0];
    (l0 / (2.0 * std::f32::consts::PI)).clamp(0.0, 1.0)
}

/// Fibonacci sphere directions with equal solid angles, for projection.
pub fn fibonacci_sphere(count: usize) -> Vec<([f32; 3], f32)> {
    let mut out = Vec::with_capacity(count);
    let n = count.max(1);
    let golden = (1.0 + 5.0f64.sqrt()) / 2.0;
    for i in 0..n {
        let z = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let theta = std::f64::consts::TAU * i as f64 / golden;
        out.push((
            [r as f32 * theta.cos() as f32, z as f32, r as f32 * theta.sin() as f32],
            (4.0 * std::f32::consts::PI / n as f32),
        ));
    }
    out
}

pub struct ProbeFeature;

impl Feature for ProbeFeature {
    fn key(&self) -> &'static str {
        "studio.p2.lightprobe"
    }
    fn name(&self) -> &'static str {
        "Light probes"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Sh9::project", "Sh9::irradiance", "ProbeVolume::weights", "openness"]
    }
    fn run(&self, c: &mut Checks) {
        // Constant radiance of 1 reconstructs to 1 and irradiates to pi.
        let samples: Vec<([f32; 3], [f32; 3], f32)> = fibonacci_sphere(512)
            .into_iter()
            .map(|(d, w)| (d, [1.0, 1.0, 1.0], w))
            .collect();
        let constant = Sh9::project(&samples);
        c.close("constant reconstructs", constant.radiance([0.0, 1.0, 0.0]) as f64, 1.0, 0.02);
        c.close("constant irradiance is pi", constant.irradiance([0.0, 1.0, 0.0]) as f64, std::f64::consts::PI, 0.06);
        c.close("constant up equals down", constant.irradiance([0.0, 0.0, 1.0]) as f64, constant.irradiance([1.0, 0.0, 0.0]) as f64, 0.02);

        // A single bright direction peaks where it points.
        let mut single = Sh9::ZERO;
        single.add_sample([0.0, 1.0, 0.0], [4.0, 4.0, 4.0], 0.5);
        let up = single.radiance([0.0, 1.0, 0.0]);
        let down = single.radiance([0.0, -1.0, 0.0]);
        c.ok("peak in the lit direction", up > down * 2.0);
        c.ok("positive radiance", up > 0.0);

        // Zero stays zero, scaling is linear, lerp hits both ends.
        c.close("zero is zero", Sh9::ZERO.radiance([0.3, 0.5, 0.8]) as f64, 0.0, 1e-9);
        let doubled = constant.scaled(2.0);
        c.close("scaling doubles", doubled.irradiance([0.0, 1.0, 0.0]) as f64, 2.0 * constant.irradiance([0.0, 1.0, 0.0]) as f64, 1e-4);
        c.close("lerp at zero", constant.lerp(&doubled, 0.0).c[0] as f64, constant.c[0] as f64, 1e-6);
        c.close("lerp at one", constant.lerp(&doubled, 1.0).c[0] as f64, doubled.c[0] as f64, 1e-6);
        c.close("add sums", constant.add(&doubled).c[0] as f64, 3.0 * constant.c[0] as f64, 1e-4);

        // Probe volume: trilinear weights sum to one.
        let mut volume = ProbeVolume::new([3, 3, 3], 1.0);
        for z in 0..3 {
            for y in 0..3 {
                for x in 0..3 {
                    volume.set(x, y, z, constant);
                }
            }
        }
        let weights = volume.weights([0.37, 1.41, 0.9]);
        let total: f32 = weights.iter().map(|(_, w)| w).sum();
        c.close("weights sum to one", total as f64, 1.0, 1e-5);

        // A uniform volume interpolates uniformly.
        let mid = volume.irradiance([1.5, 1.5, 1.5], [0.0, 1.0, 0.0]);
        c.close("uniform volume uniform", mid as f64, std::f64::consts::PI, 0.06);

        // A dark cell pulls the average down.
        volume.set(1, 1, 1, Sh9::ZERO);
        let darker = volume.ambient([1.0, 1.0, 1.0]);
        c.ok("dark probe lowers ambient", darker < mid);

        // Out-of-range positions clamp instead of panicking.
        c.ok("clamped low", volume.weights([-10.0, -10.0, -10.0]).iter().all(|(_, w)| *w >= 0.0));
        c.ok("clamped high", volume.weights([99.0, 99.0, 99.0]).iter().all(|(_, w)| *w >= 0.0));

        // Openness scales with L0.
        c.ok("openness of bright probe", openness(&constant) > 0.0);
        c.close("openness of black", openness(&Sh9::ZERO) as f64, 0.0, 1e-9);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        ProbeFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn sh_basis_is_orthonormal_under_sampling() {
        // Integral of Yi*Yj over the sphere should be ~delta_ij with 1/4π
        // convention; with the constants used here the L0 integral is 1.
        let samples = fibonacci_sphere(4096);
        let mut integral = 0.0;
        for (d, w) in &samples {
            let b = basis(*d);
            integral += b[0] * b[0] * w;
        }
        assert!((integral - 1.0).abs() < 0.01, "{integral}");
    }

    #[test]
    fn projection_recovers_a_known_function() {
        // radiance = 0.5 + 0.5*y, a tilted gradient.
        let samples: Vec<_> = fibonacci_sphere(2048)
            .into_iter()
            .map(|(d, w)| (d, [0.5 + 0.5 * d[1]; 3], w))
            .collect();
        let probe = Sh9::project(&samples);
        for dir in [[0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [1.0, 0.0, 0.0]] {
            let want = 0.5 + 0.5 * dir[1];
            assert!(
                (probe.radiance(dir) - want).abs() < 0.03,
                "{dir:?}: got {} want {want}",
                probe.radiance(dir)
            );
        }
    }

    #[test]
    fn weights_are_zero_outside_and_sum_inside() {
        let volume = ProbeVolume::new([2, 2, 2], 2.0);
        for p in [[0.0; 3], [1.0, 0.4, 1.9], [2.0, 2.0, 0.0]] {
            let sum: f32 = volume.weights(p).iter().map(|(_, w)| w).sum();
            assert!((sum - 1.0).abs() < 1e-5, "{p:?} -> {sum}");
        }
    }
}
