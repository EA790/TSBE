//! Probe-grid global illumination.
//!
//! Real here: a 3D array of RGB irradiance probes, trilinear lookup whose eight
//! weights sum to one, direct diffuse transfer from a small triangle set, and a
//! probe-to-probe bounce that normalises every source probe's outgoing weights so
//! the total stays bounded by the incoming energy times the clamped albedo.
//!
//! Simplified: probes carry a single irradiance value and a fixed normal, not a
//! spherical-harmonic lobe, so directionality is one hemisphere rather than a full
//! irradiance field. The form factor is a distance falloff times normal alignment,
//! with no visibility ray and no solid-angle integral; each bounce drops edge energy
//! that leaves the grid. Triangle patches are emitters only (no receiver), and the
//! transfer is one diffuse bounce, not a radiosity solve. Negative albedo is clamped
//! to zero so a bad material cannot inject energy into the grid.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

/// A small emissive triangle patch used for direct probe lighting.
#[derive(Clone, Copy, Debug)]
pub struct Patch {
    pub centroid: Vec3,
    pub normal: Vec3,
    pub area: f64,
    pub emission: Vec3,
}

impl Patch {
    pub fn new(centroid: Vec3, normal: Vec3, area: f64, emission: Vec3) -> Self {
        Patch { centroid, normal: normal.normalized(), area: area.max(0.0), emission }
    }
}

/// A regular axis-aligned grid of irradiance probes.
#[derive(Clone, Debug)]
pub struct ProbeGrid {
    pub dims: [usize; 3],
    pub cell: f64,
    pub origin: Vec3,
    pub values: Vec<Vec3>,
    pub normals: Vec<Vec3>,
}

impl ProbeGrid {
    /// `dims` must be non-zero on every axis; `cell` must be positive.
    pub fn new(dims: [usize; 3], cell: f64, origin: Vec3) -> Self {
        let count = dims[0].max(1) * dims[1].max(1) * dims[2].max(1);
        let dims = [dims[0].max(1), dims[1].max(1), dims[2].max(1)];
        ProbeGrid {
            dims,
            cell: cell.abs().max(1.0e-4),
            origin,
            values: vec![Vec3::ZERO; count],
            normals: vec![Vec3::new(0.0, 1.0, 0.0); count],
        }
    }
    pub fn len(&self) -> usize { self.values.len() }
    pub fn is_empty(&self) -> bool { self.values.is_empty() }
    pub fn index(&self, i: usize, j: usize, k: usize) -> usize { i + self.dims[0] * (j + self.dims[1] * k) }
    pub fn position(&self, i: usize, j: usize, k: usize) -> Vec3 {
        self.origin.add(Vec3::new(
            i as f64 * self.cell,
            j as f64 * self.cell,
            k as f64 * self.cell,
        ))
    }
    pub fn set(&mut self, i: usize, j: usize, k: usize, value: Vec3) {
        let at = self.index(i, j, k);
        self.values[at] = value;
    }
    pub fn get(&self, i: usize, j: usize, k: usize) -> Vec3 { self.values[self.index(i, j, k)] }
    pub fn set_normal(&mut self, i: usize, j: usize, k: usize, normal: Vec3) {
        let at = self.index(i, j, k);
        self.normals[at] = normal.normalized();
    }

    /// Fill the whole grid with one constant irradiance field.
    pub fn fill(&mut self, value: Vec3) {
        for v in &mut self.values {
            *v = value;
        }
    }

    /// Bracket indices and blend weights for a world position. A coordinate
    /// outside the grid snaps to the boundary probe; the weights still sum to 1.
    pub fn trilinear_weights(&self, position: Vec3) -> ([usize; 8], [f64; 8]) {
        let mut lo = [0usize; 3];
        let mut hi = [0usize; 3];
        let mut frac = [0.0f64; 3];
        let local = [
            (position.x - self.origin.x) / self.cell,
            (position.y - self.origin.y) / self.cell,
            (position.z - self.origin.z) / self.cell,
        ];
        for axis in 0..3 {
            let max = (self.dims[axis] - 1) as f64;
            let x = local[axis].max(0.0).min(max);
            let base = x.floor() as usize;
            lo[axis] = base.min(self.dims[axis] - 1);
            hi[axis] = (base + 1).min(self.dims[axis] - 1);
            frac[axis] = if lo[axis] == hi[axis] { 0.0 } else { x - base as f64 };
        }

        let mut indices = [0usize; 8];
        let mut weights = [0.0f64; 8];
        let mut slot = 0;
        for k in 0..2 {
            for j in 0..2 {
                for i in 0..2 {
                    let wi = if i == 0 { 1.0 - frac[0] } else { frac[0] };
                    let wj = if j == 0 { 1.0 - frac[1] } else { frac[1] };
                    let wk = if k == 0 { 1.0 - frac[2] } else { frac[2] };
                    let ii = if i == 0 { lo[0] } else { hi[0] };
                    let jj = if j == 0 { lo[1] } else { hi[1] };
                    let kk = if k == 0 { lo[2] } else { hi[2] };
                    indices[slot] = self.index(ii, jj, kk);
                    weights[slot] = wi * wj * wk;
                    slot += 1;
                }
            }
        }
        (indices, weights)
    }

    /// Trilinearly interpolated irradiance at a world position.
    pub fn sample(&self, position: Vec3) -> Vec3 {
        let (indices, weights) = self.trilinear_weights(position);
        let mut out = Vec3::ZERO;
        for (&index, &weight) in indices.iter().zip(weights.iter()) {
            out = out.add(self.values[index].scale(weight));
        }
        out
    }

    /// Direct diffuse transfer from emissive patches. Form factor is
    /// `area * cos(probe) * cos(patch) / distance²`; the patch's own area is the
    /// only occlusion-scale term, because there is no ray visibility here.
    pub fn add_triangle_light(&mut self, patches: &[Patch]) {
        for probe in 0..self.len() {
            let position = self.probe_position(probe);
            let normal = self.normals[probe];
            let mut irradiance = Vec3::ZERO;
            for patch in patches {
                let to_patch = patch.centroid.sub(position);
                let dist2 = to_patch.dot(to_patch).max(1.0e-6);
                let direction = to_patch.normalized();
                let cos_probe = normal.dot(direction).max(0.0);
                let cos_patch = patch.normal.dot(direction.scale(-1.0)).max(0.0);
                if cos_probe <= 0.0 || cos_patch <= 0.0 {
                    continue;
                }
                let form = patch.area * cos_probe * cos_patch / (dist2 + patch.area.max(1.0e-4));
                irradiance = irradiance.add(patch.emission.scale(form));
            }
            self.values[probe] = self.values[probe].add(irradiance);
        }
    }
    fn probe_position(&self, index: usize) -> Vec3 {
        let i = index % self.dims[0];
        let j = (index / self.dims[0]) % self.dims[1];
        let k = index / (self.dims[0] * self.dims[1]);
        self.position(i, j, k)
    }

    /// One diffuse bounce. Each probe splits its energy across nearby probes in
    /// proportion to an approximated form factor; the weights are normalised, so
    /// the sum of outgoing energy is `incoming * albedo` per channel.
    pub fn propagate_bounce(&self, albedo: Vec3) -> Vec<Vec3> {
        let albedo = clamp_albedo(albedo);
        let mut out = vec![Vec3::ZERO; self.len()];
        let radius = self.cell * 1.75;
        let radius2 = radius * radius;
        for source in 0..self.len() {
            let energy = self.values[source];
            if energy.dot(energy) <= 1.0e-18 {
                continue;
            }
            let from = self.probe_position(source);
            let mut targets = Vec::new();
            let mut weights = Vec::new();
            for target in 0..self.len() {
                if target == source {
                    continue;
                }
                let delta = self.probe_position(target).sub(from);
                let dist2 = delta.dot(delta);
                if dist2 > radius2 || dist2 <= 1.0e-12 {
                    continue;
                }
                let direction = delta.normalized();
                let align_from = self.normals[source].dot(direction).max(0.0);
                let align_to = self.normals[target].dot(direction.scale(-1.0)).max(0.0);
                let alignment = 0.5 * (align_from + align_to);
                let weight = (0.05 + alignment) / (dist2 + 0.05);
                targets.push(target);
                weights.push(weight);
            }
            let total: f64 = weights.iter().sum();
            if total <= 0.0 {
                continue;
            }
            for (&target, &weight) in targets.iter().zip(weights.iter()) {
                let share = energy.scale(weight / total);
                out[target] = out[target].add(Vec3::new(
                    share.x * albedo.x,
                    share.y * albedo.y,
                    share.z * albedo.z,
                ));
            }
        }
        out
    }

    /// Sum of every probe's RGB value, for energy accounting.
    pub fn total_energy(&self) -> Vec3 { self.values.iter().fold(Vec3::ZERO, |a, b| a.add(*b)) }
}

/// Clamp albedo into [0,1] per channel. Negative input is treated as a material
/// error and cannot refund energy.
pub fn clamp_albedo(albedo: Vec3) -> Vec3 {
    Vec3::new(
        albedo.x.max(0.0).min(1.0),
        albedo.y.max(0.0).min(1.0),
        albedo.z.max(0.0).min(1.0),
    )
}

pub struct GiFeature;

impl Feature for GiFeature {
    fn key(&self) -> &'static str { "studio.p3.gi" }
    fn name(&self) -> &'static str { "Probe-grid global illumination" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &[
            "ProbeGrid::sample",
            "ProbeGrid::trilinear_weights",
            "ProbeGrid::add_triangle_light",
            "ProbeGrid::propagate_bounce",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let mut grid = ProbeGrid::new([5, 5, 5], 1.0, Vec3::ZERO);
        c.eq_usize("probe count", grid.len(), 125);
        c.eq_usize("default normal is up", {
            let n = grid.get(0, 0, 0);
            let _ = n;
            grid.normals[0].dot(Vec3::new(0.0, 1.0, 0.0)).round() as usize
        }, 1);

        // Constant fields interpolate exactly at any position.
        let constant = Vec3::new(0.25, 0.5, 0.75);
        grid.fill(constant);
        let sampled = grid.sample(Vec3::new(1.37, 2.11, 3.62));
        c.close("constant x", sampled.x, 0.25, 1.0e-12);
        c.close("constant y", sampled.y, 0.5, 1.0e-12);
        c.close("constant z", sampled.z, 0.75, 1.0e-12);

        // Weights sum to 1, inside and outside the grid.
        for position in [Vec3::new(0.4, 1.6, 2.2), Vec3::new(-3.0, 8.0, 2.0)] {
            let (_, weights) = grid.trilinear_weights(position);
            c.close("weights sum", weights.iter().sum(), 1.0, 1.0e-12);
        }

        // One bright probe decays with distance.
        grid.fill(Vec3::ZERO);
        grid.set(2, 2, 2, Vec3::new(4.0, 0.0, 0.0));
        let near = grid.sample(Vec3::new(2.0, 2.0, 2.0));
        let mid = grid.sample(Vec3::new(2.5, 2.0, 2.0));
        let far = grid.sample(Vec3::new(4.0, 2.0, 2.0));
        c.ok("bright probe at centre", near.x > 3.9);
        c.ok("single probe falls off", mid.x < near.x);
        c.ok("single probe reaches zero", far.x.abs() < 1.0e-12);

        // Direct patch light lands on the probe under it.
        let mut direct = ProbeGrid::new([3, 3, 3], 1.0, Vec3::ZERO);
        direct.add_triangle_light(&[Patch::new(
            Vec3::new(1.0, 2.0, 1.0),
            Vec3::new(0.0, -1.0, 0.0),
            1.0,
            Vec3::new(10.0, 10.0, 10.0),
        )]);
        let under = direct.get(1, 0, 1);
        c.ok("patch lights probe below", under.x > 0.0);
        c.ok("patch light is directional", direct.get(1, 2, 1).x < under.x);

        // Bounce cannot gain energy with white albedo.
        let before = direct.total_energy();
        let bounced = direct.propagate_bounce(Vec3::new(1.0, 1.0, 1.0));
        let after = bounced.iter().fold(Vec3::ZERO, |a, b| a.add(*b));
        c.ok("bounce does not gain", after.x <= before.x + 1.0e-9 && after.y <= before.y + 1.0e-9);

        // Negative albedo is clamped to zero, not used as a sign flip.
        let clamped = clamp_albedo(Vec3::new(-2.0, 0.5, 3.0));
        c.close("negative albedo clamps to zero", clamped.x, 0.0, 1.0e-12);
        c.close("albedo keeps mid value", clamped.y, 0.5, 1.0e-12);
        c.close("albedo clamps above one", clamped.z, 1.0, 1.0e-12);
        let dark = direct.propagate_bounce(Vec3::new(-1.0, -1.0, -1.0));
        c.ok("clamped black albedo absorbs", dark.iter().all(|v| v.length() < 1.0e-15));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        GiFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn constant_field_and_weights_are_exact() {
        let mut grid = ProbeGrid::new([4, 3, 2], 0.5, Vec3::new(-1.0, 0.0, 2.0));
        grid.fill(Vec3::new(1.0, 2.0, 3.0));
        let p = Vec3::new(0.2, 0.35, 2.6);
        let got = grid.sample(p);
        assert!((got.x - 1.0).abs() < 1.0e-12);
        assert!((got.y - 2.0).abs() < 1.0e-12);
        assert!((got.z - 3.0).abs() < 1.0e-12);
        let (_, w) = grid.trilinear_weights(p);
        assert!((w.iter().sum::<f64>() - 1.0).abs() < 1.0e-12);
        let (_, outside) = grid.trilinear_weights(Vec3::new(100.0, -100.0, 100.0));
        assert!((outside.iter().sum::<f64>() - 1.0).abs() < 1.0e-12);
    }

    #[test]
    fn bright_probe_falls_off_with_distance() {
        let mut grid = ProbeGrid::new([7, 7, 7], 1.0, Vec3::ZERO);
        grid.fill(Vec3::ZERO);
        grid.set(3, 3, 3, Vec3::new(8.0, 0.0, 0.0));
        let samples: Vec<f64> = [0.0, 0.5, 1.0, 1.5, 3.0]
            .iter()
            .map(|d| grid.sample(Vec3::new(3.0 + d, 3.0, 3.0)).x)
            .collect();
        for pair in samples.windows(2) {
            assert!(pair[0] >= pair[1]);
        }
        assert!(samples[0] > samples[1]);
        assert!(samples.last().copied().unwrap() < 1.0e-12);
    }

    #[test]
    fn bounce_never_gains_energy_and_clamps_albedo() {
        let mut grid = ProbeGrid::new([5, 5, 5], 1.0, Vec3::ZERO);
        grid.set(2, 2, 2, Vec3::new(3.0, 2.0, 1.0));
        let before = grid.total_energy();
        let out = grid.propagate_bounce(Vec3::new(1.0, 1.0, 1.0));
        let after = out.iter().fold(Vec3::ZERO, |a, b| a.add(*b));
        assert!(after.x <= before.x + 1.0e-9);
        assert!(after.y <= before.y + 1.0e-9);
        assert!(after.z <= before.z + 1.0e-9);
        assert!(after.x > 0.0);
        let neg = grid.propagate_bounce(Vec3::new(-1.0, -2.0, -3.0));
        assert!(neg.iter().all(|v| v.length() < 1.0e-15));
    }
}
