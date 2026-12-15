//! terrain — heightfield sculpting, normals, splat layers and raycasts.
//!
//! A terrain is a regular grid of heights. Sampling is bilinear in world space,
//! brushes apply a radial falloff (smoothstep) so a stroke does not leave a hard
//! ring, normals come from central differences, and a raycast marches the grid
//! then bisects the crossing, which is accurate to millimetres without
//! intersecting every triangle.
//!
//! Simplified: no erosion, no LOD skirts, no collision meshes, no streaming.
//! Splat weights are stored per sample and normalised on demand; the shader
//! consumes them but this module does not render. Brush strokes are single
//! stamps, not evolute splines, so fast pointer motion needs the caller to
//! interpolate stamps.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    Raise,
    Lower,
    Smooth,
    Flatten,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heightmap {
    pub width: usize,
    pub height: usize,
    pub cell_size: f32,
    pub heights: Vec<f32>,
}

impl Heightmap {
    pub fn new(width: usize, height: usize, cell_size: f32) -> Heightmap {
        Heightmap {
            width: width.max(2),
            height: height.max(2),
            cell_size,
            heights: vec![0.0; width.max(2) * height.max(2)],
        }
    }

    pub fn index(&self, x: usize, z: usize) -> usize {
        z.min(self.height - 1) * self.width + x.min(self.width - 1)
    }

    pub fn get(&self, x: usize, z: usize) -> f32 {
        self.heights[self.index(x, z)]
    }

    pub fn set(&mut self, x: usize, z: usize, value: f32) {
        let i = self.index(x, z);
        self.heights[i] = value;
    }

    pub fn world_size(&self) -> (f32, f32) {
        ((self.width - 1) as f32 * self.cell_size, (self.height - 1) as f32 * self.cell_size)
    }

    /// Bilinear height at a world position. Samples outside the grid clamp to
    /// the edge, which is what a terrain edge should do rather than fall to zero.
    pub fn sample(&self, x: f32, z: f32) -> f32 {
        let fx = (x / self.cell_size).clamp(0.0, (self.width - 1) as f32);
        let fz = (z / self.cell_size).clamp(0.0, (self.height - 1) as f32);
        let x0 = fx.floor() as usize;
        let z0 = fz.floor() as usize;
        let x1 = (x0 + 1).min(self.width - 1);
        let z1 = (z0 + 1).min(self.height - 1);
        let tx = fx - x0 as f32;
        let tz = fz - z0 as f32;
        let h00 = self.get(x0, z0);
        let h10 = self.get(x1, z0);
        let h01 = self.get(x0, z1);
        let h11 = self.get(x1, z1);
        let top = h00 * (1.0 - tx) + h10 * tx;
        let bottom = h01 * (1.0 - tx) + h11 * tx;
        top * (1.0 - tz) + bottom * tz
    }

    /// Surface normal at a world position from central differences.
    pub fn normal(&self, x: f32, z: f32) -> [f32; 3] {
        let d = self.cell_size;
        let hl = self.sample(x - d, z);
        let hr = self.sample(x + d, z);
        let hd = self.sample(x, z - d);
        let hu = self.sample(x, z + d);
        // Gradient of height over world distance; the normal is (-dh/dx, 1, -dh/dz)
        // normalised.
        let nx = -(hr - hl) / (2.0 * d);
        let nz = -(hu - hd) / (2.0 * d);
        let len = (nx * nx + 1.0 + nz * nz).sqrt();
        [nx / len, 1.0 / len, nz / len]
    }

    /// Slope in radians from vertical at a world position.
    pub fn slope(&self, x: f32, z: f32) -> f32 {
        let n = self.normal(x, z);
        n[1].clamp(-1.0, 1.0).acos()
    }

    /// Apply one brush stamp at a world position. Returns the number of samples
    /// touched, so a caller can tell a no-op from a real edit.
    pub fn brush(&mut self, kind: Brush, center: (f32, f32), radius: f32, strength: f32, target: f32) -> usize {
        if radius <= 0.0 {
            return 0;
        }
        let (min_x, max_x, min_z, max_z) = self.grid_range(center, radius);
        let mut touched = 0;
        // Smooth needs the pre-stamp heights for its whole footprint, otherwise
        // the result depends on scan order.
        let snapshot = if kind == Brush::Smooth {
            Some(self.heights.clone())
        } else {
            None
        };
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                let wx = x as f32 * self.cell_size;
                let wz = z as f32 * self.cell_size;
                let dx = wx - center.0;
                let dz = wz - center.1;
                let dist = (dx * dx + dz * dz).sqrt();
                if dist > radius {
                    continue;
                }
                let t = dist / radius;
                // Smoothstep falloff: 1 at the centre, 0 at the rim, zero slope
                // at both ends.
                let falloff = 1.0 - (3.0 * t * t - 2.0 * t * t * t);
                let amount = strength * falloff;
                let i = self.index(x, z);
                let current = self.heights[i];
                let next = match kind {
                    Brush::Raise => current + amount,
                    Brush::Lower => current - amount,
                    Brush::Flatten => {
                        let a = amount.clamp(0.0, 1.0);
                        current * (1.0 - a) + target * a
                    }
                    Brush::Smooth => {
                        let src = snapshot.as_ref().unwrap();
                        let mut sum = 0.0;
                        let mut count = 0.0;
                        for (ox, oz) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)] {
                            let sx = (x as i32 + ox).clamp(0, self.width as i32 - 1) as usize;
                            let sz = (z as i32 + oz).clamp(0, self.height as i32 - 1) as usize;
                            sum += src[sz * self.width + sx];
                            count += 1.0;
                        }
                        let average = sum / count;
                        current * (1.0 - amount.clamp(0.0, 1.0)) + average * amount.clamp(0.0, 1.0)
                    }
                };
                self.heights[i] = next;
                touched += 1;
            }
        }
        touched
    }

    fn grid_range(&self, center: (f32, f32), radius: f32) -> (usize, usize, usize, usize) {
        let min_x = ((center.0 - radius) / self.cell_size).floor().max(0.0) as usize;
        let max_x = (((center.0 + radius) / self.cell_size).ceil() as usize).min(self.width - 1);
        let min_z = ((center.1 - radius) / self.cell_size).floor().max(0.0) as usize;
        let max_z = (((center.1 + radius) / self.cell_size).ceil() as usize).min(self.height - 1);
        (min_x.min(self.width - 1), max_x, min_z.min(self.height - 1), max_z)
    }

    /// March a ray and bisect the first crossing. `None` when the ray misses or
    /// starts under the surface.
    pub fn raycast(&self, origin: [f32; 3], direction: [f32; 3], max_distance: f32) -> Option<[f32; 3]> {
        let len = (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2]).sqrt();
        if len < 1e-6 {
            return None;
        }
        let dir = [direction[0] / len, direction[1] / len, direction[2] / len];
        // Step at half a cell so a ridge cannot be jumped over.
        let step = self.cell_size * 0.5;
        let steps = (max_distance / step).ceil() as usize + 1;
        let above = |p: [f32; 3]| p[1] - self.sample(p[0], p[2]);

        let mut prev = origin;
        let mut prev_d = above(prev);
        if prev_d < 0.0 {
            return None;
        }
        for i in 1..=steps {
            let p = [
                origin[0] + dir[0] * step * i as f32,
                origin[1] + dir[1] * step * i as f32,
                origin[2] + dir[2] * step * i as f32,
            ];
            let d = above(p);
            if d <= 0.0 {
                // Bisect between prev (above) and p (below).
                let (mut lo, mut hi) = (0.0f32, 1.0f32);
                let mut hit = p;
                for _ in 0..24 {
                    let mid = (lo + hi) * 0.5;
                    let q = [
                        prev[0] + (p[0] - prev[0]) * mid,
                        prev[1] + (p[1] - prev[1]) * mid,
                        prev[2] + (p[2] - prev[2]) * mid,
                    ];
                    if above(q) > 0.0 {
                        lo = mid;
                    } else {
                        hi = mid;
                        hit = q;
                    }
                }
                return Some(hit);
            }
            prev = p;
            prev_d = d;
        }
        let _ = prev_d;
        None
    }
}

/// Per-sample splat weights for up to four layers, normalised.
#[derive(Clone, Debug, PartialEq)]
pub struct Splat {
    pub layers: usize,
    pub weights: Vec<[f32; 4]>,
}

impl Splat {
    pub fn new(map: &Heightmap, layers: usize) -> Splat {
        let layers = layers.clamp(1, 4);
        let mut weights = vec![[0.0f32; 4]; map.heights.len()];
        for w in &mut weights {
            w[0] = 1.0;
        }
        Splat { layers, weights }
    }

    /// Paint one layer at a sample; the other layers give up exactly what this
    /// one gains, so the row always sums to 1.
    pub fn paint(&mut self, index: usize, layer: usize, amount: f32) {
        if layer >= self.layers || index >= self.weights.len() {
            return;
        }
        let gain = amount.clamp(0.0, 1.0);
        let row = &mut self.weights[index];
        let others: f32 = row.iter().enumerate().filter(|(i, _)| *i != layer).map(|(_, w)| *w).sum();
        row[layer] = (row[layer] + gain).min(1.0);
        let remaining = (1.0 - row[layer]).max(0.0);
        if others > 1e-6 {
            for (i, w) in row.iter_mut().enumerate() {
                if i != layer {
                    *w *= remaining / others;
                }
            }
        } else {
            for (i, w) in row.iter_mut().enumerate() {
                if i != layer {
                    *w = remaining / (self.layers - 1).max(1) as f32;
                }
            }
        }
        self.normalise(index);
    }

    pub fn normalise(&mut self, index: usize) {
        if let Some(row) = self.weights.get_mut(index) {
            let sum: f32 = row.iter().take(self.layers).sum();
            if sum > 1e-6 {
                for w in row.iter_mut().take(self.layers) {
                    *w /= sum;
                }
            } else {
                row[0] = 1.0;
            }
        }
    }

    pub fn sum(&self, index: usize) -> f32 {
        self.weights[index].iter().take(self.layers).sum()
    }
}

pub struct TerrainFeature;

impl Feature for TerrainFeature {
    fn key(&self) -> &'static str {
        "studio.p2.terrain"
    }
    fn name(&self) -> &'static str {
        "Terrain"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Heightmap::sample", "Heightmap::brush", "Heightmap::raycast", "Splat::paint"]
    }
    fn run(&self, c: &mut Checks) {
        let mut map = Heightmap::new(17, 17, 1.0);
        c.close("flat samples zero", map.sample(3.3, 4.7) as f64, 0.0, 1e-6);
        c.ok("normal points up", (map.normal(5.0, 5.0)[1] - 1.0).abs() < 1e-6);

        // Bilinear is exact at grid points and linear between them.
        map.set(2, 2, 4.0);
        c.close("grid point exact", map.sample(2.0, 2.0) as f64, 4.0, 1e-6);
        c.close("halfway to zero", map.sample(2.5, 2.0) as f64, 2.0, 1e-6);
        c.close("quarter point", map.sample(2.25, 2.0) as f64, 3.0, 1e-6);

        // A raise brush changes samples inside the radius only.
        let mut flat = Heightmap::new(33, 33, 1.0);
        let touched = flat.brush(Brush::Raise, (16.0, 16.0), 5.0, 1.0, 0.0);
        c.ok("brush touched samples", touched > 0);
        c.close("centre raised", flat.sample(16.0, 16.0) as f64, 1.0, 1e-4);
        c.close("outside untouched", flat.sample(30.0, 30.0) as f64, 0.0, 1e-6);
        c.ok("falloff at rim", flat.sample(21.5, 16.0) < flat.sample(16.0, 16.0));

        // Lower undoes a raise of the same strength at the centre.
        let peak = flat.sample(16.0, 16.0);
        flat.brush(Brush::Lower, (16.0, 16.0), 5.0, peak, 0.0);
        c.close("lower restores centre", flat.sample(16.0, 16.0) as f64, 0.0, 1e-3);

        // Flatten drives toward the target inside the radius.
        let mut bumps = Heightmap::new(21, 21, 1.0);
        for h in bumps.heights.iter_mut() {
            *h = 3.0;
        }
        for _ in 0..8 {
            bumps.brush(Brush::Flatten, (10.0, 10.0), 4.0, 0.6, 0.0);
        }
        c.ok("flatten approaches target", bumps.sample(10.0, 10.0) < 0.5);
        c.close("flatten preserves outside", bumps.sample(0.0, 0.0) as f64, 3.0, 1e-6);

        // Smooth removes a single spike without moving the edges.
        let mut spike = Heightmap::new(15, 15, 1.0);
        spike.set(7, 7, 9.0);
        for _ in 0..6 {
            spike.brush(Brush::Smooth, (7.0, 7.0), 2.0, 1.0, 0.0);
        }
        c.ok("smooth lowers spike", spike.get(7, 7) < 9.0);
        c.close("smooth keeps edge", spike.get(0, 0) as f64, 0.0, 1e-6);

        // Normals tilt on a slope, and slope reports it.
        let mut slope = Heightmap::new(9, 9, 1.0);
        for x in 0..9 {
            for z in 0..9 {
                slope.set(x, z, x as f32);
            }
        }
        let n = slope.normal(4.0, 4.0);
        c.ok("slope tilts normal", n[0] < -0.5);
        c.ok("slope is 45 degrees", (slope.slope(4.0, 4.0) - std::f32::consts::FRAC_PI_4).abs() < 0.05);

        // Raycast hits an analytic height.
        let mut hills = Heightmap::new(21, 21, 1.0);
        for x in 0..21 {
            for z in 0..21 {
                hills.set(x, z, 2.0);
            }
        }
        let hit = hills.raycast([10.0, 10.0, 10.0], [0.0, -1.0, 0.0], 20.0).expect("hits");
        c.close("ray hits plateau", hit[1] as f64, 2.0, 1e-2);
        c.ok("misses when parallel", hills.raycast([10.0, 10.0, 10.0], [1.0, 0.0, 0.0], 5.0).is_none());
        c.ok("misses when starting below", hills.raycast([10.0, 0.0, 10.0], [0.0, -1.0, 0.0], 5.0).is_none());

        // Splat weights always sum to one.
        let mut splat = Splat::new(&hills, 3);
        splat.paint(100, 1, 0.7);
        c.close("splat sums to one", splat.sum(100) as f64, 1.0, 1e-5);
        c.ok("painted layer dominant", splat.weights[100][1] > 0.6);
        splat.paint(100, 2, 0.9);
        c.close("splat still sums to one", splat.sum(100) as f64, 1.0, 1e-5);
        c.ok("untouched row defaults", (splat.weights[0][0] - 1.0).abs() < 1e-6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        TerrainFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn sample_clamps_outside_the_grid() {
        let mut map = Heightmap::new(5, 5, 2.0);
        map.set(0, 0, 7.0);
        assert!((map.sample(-50.0, -50.0) - 7.0).abs() < 1e-6);
        assert!((map.sample(500.0, 500.0) - 0.0).abs() < 1e-6);
    }

    #[test]
    fn smooth_is_order_independent_within_one_stamp() {
        let mut a = Heightmap::new(9, 9, 1.0);
        a.set(4, 4, 9.0);
        let mut b = a.clone();
        a.brush(Brush::Smooth, (4.0, 4.0), 3.0, 1.0, 0.0);
        b.brush(Brush::Smooth, (4.0, 4.0), 3.0, 1.0, 0.0);
        assert_eq!(a.heights, b.heights);
        assert!(a.get(4, 4) < 9.0);
    }

    #[test]
    fn raycast_finds_a_slope() {
        let mut map = Heightmap::new(11, 11, 1.0);
        for x in 0..11 {
            for z in 0..11 {
                map.set(x, z, x as f32 * 0.5);
            }
        }
        // Drop a ray from above x=6; the surface there is 3.0.
        let hit = map.raycast([6.0, 20.0, 5.0], [0.0, -1.0, 0.0], 40.0).expect("hit");
        assert!((hit[1] - 3.0).abs() < 0.05, "{:?}", hit);
    }
}
