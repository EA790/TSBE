//! #68 Occlusion culling (software Hi-Z), ported from
//! `games/three/occlusionCulling.ts`.
//!
//! Frustum culling answers "is it on screen". This answers "is it behind a
//! mountain", which is the expensive half: a wall of buildings hides an entire
//! street, and drawing it is wasted fill rate.
//!
//! Design: large occluders (terrain tiles, walls, buildings) are projected and
//! written into a low-resolution depth buffer holding the *nearest* surface per
//! texel. The buffer is reduced into a max-pyramid — every level 2x2 block stores
//! the furthest of its children, so it answers "the deepest point still covered
//! everywhere in this block".
//!
//! A candidate is occluded when its nearest corner is behind every occluder over
//! its screen rectangle. Two rules keep that safe:
//!
//!  - empty texels hold +Infinity, so an uncovered region can never hide anything;
//!  - a coarse level is only used when its texels lie fully *inside* the tested
//!    rectangle. Sampling a superset would let an occluder beside the object
//!    count as being in front of it, which is exactly the visible-hole bug.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

use crate::camera3d::{Camera3D, CameraMode};
use crate::math3d::{project_ndc, Mat4};

#[derive(Clone, Debug, PartialEq)]
pub struct Level {
    pub width: usize,
    pub height: usize,
    pub data: Vec<f64>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OcclusionStats {
    /// Occluder draw calls written into the buffer.
    pub occluders: usize,
    /// Texels the occluders cover.
    pub coverage: f64,
    /// Candidates tested since construction.
    pub tested: usize,
    /// Candidates rejected as hidden.
    pub occluded: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRect {
    pub x0: i64,
    pub y0: i64,
    pub x1: i64,
    pub y1: i64,
    /// NDC depth of the nearest corner.
    pub near: f64,
    /// NDC depth of the furthest corner.
    pub far: f64,
}

pub struct OcclusionCuller {
    pub width: usize,
    pub height: usize,
    /// Depth margin; also absorbs the coarseness of the pyramid.
    pub bias: f64,
    levels: Vec<Level>,
    occluder_count: usize,
    tested_count: usize,
    occluded_count: usize,
}

impl OcclusionCuller {
    pub fn new(width: usize, height: usize, bias: f64) -> Result<Self, String> {
        if width < 2 || height < 2 {
            return Err("an occlusion buffer needs at least 2x2 texels".to_string());
        }
        let width = width.max(2);
        let height = height.max(2);
        let bias = bias.max(0.0);
        let mut culler = OcclusionCuller {
            width,
            height,
            bias,
            levels: Vec::new(),
            occluder_count: 0,
            tested_count: 0,
            occluded_count: 0,
        };
        culler.levels = culler.fresh_levels();
        Ok(culler)
    }

    fn fresh_levels(&self) -> Vec<Level> {
        // +Infinity means "nothing covers this texel"; occluder depths only shrink.
        let base = Level {
            width: self.width,
            height: self.height,
            data: vec![f64::INFINITY; self.width * self.height],
        };
        let mut levels = vec![base];
        loop {
            let current = levels.last().unwrap();
            if current.width <= 1 && current.height <= 1 {
                break;
            }
            let width = ((current.width / 2).max(1)) as usize;
            let height = ((current.height / 2).max(1)) as usize;
            levels.push(Level {
                width,
                height,
                data: vec![0.0; width * height],
            });
        }
        reduce_pyramid(&mut levels);
        levels
    }

    pub fn pyramid_levels(&self) -> usize {
        self.levels.len()
    }

    /// Unoccluded depth buffer, row major.
    pub fn depth(&self) -> &[f64] {
        &self.levels[0].data
    }

    pub fn clear(&mut self) {
        self.levels = self.fresh_levels();
        self.occluder_count = 0;
    }

    /// Projects a world AABB to a clamped screen rectangle, or `None` if unusable.
    pub fn rect(&self, min: Vec3, max: Vec3, view_proj: &Mat4) -> Option<ScreenRect> {
        let mut x0 = f64::INFINITY;
        let mut y0 = f64::INFINITY;
        let mut x1 = f64::NEG_INFINITY;
        let mut y1 = f64::NEG_INFINITY;
        let mut near = f64::INFINITY;
        let mut far = f64::NEG_INFINITY;
        for x in [min.x, max.x] {
            for y in [min.y, max.y] {
                for z in [min.z, max.z] {
                    let ndc = project_ndc(view_proj, Vec3::new(x, y, z));
                    // A corner behind the eye makes the projection meaningless.
                    let Some(ndc) = ndc else {
                        return None;
                    };
                    let u = (ndc.x * 0.5 + 0.5) * self.width as f64;
                    let v = (ndc.y * 0.5 + 0.5) * self.height as f64;
                    x0 = x0.min(u);
                    y0 = y0.min(v);
                    x1 = x1.max(u);
                    y1 = y1.max(v);
                    near = near.min(ndc.z);
                    far = far.max(ndc.z);
                }
            }
        }
        if !x0.is_finite() {
            return None;
        }
        // Reject before clamping: clamping an off-screen box would pin it to the
        // border and make it look like it covers the edge.
        if x1 < 0.0 || y1 < 0.0 || x0 >= self.width as f64 || y0 >= self.height as f64 {
            return None;
        }
        let last_x = (self.width - 1) as f64;
        let last_y = (self.height - 1) as f64;
        Some(ScreenRect {
            x0: clamp(x0.floor(), 0.0, last_x) as i64,
            y0: clamp(y0.floor(), 0.0, last_y) as i64,
            x1: clamp(x1.ceil() - 1.0, 0.0, last_x) as i64,
            y1: clamp(y1.ceil() - 1.0, 0.0, last_y) as i64,
            near,
            far,
        })
    }

    /// Writes an occluder using its *nearest* surface depth: the texel now knows
    /// the closest thing blocking that pixel, which is what a depth test compares.
    pub fn add_occluder(&mut self, min: Vec3, max: Vec3, view_proj: &Mat4) -> bool {
        let Some(rect) = self.rect(min, max, view_proj) else {
            return false;
        };
        let depth = rect.near.max(0.0);
        let base = &mut self.levels[0].data;
        for y in rect.y0..=rect.y1 {
            for x in rect.x0..=rect.x1 {
                let i = y as usize * self.width + x as usize;
                if depth < base[i] {
                    base[i] = depth;
                }
            }
        }
        self.occluder_count += 1;
        self.rebuild();
        true
    }

    /// Reduces level 0 into the max pyramid.
    fn rebuild(&mut self) {
        reduce_pyramid(&mut self.levels);
    }

    /// Deepest occluder distance shared by the whole rectangle, using the
    /// coarsest pyramid level whose texels all fall inside it. +Infinity means
    /// "not fully covered", which keeps the result conservative.
    pub fn max_depth(&self, x0: i64, y0: i64, x1: i64, y1: i64) -> f64 {
        for l in (1..self.levels.len()).rev() {
            let target = &self.levels[l];
            let scale = 2f64.powi(l as i32);
            let tx0 = (x0 as f64 / scale).ceil() as i64;
            let ty0 = (y0 as f64 / scale).ceil() as i64;
            let tx1 = ((x1 + 1) as f64 / scale).floor() as i64 - 1;
            let ty1 = ((y1 + 1) as f64 / scale).floor() as i64 - 1;
            if tx1 < tx0 || ty1 < ty0 {
                continue;
            }
            if tx0 < 0 || ty0 < 0 || tx1 >= target.width as i64 || ty1 >= target.height as i64 {
                continue;
            }
            let mut best = f64::NEG_INFINITY;
            for y in ty0..=ty1 {
                for x in tx0..=tx1 {
                    let value = target.data[y as usize * target.width + x as usize];
                    if value > best {
                        best = value;
                    }
                }
            }
            return best;
        }
        // Fall back to the exact texels: always correct, just not accelerated.
        let base = &self.levels[0].data;
        let mut best = f64::NEG_INFINITY;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let value = base[y as usize * self.width + x as usize];
                if value > best {
                    best = value;
                }
            }
        }
        best
    }

    /// True when the box is behind everything already written.
    pub fn is_occluded(&mut self, min: Vec3, max: Vec3, view_proj: &Mat4) -> bool {
        self.tested_count += 1;
        let Some(rect) = self.rect(min, max, view_proj) else {
            return false;
        };
        let behind = self.max_depth(rect.x0, rect.y0, rect.x1, rect.y1);
        if behind == f64::INFINITY {
            return false;
        }
        let hidden = rect.near > behind + self.bias;
        if hidden {
            self.occluded_count += 1;
        }
        hidden
    }

    /// Fraction of the buffer covered by at least one occluder.
    pub fn coverage(&self) -> f64 {
        let base = &self.levels[0].data;
        let mut covered = 0;
        for value in base {
            if *value < f64::INFINITY {
                covered += 1;
            }
        }
        covered as f64 / base.len() as f64
    }

    pub fn stats(&self) -> OcclusionStats {
        OcclusionStats {
            occluders: self.occluder_count,
            coverage: self.coverage(),
            tested: self.tested_count,
            occluded: self.occluded_count,
        }
    }
}

/// Reduces every level into its parent as the maximum of each 2x2 block.
fn reduce_pyramid(levels: &mut [Level]) {
    for l in 1..levels.len() {
        let (child, parent) = levels.split_at_mut(l);
        let child = &child[l - 1];
        let parent = &mut parent[0];
        for y in 0..parent.height {
            for x in 0..parent.width {
                let mut best = f64::NEG_INFINITY;
                for dy in 0..2 {
                    for dx in 0..2 {
                        let sx = (child.width - 1).min(x * 2 + dx);
                        let sy = (child.height - 1).min(y * 2 + dy);
                        best = best.max(child.data[sy * child.width + sx]);
                    }
                }
                parent.data[y * parent.width + x] = best;
            }
        }
    }
}

pub struct OcclusionCullingFeature;

impl Feature for OcclusionCullingFeature {
    fn key(&self) -> &'static str {
        "occlusion-culling"
    }

    fn name(&self) -> &'static str {
        "Occlusion culling (Hi-Z)"
    }

    fn id(&self) -> u32 {
        63
    }

    fn group(&self) -> &'static str {
        "3d"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "OcclusionCuller.addOccluder",
            "isOccluded",
            "maxDepth",
            "coverage",
            "stats",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let v = |x: f64, y: f64, z: f64| Vec3::new(x, y, z);
        let wall_min = v(-20.0, -20.0, -10.0);
        let wall_max = v(20.0, 20.0, -10.0);
        let hidden_min = v(-1.0, -1.0, -30.0);
        let hidden_max = v(1.0, 1.0, -30.0);

        // Reuse the real camera projection rather than hand-building a matrix.
        let mut camera = Camera3D::new();
        camera.mode = CameraMode::Fps;
        camera.position = v(0.0, 0.0, 0.0);
        camera.yaw = 0.0;
        camera.pitch = 0.0;
        camera.aspect = 1.0;
        camera.fov = std::f64::consts::PI / 3.0;
        camera.near = 0.1;
        camera.far = 200.0;
        let vp = camera.view_projection();

        let mut hi = OcclusionCuller::new(64, 36, 0.002).unwrap();
        c.eq_usize(
            "a 64x36 buffer reduces to seven levels",
            hi.pyramid_levels(),
            7,
        );
        c.close("a fresh buffer is empty", hi.coverage(), 0.0, 0.0);

        // Nothing occludes yet, so nothing is hidden.
        c.ok(
            "an empty buffer hides nothing",
            !hi.is_occluded(hidden_min, hidden_max, &vp),
        );

        c.ok(
            "a wall is written",
            hi.add_occluder(wall_min, wall_max, &vp),
        );
        c.ok("the wall covers texels", hi.coverage() > 0.0);
        c.ok(
            "an object behind the wall is hidden",
            hi.is_occluded(hidden_min, hidden_max, &vp),
        );
        c.ok(
            "an object in front is visible",
            !hi.is_occluded(v(-1.0, -1.0, -5.0), v(1.0, 1.0, -5.0), &vp),
        );
        c.ok(
            "an object beside the wall is visible",
            !hi.is_occluded(v(50.0, -1.0, -30.0), v(52.0, 1.0, -30.0), &vp),
        );

        // The pyramid is conservative: coarse levels never report less depth.
        let max_fine = hi.max_depth(30, 12, 33, 23);
        let max_coarse = hi.max_depth(0, 0, 63, 35);
        c.ok("a wider query sees at least as far", max_coarse >= max_fine);

        // Clearing restores the empty buffer.
        hi.clear();
        c.close("clear empties the buffer", hi.coverage(), 0.0, 0.0);
        c.ok(
            "clear un-hides everything",
            !hi.is_occluded(hidden_min, hidden_max, &vp),
        );

        // Removing the occluder's effect: a hole means the thing behind shows through.
        let mut narrow = OcclusionCuller::new(32, 18, 0.002).unwrap();
        narrow.add_occluder(v(-3.0, -3.0, -20.0), v(3.0, 3.0, -20.0), &vp);
        c.ok(
            "a small occluder hides what is directly behind it",
            narrow.is_occluded(v(-1.0, -1.0, -40.0), v(1.0, 1.0, -40.0), &vp),
        );
        c.ok(
            "it does not hide what is off to the side",
            !narrow.is_occluded(v(12.0, -1.0, -40.0), v(14.0, 1.0, -40.0), &vp),
        );

        // Statistics add up.
        let stats = narrow.stats();
        c.eq_usize("the occluder count is one", stats.occluders, 1);
        c.ok("tests are counted", stats.tested >= 2);
        c.ok("rejections are counted", stats.occluded >= 1);
        c.close(
            "coverage is reported",
            stats.coverage,
            narrow.coverage(),
            1e-9,
        );

        let mut bad = false;
        if OcclusionCuller::new(1, 1, 0.002).is_err() {
            bad = true;
        }
        c.ok("tiny buffers are rejected", bad);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::OcclusionCullingFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
