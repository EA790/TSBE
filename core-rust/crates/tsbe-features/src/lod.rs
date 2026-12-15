//! Level of detail, ported from `games/core/lod.ts`.
//!
//! Distance thresholds pick a detail tier. Hysteresis (a wider band on the way
//! back) stops an object flickering when it sits on a boundary. A frame-time
//! bias lets the host drop a tier under load without changing the thresholds.

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct LodLevel {
    /// Distance at or beyond which this level applies.
    pub near: f64,
    /// Detail name, e.g. `high`, `mid`, `billboard`.
    pub label: String,
}

impl LodLevel {
    pub fn new(near: f64, label: &str) -> Self {
        LodLevel {
            near,
            label: label.to_string(),
        }
    }
}

pub fn select_lod(levels: &[LodLevel], distance: f64, hysteresis: f64) -> usize {
    let mut tier = 0;
    for i in 1..levels.len() {
        let threshold = levels[i].near + if tier == i - 1 { 0.0 } else { hysteresis };
        if distance >= threshold {
            tier = i;
        }
    }
    tier
}

pub struct LodGroup {
    tier: usize,
    levels: Vec<LodLevel>,
    hysteresis: f64,
    bias: f64,
}

impl LodGroup {
    pub fn new(levels: Vec<LodLevel>, hysteresis: f64, load_bias: f64) -> Result<Self, String> {
        if levels.is_empty() {
            return Err("LOD needs at least one level".into());
        }
        for i in 1..levels.len() {
            if levels[i].near <= levels[i - 1].near {
                return Err("LOD thresholds must increase".into());
            }
        }
        Ok(LodGroup {
            tier: 0,
            levels,
            hysteresis,
            bias: clamp01(load_bias),
        })
    }

    /// Updates the tier from a camera distance; returns the tier index.
    pub fn update(&mut self, distance: f64) -> usize {
        let effective = distance * (1.0 + self.bias * 0.5);
        let mut next = 0;
        for i in 1..self.levels.len() {
            let threshold = if i > self.tier {
                self.levels[i].near
            } else {
                self.levels[i].near - self.hysteresis
            };
            if effective >= threshold.max(0.0) {
                next = i;
            }
        }
        self.tier = next;
        next
    }

    pub fn index(&self) -> usize {
        self.tier
    }

    pub fn label(&self) -> &str {
        &self.levels[self.tier].label
    }

    pub fn set_load(&mut self, load: f64) {
        self.bias = clamp01(load);
    }
}

/// Fraction of the authored detail budget at a distance, for blend weights.
pub fn lod_blend(levels: &[LodLevel], distance: f64) -> f64 {
    if distance <= levels[0].near {
        return 0.0;
    }
    ((distance - levels[0].near) / 600.0).clamp(0.0, 1.0)
}

pub struct LodFeature;

impl Feature for LodFeature {
    fn key(&self) -> &'static str {
        "lod"
    }

    fn name(&self) -> &'static str {
        "LOD (level of detail)"
    }

    fn id(&self) -> u32 {
        5
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &["LodGroup.update", "selectLod", "lodBlend"]
    }

    fn run(&self, c: &mut Checks) {
        let levels = vec![
            LodLevel::new(0.0, "high"),
            LodLevel::new(100.0, "mid"),
            LodLevel::new(250.0, "low"),
            LodLevel::new(500.0, "billboard"),
        ];
        c.eq_usize("near object is high detail", select_lod(&levels, 50.0, 0.0), 0);
        c.eq_usize("mid distance steps down", select_lod(&levels, 150.0, 0.0), 1);
        c.eq_usize("far object is a billboard", select_lod(&levels, 800.0, 0.0), 3);

        let mut group = LodGroup::new(levels.clone(), 20.0, 0.0).unwrap();
        c.eq_usize("enters low tier past 250", group.update(260.0), 2);
        c.eq_usize("hysteresis keeps the low tier at 235", group.update(235.0), 2);
        c.eq_usize("falls back to high detail below the band", group.update(70.0), 0);
        c.eq_str("label follows tier", group.label(), "high");

        let mut loaded = LodGroup::new(levels.clone(), 10.0, 0.0).unwrap();
        c.eq_usize("mid at 110", loaded.update(110.0), 1);
        loaded.set_load(1.0);
        c.ok("load bias does not improve detail", loaded.update(110.0) >= 1);

        c.close("blend starts at zero", lod_blend(&levels, 0.0), 0.0, 1e-12);
        c.ok("blend clamps", lod_blend(&levels, 1200.0) <= 1.0);

        c.ok(
            "unsorted thresholds are rejected",
            LodGroup::new(
                vec![LodLevel::new(100.0, "a"), LodLevel::new(50.0, "b")],
                12.0,
                0.0,
            )
            .is_err(),
        );
    }
}
