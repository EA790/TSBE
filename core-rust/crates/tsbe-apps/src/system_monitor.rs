//! Ported from `apps/system/systemMonitor.ts`.
//!
//! Turns cumulative counters into the numbers a status screen shows: CPU load
//! from tick deltas, memory pressure from the used ratio, thermal state from the
//! sensor, and a battery-drain estimate from a least-squares fit.
//!
//! Counters are cumulative on purpose — a monitor that averages instantaneous
//! readings reports noise.

use tsbe_core::feature::Checks;
use tsbe_core::math::clamp;

#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub at: i64,
    /// Cumulative jiffies; `total - idle` is what the kernel calls busy.
    pub idle_ticks: i64,
    pub total_ticks: i64,
    pub used_bytes: f64,
    pub total_bytes: f64,
    pub temp_c: f64,
    pub battery_percent: f64,
    pub charging: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressure {
    Normal,
    Moderate,
    Critical,
}

impl Pressure {
    fn as_str(self) -> &'static str {
        match self {
            Pressure::Normal => "normal",
            Pressure::Moderate => "moderate",
            Pressure::Critical => "critical",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thermal {
    Nominal,
    Warm,
    Hot,
    Throttling,
}

impl Thermal {
    fn as_str(self) -> &'static str {
        match self {
            Thermal::Nominal => "nominal",
            Thermal::Warm => "warm",
            Thermal::Hot => "hot",
            Thermal::Throttling => "throttling",
        }
    }
}

pub struct Monitor {
    samples: Vec<Sample>,
    capacity: usize,
}

impl Monitor {
    pub fn new(capacity: usize) -> Result<Monitor, String> {
        if capacity < 2 {
            return Err("a monitor needs at least two samples".to_string());
        }
        Ok(Monitor {
            samples: Vec::new(),
            capacity,
        })
    }

    pub fn size(&self) -> usize {
        self.samples.len()
    }

    pub fn push(&mut self, sample: Sample) -> Result<(), String> {
        if sample.total_ticks < 0 || sample.idle_ticks < 0 {
            return Err("tick counters cannot be negative".to_string());
        }
        if sample.idle_ticks > sample.total_ticks {
            return Err("idle ticks cannot exceed total ticks".to_string());
        }
        if sample.total_bytes <= 0.0 {
            return Err("total memory must be positive".to_string());
        }
        if let Some(last) = self.samples.last() {
            if sample.at <= last.at {
                return Err("samples must arrive in increasing time order".to_string());
            }
        }
        self.samples.push(sample);
        if self.samples.len() > self.capacity {
            self.samples.remove(0);
        }
        Ok(())
    }

    pub fn latest(&self) -> Option<&Sample> {
        self.samples.last()
    }

    /// Busy percentage over the most recent interval, or None with one sample.
    pub fn cpu_percent(&self) -> Option<f64> {
        if self.samples.len() < 2 {
            return None;
        }
        let a = &self.samples[self.samples.len() - 2];
        let b = &self.samples[self.samples.len() - 1];
        let total = b.total_ticks - a.total_ticks;
        if total <= 0 {
            return None;
        }
        let idle = b.idle_ticks - a.idle_ticks;
        Some(clamp(
            ((total - idle) as f64 / total as f64) * 100.0,
            0.0,
            100.0,
        ))
    }

    /// Average busy percentage across the whole window.
    pub fn average_cpu_percent(&self) -> Option<f64> {
        if self.samples.len() < 2 {
            return None;
        }
        let first = &self.samples[0];
        let last = &self.samples[self.samples.len() - 1];
        let total = last.total_ticks - first.total_ticks;
        if total <= 0 {
            return None;
        }
        let idle = last.idle_ticks - first.idle_ticks;
        Some(clamp(
            ((total - idle) as f64 / total as f64) * 100.0,
            0.0,
            100.0,
        ))
    }

    pub fn memory_used_ratio(&self) -> f64 {
        match self.latest() {
            Some(latest) => clamp(latest.used_bytes / latest.total_bytes, 0.0, 1.0),
            None => 0.0,
        }
    }

    pub fn pressure(&self) -> Pressure {
        let ratio = self.memory_used_ratio();
        if ratio >= 0.9 {
            Pressure::Critical
        } else if ratio >= 0.75 {
            Pressure::Moderate
        } else {
            Pressure::Normal
        }
    }

    pub fn thermal(&self) -> Thermal {
        let temp = self.latest().map(|sample| sample.temp_c).unwrap_or(0.0);
        if temp >= 85.0 {
            Thermal::Throttling
        } else if temp >= 70.0 {
            Thermal::Hot
        } else if temp >= 50.0 {
            Thermal::Warm
        } else {
            Thermal::Nominal
        }
    }

    /// Battery percentage points lost per hour, from the charging-free samples.
    /// None when there is not enough signal to fit a line.
    pub fn drain_per_hour(&self) -> Option<f64> {
        let points: Vec<&Sample> = self.samples.iter().filter(|s| !s.charging).collect();
        if points.len() < 2 {
            return None;
        }
        let first = points[0];
        let n = points.len() as f64;
        let mut sum_x = 0.0;
        let mut sum_y = 0.0;
        let mut sum_xy = 0.0;
        let mut sum_xx = 0.0;
        for point in &points {
            let x = (point.at - first.at) as f64 / 3_600_000.0;
            let y = point.battery_percent;
            sum_x += x;
            sum_y += y;
            sum_xy += x * y;
            sum_xx += x * x;
        }
        let denominator = n * sum_xx - sum_x * sum_x;
        if denominator == 0.0 {
            return None;
        }
        let slope = (n * sum_xy - sum_x * sum_y) / denominator;
        Some(-slope)
    }

    /// Remaining hours at the current drain, or None when charging or unknowable.
    pub fn estimated_runtime_hours(&self) -> Option<f64> {
        let latest = self.latest()?;
        if latest.charging {
            return None;
        }
        let drain = self.drain_per_hour()?;
        if drain <= 0.01 {
            return None;
        }
        Some(latest.battery_percent / drain)
    }

    /// A one-line status for a widget.
    pub fn summary(&self) -> String {
        let cpu = self.cpu_percent();
        let latest = match self.latest() {
            Some(latest) => latest,
            None => return "no samples yet".to_string(),
        };
        let cpu_text = match cpu {
            Some(cpu) => format!("cpu {}%", cpu.round() as i64),
            None => "cpu --".to_string(),
        };
        format!(
            "{cpu_text} · mem {}% ({}) · {}°C ({})",
            (self.memory_used_ratio() * 100.0).round() as i64,
            self.pressure().as_str(),
            latest.temp_c,
            self.thermal().as_str()
        )
    }
}

fn sample(
    at: i64,
    idle_ticks: i64,
    total_ticks: i64,
    used_bytes: f64,
    total_bytes: f64,
    temp_c: f64,
    battery_percent: f64,
    charging: bool,
) -> Sample {
    Sample {
        at,
        idle_ticks,
        total_ticks,
        used_bytes,
        total_bytes,
        temp_c,
        battery_percent,
        charging,
    }
}

fn gib(n: f64) -> f64 {
    n * 1024.0 * 1024.0 * 1024.0
}

pub struct SystemMonitorApp;

impl crate::AppFeature for SystemMonitorApp {
    fn id(&self) -> u32 {
        9
    }
    fn key(&self) -> &'static str {
        "system-monitor"
    }
    fn name(&self) -> &'static str {
        "System Monitor"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "Monitor.push",
            "cpuPercent",
            "memoryUsedRatio",
            "pressure",
            "thermal",
            "drainPerHour",
            "summary",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Works on host-supplied counters; the host reads /proc, sysfs or the OS API."
    }
    fn run(&self, c: &mut Checks) {
        let mut monitor = Monitor::new(5).unwrap();
        c.ok("one sample is not a rate", monitor.cpu_percent().is_none());
        c.ok(
            "an empty monitor has no latest sample",
            monitor.latest().is_none(),
        );

        // 100 total ticks, 40 idle -> 60% busy over the interval.
        monitor
            .push(sample(0, 1000, 2000, gib(2.0), gib(8.0), 41.0, 90.0, false))
            .unwrap();
        monitor
            .push(sample(1000, 1040, 2100, gib(2.0), gib(8.0), 42.0, 89.5, false))
            .unwrap();
        c.close(
            "CPU load is the busy fraction of the tick delta",
            monitor.cpu_percent().unwrap_or(f64::NAN),
            60.0,
            1e-9,
        );
        c.close(
            "memory use is the used ratio",
            monitor.memory_used_ratio(),
            0.25,
            1e-9,
        );
        c.eq_str(
            "a quarter-full device is not under pressure",
            monitor.pressure().as_str(),
            "normal",
        );
        c.eq_str("41°C is nominal", monitor.thermal().as_str(), "nominal");

        // The window average includes the first sample.
        monitor
            .push(sample(2000, 1060, 2200, gib(5.6), gib(8.0), 78.0, 88.0, false))
            .unwrap();
        c.close(
            "the window average is computed from first and last",
            monitor.average_cpu_percent().unwrap_or(f64::NAN),
            70.0,
            1e-9,
        );
        c.eq_str(
            "70% memory is still normal",
            monitor.pressure().as_str(),
            "normal",
        );
        c.eq_str("78°C is hot", monitor.thermal().as_str(), "hot");

        // 90% memory crosses the critical line, and a cool thermal reading returns.
        monitor
            .push(sample(3000, 1100, 2400, gib(7.2), gib(8.0), 40.0, 87.0, false))
            .unwrap();
        c.eq_str(
            "90% memory is critical",
            monitor.pressure().as_str(),
            "critical",
        );
        c.eq_str(
            "thermal state follows the latest sensor reading",
            monitor.thermal().as_str(),
            "nominal",
        );
        c.close(
            "the latest interval is 80% busy",
            monitor.cpu_percent().unwrap_or(f64::NAN),
            80.0,
            1e-9,
        );

        // Drain: 3 points over 2 hours losing 4 points -> 2 points per hour.
        let mut drain = Monitor::new(120).unwrap();
        drain.push(sample(0, 0, 0, 0.0, 1.0, 40.0, 100.0, false)).unwrap();
        drain
            .push(sample(3_600_000, 0, 0, 0.0, 1.0, 40.0, 98.0, false))
            .unwrap();
        drain
            .push(sample(7_200_000, 0, 0, 0.0, 1.0, 40.0, 96.0, false))
            .unwrap();
        c.close(
            "drain is fitted, not guessed",
            drain.drain_per_hour().unwrap_or(f64::NAN),
            2.0,
            1e-9,
        );
        c.close(
            "runtime is percent divided by drain",
            drain.estimated_runtime_hours().unwrap_or(f64::NAN),
            48.0,
            1e-6,
        );

        // Charging samples do not count toward drain.
        drain
            .push(sample(10_800_000, 0, 0, 0.0, 1.0, 40.0, 99.0, true))
            .unwrap();
        c.close(
            "charging samples are excluded from the fit",
            drain.drain_per_hour().unwrap_or(f64::NAN),
            2.0,
            1e-9,
        );
        c.ok(
            "no runtime estimate while charging",
            drain.estimated_runtime_hours().is_none(),
        );

        // Thermal ladder.
        let mut thermal = Monitor::new(120).unwrap();
        thermal
            .push(sample(0, 0, 0, 0.0, gib(1.0), 86.0, 50.0, false))
            .unwrap();
        c.eq_str(
            "86°C reports throttling",
            thermal.thermal().as_str(),
            "throttling",
        );

        // Ring buffer keeps the newest samples.
        let mut ring = Monitor::new(2).unwrap();
        ring.push(sample(0, 0, 100, 0.0, 1.0, 40.0, 50.0, false)).unwrap();
        ring
            .push(sample(1000, 10, 200, 0.0, 1.0, 40.0, 50.0, false))
            .unwrap();
        ring
            .push(sample(2000, 30, 300, 0.0, 1.0, 40.0, 50.0, false))
            .unwrap();
        c.eq_usize("the buffer is bounded", ring.size(), 2);
        c.close(
            "the rate uses the retained samples",
            ring.cpu_percent().unwrap_or(f64::NAN),
            80.0,
            1e-9,
        );

        // Bad counters are rejected instead of producing negative percentages.
        c.ok(
            "idle ticks above total ticks are rejected",
            ring.push(sample(3000, 5, 4, 0.0, 1.0, 40.0, 50.0, false)).is_err(),
        );
        c.ok(
            "out-of-order timestamps are rejected",
            ring.push(sample(2000, 0, 1, 0.0, 1.0, 40.0, 50.0, false)).is_err(),
        );
        c.ok(
            "a zero memory total is rejected",
            ring.push(sample(3000, 0, 1, 0.0, 0.0, 40.0, 50.0, false)).is_err(),
        );

        // Summary is readable and names the state.
        c.ok(
            "the summary shows memory",
            monitor.summary().contains("mem 90%"),
        );
        c.ok(
            "an empty monitor says so",
            Monitor::new(120).unwrap().summary().contains("no samples"),
        );
        c.eq_str(
            "no samples reads as normal pressure",
            Monitor::new(120).unwrap().pressure().as_str(),
            "normal",
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::SystemMonitorApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
