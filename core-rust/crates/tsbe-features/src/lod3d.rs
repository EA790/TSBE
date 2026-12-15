//! 3D LOD (level of detail), ported from `games/three/lod.ts`.
//!
//! An ordered list of meshes, each with the distance at which it takes over.
//! Selection is "first level whose distance is not yet exceeded", with
//! hysteresis so a camera bobbing at a boundary does not swap every frame, and
//! a screen-space-error path that accounts for FOV and resolution.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct LodLevel {
    pub mesh: String,
    /// Distance from the camera where this level begins.
    pub distance: f64,
    pub triangles: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct LodStats {
    pub levels: usize,
    pub selections: usize,
    pub switches: usize,
}

#[derive(Clone, Debug)]
pub struct LodGroup {
    pub levels: Vec<LodLevel>,
    current: usize,
    selections: usize,
    switches: usize,
}

impl LodGroup {
    pub fn new(levels: Vec<LodLevel>) -> Result<Self, String> {
        if levels.is_empty() {
            return Err("a LOD group needs at least one level".to_string());
        }
        let mut previous = f64::NEG_INFINITY;
        for level in &levels {
            if !(level.distance >= 0.0) {
                return Err(format!("level {} has a negative distance", level.mesh));
            }
            if level.distance < previous {
                return Err("LOD levels must be ordered by distance".to_string());
            }
            previous = level.distance;
        }
        Ok(LodGroup { levels, current: 0, selections: 0, switches: 0 })
    }

    /// Index of the level for a distance, ignoring hysteresis.
    pub fn index_for(&self, distance: f64) -> usize {
        for (i, level) in self.levels.iter().enumerate() {
            if distance <= level.distance {
                return i;
            }
        }
        self.levels.len() - 1
    }

    pub fn level_for(&self, distance: f64) -> &LodLevel {
        &self.levels[self.index_for(distance.max(0.0))]
    }

    /// Stateful selection with hysteresis.
    pub fn select(&mut self, distance: f64, hysteresis: f64) -> LodLevel {
        let d = distance.max(0.0);
        let target = self.index_for(d);
        self.selections += 1;
        if target != self.current {
            let margin = hysteresis.max(0.0);
            let current_start = self.levels[self.current].distance;
            let target_start = self.levels[target].distance;
            let going_coarser = target > self.current;
            if going_coarser {
                if d > current_start * (1.0 + margin) {
                    self.current = target;
                    self.switches += 1;
                }
            } else if d < target_start * (1.0 - margin) {
                self.current = target;
                self.switches += 1;
            }
        }
        self.levels[self.current].clone()
    }

    /// Forces a level, for prefetching or a cutscene.
    pub fn force(&mut self, index: usize) -> Result<LodLevel, String> {
        if index >= self.levels.len() {
            return Err(format!("no LOD level {index}"));
        }
        self.current = index;
        Ok(self.levels[index].clone())
    }

    pub fn current_index(&self) -> usize {
        self.current
    }

    /// Pixels covered by a feature `world_size` metres across at `distance`.
    pub fn screen_error(world_size: f64, distance: f64, fov_y: f64, viewport_height: f64) -> f64 {
        let d = distance.max(1e-3);
        (world_size * viewport_height) / (2.0 * d * (fov_y / 2.0).tan())
    }

    /// Picks a level from how many pixels the object covers.
    pub fn select_by_screen_error(
        &self,
        world_size: f64,
        distance: f64,
        fov_y: f64,
        viewport_height: f64,
        max_pixels: f64,
    ) -> &LodLevel {
        let error = Self::screen_error(world_size, distance, fov_y, viewport_height);
        let ratio = max_pixels.max(0.0) / error.max(1e-6);
        let level = (ratio.max(1e-6).log2()).floor();
        let index = if level < 0.0 { 0 } else { level as usize };
        let index = index.min(self.levels.len() - 1);
        &self.levels[index]
    }

    pub fn stats(&self) -> LodStats {
        LodStats { levels: self.levels.len(), selections: self.selections, switches: self.switches }
    }

    pub fn reset(&mut self) {
        self.current = 0;
        self.selections = 0;
        self.switches = 0;
    }
}

fn levels() -> Vec<LodLevel> {
    vec![
        LodLevel { mesh: "knight-high".to_string(), distance: 10.0, triangles: 12000 },
        LodLevel { mesh: "knight-mid".to_string(), distance: 30.0, triangles: 3000 },
        LodLevel { mesh: "knight-low".to_string(), distance: 80.0, triangles: 400 },
        LodLevel { mesh: "knight-billboard".to_string(), distance: f64::INFINITY, triangles: 2 },
    ]
}

pub struct Lod3dFeature;

impl Feature for Lod3dFeature {
    fn key(&self) -> &'static str {
        "lod"
    }
    fn name(&self) -> &'static str {
        "3D LOD"
    }
    fn id(&self) -> u32 {
        60
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["LodGroup.select", "levelFor", "indexFor", "selectByScreenError", "screenError"]
    }

    fn run(&self, c: &mut Checks) {
        let mut lod = LodGroup::new(levels()).unwrap();
        c.eq_str("close geometry uses the full mesh", &lod.level_for(0.0).mesh, "knight-high");
        c.eq_str(
            "the boundary belongs to the finer level",
            &lod.level_for(10.0).mesh,
            "knight-high",
        );
        c.eq_str(
            "just past the boundary switches down",
            &lod.level_for(10.01).mesh,
            "knight-mid",
        );
        c.eq_str("the second boundary holds", &lod.level_for(30.0).mesh, "knight-mid");
        c.eq_str(
            "far geometry uses the billboard",
            &lod.level_for(1000.0).mesh,
            "knight-billboard",
        );
        c.ok(
            "levels get cheaper with distance",
            lod.level_for(0.0).triangles > lod.level_for(20.0).triangles,
        );
        c.ok(
            "the last level is cheapest",
            lod.level_for(20.0).triangles > lod.level_for(1000.0).triangles,
        );

        // Hysteresis: bobbing across a boundary does not thrash.
        lod.reset();
        c.eq_str("inside the first level", &lod.select(9.0, 0.1).mesh, "knight-high");
        c.eq_str(
            "a small overshoot keeps the current level",
            &lod.select(10.2, 0.1).mesh,
            "knight-high",
        );
        c.ok("no switch inside the margin", lod.stats().switches == 0);
        c.eq_str("a clear overshoot switches", &lod.select(12.0, 0.1).mesh, "knight-mid");
        c.ok("one switch so far", lod.stats().switches == 1);
        c.eq_str(
            "a small undershoot keeps the coarse level",
            &lod.select(10.5, 0.1).mesh,
            "knight-mid",
        );
        c.eq_str("a clear undershoot switches back", &lod.select(8.0, 0.1).mesh, "knight-high");
        c.ok("switching back is counted", lod.stats().switches == 2);

        // Screen-space error shrinks with distance and grows with resolution.
        let fov = 60.0 * std::f64::consts::PI / 180.0;
        let near_error = LodGroup::screen_error(1.8, 5.0, fov, 1080.0);
        let far_error = LodGroup::screen_error(1.8, 10.0, fov, 1080.0);
        c.close("doubling distance halves the pixel error", near_error / far_error, 2.0, 1e-9);
        c.ok(
            "more pixels means more error",
            LodGroup::screen_error(1.8, 5.0, fov, 2160.0) > near_error,
        );

        // A close object keeps full detail; a distant one drops levels.
        c.eq_str(
            "a close object is full detail",
            &lod.select_by_screen_error(2.0, 0.5, 1.0, 1080.0, 4.0).mesh,
            "knight-high",
        );
        c.ok(
            "a distant object is simplified",
            lod.select_by_screen_error(2.0, 5000.0, 1.0, 1080.0, 4.0).triangles < 12000,
        );

        lod.force(2).unwrap();
        c.eq_usize("force sets the level directly", lod.current_index(), 2);

        c.ok(
            "unordered levels are rejected",
            LodGroup::new(vec![
                LodLevel { mesh: "a".to_string(), distance: 10.0, triangles: 1 },
                LodLevel { mesh: "b".to_string(), distance: 5.0, triangles: 1 },
            ])
            .is_err(),
        );
        c.ok("empty LOD groups are rejected", LodGroup::new(Vec::new()).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::Lod3dFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
