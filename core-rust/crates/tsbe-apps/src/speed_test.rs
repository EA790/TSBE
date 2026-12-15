//! Ported from `apps/net/speedTest.ts`.
//!
//! Throughput arithmetic, percentile and jitter statistics, grading, progress
//! projection and an adaptive chunk size for a running test.

use tsbe_core::feature::Checks;

/// Bits per second from a byte count and a duration.
pub fn throughput_bps(bytes: u64, elapsed_ms: u64) -> f64 {
    if elapsed_ms == 0 {
        return 0.0;
    }
    bytes as f64 * 8.0 * 1000.0 / elapsed_ms as f64
}

pub fn to_mbps(bits_per_second: f64) -> f64 {
    bits_per_second / 1_000_000.0
}

/// The nearest-rank percentile of a sample set, 0..100.
pub fn percentile(samples: &[f64], percent: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut sorted = samples.to_vec();
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let clamped = percent.clamp(0.0, 100.0);
    let index = ((sorted.len() - 1) as f64 * clamped / 100.0).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

/// Mean absolute difference between consecutive samples.
pub fn jitter_ms(samples: &[f64]) -> f64 {
    if samples.len() < 2 {
        return 0.0;
    }
    let total: f64 = samples.windows(2).map(|pair| (pair[1] - pair[0]).abs()).sum();
    total / (samples.len() - 1) as f64
}

pub fn grade(mbps: f64) -> &'static str {
    if mbps >= 100.0 {
        "A"
    } else if mbps >= 50.0 {
        "B"
    } else if mbps >= 20.0 {
        "C"
    } else if mbps >= 5.0 {
        "D"
    } else {
        "E"
    }
}

/// Progress of a test, clamped to 0..1; an unknown total reads as complete.
pub fn project_progress(elapsed_ms: i64, total_ms: i64) -> f64 {
    if total_ms <= 0 {
        return 1.0;
    }
    (elapsed_ms as f64 / total_ms as f64).clamp(0.0, 1.0)
}

/// Doubles the chunk size until it reaches the cap.
pub fn next_chunk_size(current: usize, max: usize) -> usize {
    (current.max(1) * 2).min(max.max(1))
}

#[derive(Clone, Debug, Default)]
pub struct SpeedTest {
    pub bytes: u64,
    pub elapsed_ms: u64,
    pub samples: Vec<f64>,
}

impl SpeedTest {
    pub fn update(&mut self, bytes: u64, elapsed_ms: u64) {
        self.bytes += bytes;
        self.elapsed_ms += elapsed_ms;
        self.samples.push(throughput_bps(bytes, elapsed_ms));
    }

    pub fn mbps(&self) -> f64 {
        to_mbps(throughput_bps(self.bytes, self.elapsed_ms))
    }

    pub fn average_sample(&self) -> f64 {
        if self.samples.is_empty() {
            0.0
        } else {
            self.samples.iter().sum::<f64>() / self.samples.len() as f64
        }
    }
}

pub struct SpeedTestApp;

impl crate::AppFeature for SpeedTestApp {
    fn id(&self) -> u32 {
        45
    }
    fn key(&self) -> &'static str {
        "speed-test"
    }
    fn name(&self) -> &'static str {
        "Speed Test"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["throughputBps", "toMbps", "percentile", "jitterMs", "grade", "projectProgress", "nextChunkSize", "SpeedTest"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "The statistics are real; the host moves the bytes."
    }
    fn run(&self, c: &mut Checks) {
        c.close("one megabyte in a second is eight megabits", throughput_bps(1_000_000, 1000), 8_000_000.0, 1e-6);
        c.close("megabits per second convert directly", to_mbps(8_000_000.0), 8.0, 1e-9);
        c.close("zero time is zero throughput", throughput_bps(1000, 0), 0.0, 1e-9);

        let samples = [10.0, 20.0, 30.0, 40.0];
        c.close("the median is the middle pair averaged", percentile(&samples, 50.0), 30.0, 1e-9);
        c.close("the maximum percentile is the largest", percentile(&samples, 100.0), 40.0, 1e-9);
        c.close("an empty set has no percentile", percentile(&[], 50.0), 0.0, 1e-9);
        c.close("jitter is the mean absolute step", jitter_ms(&[10.0, 20.0, 15.0]), 7.5, 1e-9);
        c.close("a single sample has no jitter", jitter_ms(&[10.0]), 0.0, 1e-9);

        c.eq_str("100 Mbps is an A", grade(120.0), "A");
        c.eq_str("60 Mbps is a B", grade(60.0), "B");
        c.eq_str("25 Mbps is a C", grade(25.0), "C");
        c.eq_str("2 Mbps is an E", grade(2.0), "E");

        c.close("progress is the elapsed fraction", project_progress(250, 1000), 0.25, 1e-9);
        c.close("progress clamps at one", project_progress(2000, 1000), 1.0, 1e-9);
        c.close("an unknown total reads complete", project_progress(0, 0), 1.0, 1e-9);

        c.eq_usize("the chunk size doubles", next_chunk_size(1024, 65536), 2048);
        c.eq_usize("and is capped", next_chunk_size(40000, 65536), 65536);

        let mut test = SpeedTest::default();
        test.update(500_000, 1000);
        test.update(500_000, 1000);
        c.close("the running test averages its bytes", test.mbps(), 4.0, 1e-9);
        c.eq_usize("and counts its samples", test.samples.len(), 2);
        c.close("the mean sample is tracked", test.average_sample(), 4_000_000.0, 1e-6);
        c.eq_str("a fresh test reports zero", &format!("{:.1}", SpeedTest::default().mbps()), "0.0");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::SpeedTestApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
