//! profiler — frame timing capture, percentile analysis and a GPU/CPU split.
//!
//! A profiler that reports averages hides the stutter that players notice. This
//! keeps every frame, reports the 95th and 99th percentiles, and splits time into
//! named scopes so a long frame names the pass that caused it. The stat overlay
//! formats the same numbers the JSON export writes, so a screenshot and a bug
//! report cannot disagree.
//!
//! Simplified: capture is in-memory and bounded; there is no GPU timer query
//! (that needs a driver), so a GPU scope is recorded with a wall-clock estimate
//! from the caller. Percentiles use nearest-rank on a sorted copy, which is the
//! definition a performance budget should use.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub name: String,
    pub millis: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub scopes: Vec<Scope>,
}

impl Frame {
    pub fn new() -> Frame {
        Frame { scopes: Vec::new() }
    }

    pub fn with(mut self, name: &str, millis: f64) -> Frame {
        self.scopes.push(Scope { name: name.to_string(), millis });
        self
    }

    pub fn total(&self) -> f64 {
        self.scopes.iter().map(|s| s.millis).sum()
    }

    pub fn get(&self, name: &str) -> Option<f64> {
        self.scopes.iter().find(|s| s.name == name).map(|s| s.millis)
    }
}

/// Nearest-rank percentile: the smallest value at or above `p` of the samples.
pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil().max(1.0) as usize;
    sorted[rank.min(sorted.len()) - 1]
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Capture {
    pub frames: Vec<Frame>,
    pub capacity: usize,
}

impl Capture {
    pub fn new(capacity: usize) -> Capture {
        Capture { frames: Vec::new(), capacity: capacity.max(1) }
    }

    pub fn record(&mut self, frame: Frame) {
        self.frames.push(frame);
        while self.frames.len() > self.capacity {
            self.frames.remove(0);
        }
    }

    pub fn totals(&self) -> Vec<f64> {
        self.frames.iter().map(Frame::total).collect()
    }

    pub fn sorted_totals(&self) -> Vec<f64> {
        let mut out = self.totals();
        out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        out
    }

    pub fn mean(&self) -> f64 {
        let totals = self.totals();
        if totals.is_empty() {
            return 0.0;
        }
        totals.iter().sum::<f64>() / totals.len() as f64
    }

    pub fn percentile(&self, p: f64) -> f64 {
        percentile(&self.sorted_totals(), p)
    }

    /// Frame rate implied by the mean frame time.
    pub fn fps(&self) -> f64 {
        let mean = self.mean();
        if mean <= 0.0 {
            0.0
        } else {
            1000.0 / mean
        }
    }

    /// Frames that missed a budget, as `(count, fraction)`.
    pub fn misses(&self, budget_ms: f64) -> (usize, f64) {
        let totals = self.totals();
        if totals.is_empty() {
            return (0, 0.0);
        }
        let count = totals.iter().filter(|t| **t > budget_ms).count();
        (count, count as f64 / totals.len() as f64)
    }

    /// Per-scope mean, sorted by name for a stable overlay.
    pub fn scope_means(&self) -> BTreeMap<String, f64> {
        let mut sums: BTreeMap<String, (f64, usize)> = BTreeMap::new();
        for frame in &self.frames {
            for scope in &frame.scopes {
                let slot = sums.entry(scope.name.clone()).or_insert((0.0, 0));
                slot.0 += scope.millis;
                slot.1 += 1;
            }
        }
        sums.into_iter().map(|(k, (sum, n))| (k, sum / n as f64)).collect()
    }

    /// The heaviest scope on the worst frame, which is the first thing to look
    /// at when the 99th percentile is bad.
    pub fn worst_scope(&self) -> Option<(&str, f64)> {
        let worst = self
            .frames
            .iter()
            .max_by(|a, b| a.total().partial_cmp(&b.total()).unwrap_or(std::cmp::Ordering::Equal))?;
        worst
            .scopes
            .iter()
            .max_by(|a, b| a.millis.partial_cmp(&b.millis).unwrap_or(std::cmp::Ordering::Equal))
            .map(|s| (s.name.as_str(), s.millis))
    }

    /// The stat overlay line: fps, mean, p95, p99.
    pub fn overlay(&self) -> String {
        format!(
            "{:.0} fps  mean {:.2} ms  p95 {:.2}  p99 {:.2}",
            self.fps(),
            self.mean(),
            self.percentile(95.0),
            self.percentile(99.0)
        )
    }

    /// JSON for a bug report. Flat and stable-keyed.
    pub fn to_json(&self) -> String {
        let (misses, fraction) = self.misses(16.67);
        let mut scopes = String::new();
        for (i, (name, mean)) in self.scope_means().into_iter().enumerate() {
            if i > 0 {
                scopes.push(',');
            }
            scopes.push_str(&format!("\"{name}\":{mean:.3}"));
        }
        format!(
            "{{\"frames\":{},\"fps\":{:.2},\"mean_ms\":{:.3},\"p95_ms\":{:.3},\"p99_ms\":{:.3},\"misses_16ms\":{},\"miss_rate\":{:.4},\"scopes\":{{{scopes}}}}}",
            self.frames.len(),
            self.fps(),
            self.mean(),
            self.percentile(95.0),
            self.percentile(99.0),
            misses,
            fraction
        )
    }
}

/// A cheap GPU/CPU split: sum the scopes marked `gpu:` separately.
pub fn split_gpu_cpu(frame: &Frame) -> (f64, f64) {
    let mut gpu = 0.0;
    let mut cpu = 0.0;
    for scope in &frame.scopes {
        if scope.name.starts_with("gpu:") {
            gpu += scope.millis;
        } else {
            cpu += scope.millis;
        }
    }
    (gpu, cpu)
}

pub struct ProfilerFeature;

impl Feature for ProfilerFeature {
    fn key(&self) -> &'static str {
        "studio.p4.profiler"
    }
    fn name(&self) -> &'static str {
        "Profiler"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Capture::record", "Capture::percentile", "Capture::misses", "split_gpu_cpu"]
    }
    fn run(&self, c: &mut Checks) {
        // Target budget: 16.67 ms at 60 fps.
        let budget = 1000.0 / 60.0;
        let mut capture = Capture::new(64);
        // Nine cheap frames and one stutter, so the mean hides the spike and
        // the 99th percentile does not.
        for _ in 0..9 {
            capture.record(
                Frame::new()
                    .with("gpu:opaque", 4.0)
                    .with("gpu:shadow", 2.0)
                    .with("cpu:update", 3.0),
            );
        }
        capture.record(
            Frame::new()
                .with("gpu:opaque", 22.0)
                .with("cpu:update", 3.0),
        );
        c.eq_usize("ten frames", capture.frames.len(), 10);
        c.close("quiet frame is 9 ms", capture.frames[0].total(), 9.0, 1e-9);
        c.ok("mean hides the spike", capture.mean() < 12.0);
        c.ok("p99 is above budget", capture.percentile(99.0) > budget);
        c.close("p50 is the quiet frame", capture.percentile(50.0), 9.0, 1e-9);
        let (misses, fraction) = capture.misses(budget);
        c.eq_usize("one frame missed", misses, 1);
        c.close("miss fraction", fraction, 0.1, 1e-9);
        c.ok("overlay reports p99", capture.overlay().contains("p99"));

        // Percentile edge cases.
        c.close("empty percentile", percentile(&[], 95.0), 0.0, 1e-9);
        c.close("single sample", percentile(&[7.0], 95.0), 7.0, 1e-9);
        c.close("median of three", percentile(&[1.0, 2.0, 3.0], 50.0), 2.0, 1e-9);
        c.close("max percentile", percentile(&[1.0, 2.0, 3.0], 100.0), 3.0, 1e-9);

        // GPU/CPU split.
        let (gpu, cpu) = split_gpu_cpu(&capture.frames[0]);
        c.close("gpu time", gpu, 6.0, 1e-9);
        c.close("cpu time", cpu, 3.0, 1e-9);

        // The worst frame names its heaviest scope.
        let (worst, millis) = capture.worst_scope().expect("has frames");
        c.eq_str("worst scope", worst, "gpu:opaque");
        c.close("worst millis", millis, 22.0, 1e-9);

        // Scope means are averages over frames that contain the scope.
        let means = capture.scope_means();
        c.close("opaque mean", *means.get("gpu:opaque").unwrap(), (9.0 * 4.0 + 22.0) / 10.0, 1e-6);
        c.close("shadow mean only over frames present", *means.get("gpu:shadow").unwrap(), 2.0, 1e-6);

        // JSON is parseable in shape: balanced braces, quoted keys.
        let json = capture.to_json();
        c.ok("json starts and ends", json.starts_with('{') && json.ends_with('}'));
        c.ok("json has fps", json.contains("\"fps\":"));
        c.ok("json has misses", json.contains("\"misses_16ms\":1"));

        // Capacity is honoured.
        let mut bounded = Capture::new(2);
        for _ in 0..5 {
            bounded.record(Frame::new().with("x", 1.0));
        }
        c.eq_usize("capture bounded", bounded.frames.len(), 2);
        c.close("fps from mean", bounded.fps(), 1000.0, 1e-6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        ProfilerFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn percentile_uses_nearest_rank() {
        let samples = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        assert_eq!(percentile(&samples, 90.0), 9.0);
        assert_eq!(percentile(&samples, 10.0), 1.0);
        assert_eq!(percentile(&samples, 100.0), 10.0);
    }

    #[test]
    fn fps_matches_frame_time() {
        let mut capture = Capture::new(4);
        for _ in 0..4 {
            capture.record(Frame::new().with("f", 20.0));
        }
        assert!((capture.fps() - 50.0).abs() < 1e-6);
    }

    #[test]
    fn misses_counts_strictly_over_budget() {
        let mut capture = Capture::new(4);
        capture.record(Frame::new().with("f", 16.67));
        capture.record(Frame::new().with("f", 16.68));
        let (count, _) = capture.misses(16.67);
        assert_eq!(count, 1);
    }
}
