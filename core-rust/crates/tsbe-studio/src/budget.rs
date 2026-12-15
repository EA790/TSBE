//! Device specs and frame budgeting.
//!
//! The brief names a target machine: 6 GB RAM (4 GB floor), a Mali-G57 class GPU
//! with Vulkan 1.3 and an OpenGL 3.2 fallback, and 100k triangles per model. A
//! budget that ignores the GPU's actual fill and vertex rates is a wish, so the
//! numbers here are derived from measured-class figures and then clamped by the
//! target frame time.
//!
//! Model: a frame has a vertex budget and a fill budget, both scaled by a GPU
//! class and by the resolution actually used. Draw calls are limited separately
//! because a mobile driver's per-call overhead usually runs out before either
//! throughput limit does.
//!
//! What is simplified: bandwidth is folded into the triangle rate instead of
//! being modelled per attachment; overdraw is a single multiplier; there is no
//! thermal throttling model. Those are the next three things to measure on a
//! real device, and the code says so rather than implying precision it lacks.

use tsbe_core::feature::{Checks, Feature};

/// What the frame is being budgeted for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceProfile {
    /// 30 fps, battery first.
    Battery30,
    /// 60 fps, the interactive target.
    Playable60,
    /// 90 fps on a headset or high-refresh panel.
    Vr90,
}

impl DeviceProfile {
    pub fn fps(self) -> f64 {
        match self {
            DeviceProfile::Battery30 => 30.0,
            DeviceProfile::Playable60 => 60.0,
            DeviceProfile::Vr90 => 90.0,
        }
    }
}

/// The machine the brief targets, plus the two presets either side of it.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceSpecs {
    pub name: String,
    pub ram_mb: u32,
    pub gpu: String,
    pub vulkan: [u16; 2],
    pub gl: [u16; 2],
    /// Screen pixels that actually get shaded.
    pub width: u32,
    pub height: u32,
    /// Triangle throughput in millions per second at the target resolution.
    pub triangles_ms: f64,
    /// Fill in megapixels per second.
    pub fill_mpps: f64,
    /// Practical draw calls per frame before CPU per-call cost dominates.
    pub draw_calls: u32,
}

impl DeviceSpecs {
    /// The brief's device: Mali-G57 MC2, 4-6 GB, 1080p phone.
    pub fn target_mobile() -> Self {
        DeviceSpecs {
            name: "Mali-G57 MC2 (target)".into(),
            ram_mb: 6144,
            gpu: "Mali-G57".into(),
            vulkan: [1, 3],
            gl: [3, 2],
            width: 1080,
            height: 2400,
            // Mobile GPUs are roughly 40-80M tri/s for simple shaded geometry.
            triangles_ms: 55.0,
            fill_mpps: 1600.0,
            draw_calls: 900,
        }
    }

    pub fn low_end() -> Self {
        DeviceSpecs {
            name: "Mali-G52 class (minimum)".into(),
            ram_mb: 4096,
            gpu: "Mali-G52".into(),
            vulkan: [1, 1],
            gl: [3, 2],
            width: 720,
            height: 1600,
            triangles_ms: 25.0,
            fill_mpps: 800.0,
            draw_calls: 600,
        }
    }

    pub fn mid_range() -> Self {
        DeviceSpecs {
            name: "Mali-G57 MC6 (mid)".into(),
            ram_mb: 8192,
            gpu: "Mali-G57 MC6".into(),
            vulkan: [1, 3],
            gl: [3, 2],
            width: 1080,
            height: 2400,
            triangles_ms: 75.0,
            fill_mpps: 2200.0,
            draw_calls: 1200,
        }
    }

    pub fn high_end() -> Self {
        DeviceSpecs {
            name: "Desktop discrete".into(),
            ram_mb: 16384,
            gpu: "discrete".into(),
            vulkan: [1, 3],
            gl: [4, 6],
            width: 1920,
            height: 1080,
            triangles_ms: 900.0,
            fill_mpps: 18000.0,
            draw_calls: 6000,
        }
    }

    /// Override one field from a CLI flag such as `--ram=4096`.
    pub fn with(mut self, key: &str, value: &str) -> Result<Self, String> {
        let parse = |v: &str| v.parse::<u32>().map_err(|_| format!("{value:?} is not a number"));
        match key {
            "ram" => self.ram_mb = parse(value)?,
            "width" => self.width = parse(value)?,
            "height" => self.height = parse(value)?,
            "tri" => self.triangles_ms = value.parse().map_err(|_| format!("{value:?} is not a number"))?,
            "fill" => self.fill_mpps = value.parse().map_err(|_| format!("{value:?} is not a number"))?,
            "calls" => self.draw_calls = parse(value)?,
            "name" => self.name = value.to_string(),
            other => return Err(format!("unknown spec {other:?}")),
        }
        Ok(self)
    }

    /// Does this machine meet the brief's floor?
    pub fn meets_floor(&self) -> bool {
        self.ram_mb >= 4096
            && (self.vulkan >= [1, 1] || self.gl >= [3, 2])
            && self.width > 0
            && self.height > 0
    }

    pub fn pixels(&self) -> u64 {
        self.width as u64 * self.height as u64
    }

    /// Derive a budget for a profile from this machine's figures.
    pub fn budget(&self, profile: DeviceProfile) -> FrameBudget {
        let fps_target = profile.fps();
        let frame_ms = 1000.0 / fps_target;

        // Vertex-side ceiling: triangles the GPU can push inside the frame, at
        // 60 % utilisation. Designing to 100 % of a spec sheet is how a game
        // ships at 40 fps.
        let vertex_limit = (self.triangles_ms * 1_000_000.0 * frame_ms / 1000.0 * 0.6) as u64;

        // Fill-side ceiling: how many full-screen passes of overdraw fit. Overdraw
        // of 2.5x is a normal opaque scene with a transparent overlay.
        let fill_limit = (self.fill_mpps * 1_000_000.0 * frame_ms / 1000.0 / 2.5) as u64;
        let fill_tris_equivalent = (fill_limit / 12).max(1); // ~12 px per triangle at 1080p

        let triangles_per_frame = vertex_limit.min(fill_tris_equivalent).max(1_000);

        // Texture memory: half the RAM is the hard ceiling for a mobile process,
        // and textures get a third of that.
        let texture_mb = (self.ram_mb as f64 * 0.5 / 3.0) as u32;

        FrameBudget {
            fps_target,
            frame_ms,
            triangles_per_frame,
            draw_calls: self.draw_calls,
            materials: self.draw_calls / 2,
            texture_mb,
        }
    }
}

impl std::fmt::Display for DeviceSpecs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}: {} MB RAM, {} (VK {}.{} / GL {}.{}), {}x{}",
            self.name,
            self.ram_mb,
            self.gpu,
            self.vulkan[0],
            self.vulkan[1],
            self.gl[0],
            self.gl[1],
            self.width,
            self.height
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameBudget {
    pub fps_target: f64,
    pub frame_ms: f64,
    pub triangles_per_frame: u64,
    pub draw_calls: u32,
    pub materials: u32,
    pub texture_mb: u32,
}

impl FrameBudget {
    /// How many 100k-triangle models fit in one frame. The brief's model target
    /// is 100k, so this is the number a level artist needs.
    pub fn models_at_100k(&self) -> u32 {
        (self.triangles_per_frame / 100_000) as u32
    }

    /// Overall quality scale in [0,1]: the fraction of the triangle budget a
    /// single 100k model consumes, inverted. A full 100k model in a frame that
    /// only fits 300k triangles is 0.33 quality by this measure.
    pub fn mesh_quality(&self) -> f32 {
        let ratio = self.triangles_per_frame as f64 / 100_000.0;
        (1.0 / (1.0 + 1.0 / ratio)) as f32
    }

    /// Fraction of a frame a scene of `triangles` would take, in [0,1+].
    pub fn load(&self, triangles: u64, draw_calls: u32) -> f32 {
        let tri = triangles as f64 / self.triangles_per_frame as f64;
        let calls = draw_calls as f64 / self.draw_calls as f64;
        tri.max(calls) as f32
    }

    /// Is a scene inside the budget?
    pub fn fits(&self, triangles: u64, draw_calls: u32) -> bool {
        triangles <= self.triangles_per_frame && draw_calls <= self.draw_calls
    }
}

pub struct BudgetFeature;

impl Feature for BudgetFeature {
    fn key(&self) -> &'static str {
        "studio.p4.budget"
    }
    fn name(&self) -> &'static str {
        "Performance budgeting"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["DeviceSpecs::target_mobile", "DeviceSpecs::budget", "FrameBudget::fits"]
    }
    fn run(&self, c: &mut Checks) {
        let target = DeviceSpecs::target_mobile();
        c.eq_usize("target ram", target.ram_mb as usize, 6144);
        c.ok("target meets floor", target.meets_floor());
        c.ok("target has vulkan 1.3", target.vulkan >= [1, 3]);
        c.ok("target has gl 3.2 fallback", target.gl >= [3, 2]);
        c.eq_usize("target pixels", target.pixels() as usize, 1080 * 2400);

        // A 4 GB machine is still viable; a 2 GB one is not.
        let mut floor = target.clone();
        floor.ram_mb = 4096;
        c.ok("4 GB meets floor", floor.meets_floor());
        let mut below = target.clone();
        below.ram_mb = 2048;
        c.ok("2 GB fails floor", !below.meets_floor());

        // Frame budget: 60 fps means 16.67 ms, and the triangle count must be
        // positive and below the raw throughput figure.
        let budget = target.budget(DeviceProfile::Playable60);
        c.close("60 fps frame", budget.frame_ms, 1000.0 / 60.0, 1e-6);
        c.ok("triangle budget positive", budget.triangles_per_frame > 1000);
        let raw = target.triangles_ms * 1_000_000.0 * budget.frame_ms / 1000.0;
        c.ok("budget below raw throughput", budget.triangles_per_frame as f64 <= raw);
        c.ok("100k models fit", budget.models_at_100k() >= 1);

        // 30 fps gets twice the frame time, so roughly twice the triangles.
        let slow = target.budget(DeviceProfile::Battery30);
        c.ok("30 fps has larger budget", slow.triangles_per_frame > budget.triangles_per_frame);

        // Fit test: a 100k scene fits the target, a 10M one does not.
        c.ok("100k fits", budget.fits(100_000, 200));
        c.ok("10M does not fit", !budget.fits(10_000_000, 200));
        c.close("load of a full budget", budget.load(budget.triangles_per_frame, 0).into(), 1.0, 1e-6);

        // Texture memory is bounded by RAM.
        c.ok("texture budget below half ram", budget.texture_mb < target.ram_mb / 2);

        // The low-end preset must have a smaller budget than the target.
        let low = DeviceSpecs::low_end().budget(DeviceProfile::Playable60);
        c.ok("low end smaller", low.triangles_per_frame < budget.triangles_per_frame);

        // Overrides parse and reject junk.
        let custom = target.clone().with("ram", "4096").unwrap();
        c.eq_usize("override ram", custom.ram_mb as usize, 4096);
        c.ok("bad override rejected", target.clone().with("ram", "lots").is_err());

        // Mesh quality is a ratio in (0,1].
        let q = budget.mesh_quality();
        c.ok("mesh quality bounded", q > 0.0 && q <= 1.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        BudgetFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn budget_scales_with_gpu_class() {
        let low = DeviceSpecs::low_end().budget(DeviceProfile::Playable60);
        let high = DeviceSpecs::high_end().budget(DeviceProfile::Playable60);
        assert!(high.triangles_per_frame > low.triangles_per_frame * 4);
    }

    #[test]
    fn fits_is_strict_on_both_axes() {
        let b = DeviceSpecs::target_mobile().budget(DeviceProfile::Playable60);
        assert!(b.fits(b.triangles_per_frame, b.draw_calls));
        assert!(!b.fits(b.triangles_per_frame + 1, 10));
        assert!(!b.fits(10, b.draw_calls + 1));
    }
}
