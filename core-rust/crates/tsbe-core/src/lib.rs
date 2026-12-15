//! TSBE core — the deterministic half of the engine.
//!
//! Four subsystems live here: physics, navigation, 3D scene building and AI.
//! They hold the rules and the maths, produce plain data, and are compiled both
//! to a native library (for the Tauri desktop shell) and to wasm (for the web and
//! Android builds through Capacitor).
//!
//! Rendering itself is the host's job: `render::build_frame` returns a
//! view-projection matrix and an ordered draw list that a wgpu or WebGPU renderer
//! consumes. That boundary is deliberate — GPU calls cannot be unit-tested, the
//! scene graph that feeds them can.

pub mod ai;
pub mod feature;
pub mod math;
pub mod render;
pub mod ui;

pub use feature::{Checks, Feature, FeatureReport, run_feature};
pub use math::{Mat4, Vec3, clamp, clamp01, lerp, smoothstep};

/// Version of the core, surfaced to the bridge so a stale wasm file is obvious.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Number of subsystems the runner expects. A missing module fails the gate.
pub const FEATURE_COUNT: usize = 2;

fn features() -> Vec<Box<dyn Feature>> {
    vec![Box::new(render::RenderFeature), Box::new(ai::AiFeature)]
}

/// Runs every subsystem's self-checks.
pub fn run_all() -> Vec<FeatureReport> {
    features().iter().map(|feature| run_feature(feature.as_ref())).collect()
}

/// Stable keys in run order, for a parity assertion against the TS registry.
pub fn feature_keys() -> Vec<&'static str> {
    features().iter().map(|feature| feature.key()).collect()
}

/// Total assertions across all features.
pub fn total_checks() -> usize {
    run_all().iter().map(|report| report.checks).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_feature_is_present_and_passes() {
        let reports = run_all();
        assert_eq!(reports.len(), FEATURE_COUNT);
        for report in &reports {
            assert!(report.ok(), "{} failed: {:?}", report.key, report.failures);
            assert!(report.checks >= 8, "{} has too few checks", report.key);
        }
    }

    #[test]
    fn keys_are_unique_and_stable() {
        let keys = feature_keys();
        assert_eq!(keys, vec!["render", "ai"]);
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len());
    }

    #[test]
    fn the_core_reports_enough_assertions() {
        assert!(total_checks() >= 20, "the core should prove itself in depth");
    }
}
