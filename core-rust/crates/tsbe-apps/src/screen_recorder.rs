//! Ported from `apps/media/screenRecorder.ts`.
//!
//! A capture scheduler: which source frames to keep, dropping or duplicating to
//! hit a target rate, when to force a keyframe and when to roll the file over.

use tsbe_core::feature::Checks;

#[derive(Clone, Copy, Debug)]
pub struct CaptureConfig {
    pub source_fps: f64,
    pub target_fps: f64,
    pub keyframe_seconds: f64,
    pub segment_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrameDecision {
    pub index: i64,
    pub keyframe: bool,
    pub fresh: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecorderStats {
    pub written: usize,
    pub duplicated: usize,
    pub dropped: usize,
    pub keyframes: usize,
    pub segments: usize,
}

#[derive(Clone, Debug)]
pub struct CaptureScheduler {
    config: CaptureConfig,
    output: i64,
    last_source: Option<i64>,
    stats: RecorderStats,
    keyframe_every: i64,
    segment_frames: i64,
}

impl CaptureScheduler {
    pub fn new(config: CaptureConfig) -> Result<Self, String> {
        if config.source_fps <= 0.0 || config.target_fps <= 0.0 {
            return Err("frame rates must be positive".to_string());
        }
        if config.target_fps > config.source_fps {
            return Err("the target rate cannot exceed the source rate without interpolation".to_string());
        }
        if config.keyframe_seconds <= 0.0 {
            return Err("the keyframe interval must be positive".to_string());
        }
        Ok(Self {
            config,
            output: 0,
            last_source: None,
            stats: RecorderStats { segments: 1, ..RecorderStats::default() },
            keyframe_every: (config.keyframe_seconds * config.target_fps).round().max(1.0) as i64,
            segment_frames: if config.segment_seconds > 0.0 {
                (config.segment_seconds * config.target_fps).round() as i64
            } else {
                0
            },
        })
    }

    pub fn written(&self) -> usize {
        self.stats.written
    }

    pub fn current_segment(&self) -> usize {
        self.stats.segments
    }

    pub fn counters(&self) -> RecorderStats {
        self.stats
    }

    /// Offers a source frame; returns the output frame to write or `None` to skip.
    pub fn offer(&mut self, source_index: i64) -> Result<Option<FrameDecision>, String> {
        if let Some(last) = self.last_source {
            if source_index < last {
                return Err("source frames must arrive in order".to_string());
            }
        }
        let ratio = self.config.source_fps / self.config.target_fps;
        let target_index = (source_index as f64 / ratio).floor() as i64;
        let repeated = self.last_source == Some(source_index);
        if target_index < self.output {
            if repeated {
                self.stats.duplicated += 1;
            } else {
                self.stats.dropped += 1;
            }
            return Ok(None);
        }

        let index = self.output;
        let fresh = !repeated;
        self.output += 1;
        self.last_source = Some(source_index);
        self.stats.written += 1;
        let keyframe = index % self.keyframe_every == 0;
        if keyframe {
            self.stats.keyframes += 1;
        }
        if self.segment_frames > 0 && index > 0 && index % self.segment_frames == 0 {
            self.stats.segments += 1;
        }
        Ok(Some(FrameDecision { index, keyframe, fresh }))
    }

    pub fn should_roll(&self, index: i64) -> bool {
        self.segment_frames > 0 && index > 0 && index % self.segment_frames == 0
    }

    pub fn frames_for(&self, seconds: f64) -> Result<i64, String> {
        if seconds < 0.0 {
            return Err("duration cannot be negative".to_string());
        }
        Ok((seconds * self.config.target_fps).round() as i64)
    }

    pub fn estimated_bytes(&self, seconds: f64, bytes_per_frame: f64) -> Result<f64, String> {
        if bytes_per_frame < 0.0 {
            return Err("frame size cannot be negative".to_string());
        }
        Ok(self.frames_for(seconds)? as f64 * bytes_per_frame)
    }
}

/// Selects the lowest supported capture rate that can sustain the target.
pub fn choose_source_rate(target_fps: f64, supported: &[f64]) -> Result<f64, String> {
    if target_fps <= 0.0 {
        return Err("target rate must be positive".to_string());
    }
    let mut usable: Vec<f64> = supported.iter().copied().filter(|rate| *rate >= target_fps).collect();
    usable.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if let Some(first) = usable.first() {
        return Ok(*first);
    }
    supported
        .iter()
        .copied()
        .fold(None, |best, rate| match best {
            Some(value) if value >= rate => Some(value),
            _ => Some(rate),
        })
        .ok_or_else(|| "the device reports no supported rates".to_string())
}

#[derive(Clone, Copy, Debug)]
pub struct FrameBudget {
    pub ok: bool,
    pub budget_ms: f64,
    pub total_ms: f64,
}

pub fn frame_budget_ms(target_fps: f64, encode_ms: f64, capture_ms: f64) -> Result<FrameBudget, String> {
    if target_fps <= 0.0 {
        return Err("target rate must be positive".to_string());
    }
    let budget_ms = 1000.0 / target_fps;
    let total_ms = encode_ms + capture_ms;
    Ok(FrameBudget {
        ok: total_ms <= budget_ms,
        budget_ms,
        total_ms,
    })
}

pub struct ScreenRecorderApp;

impl crate::AppFeature for ScreenRecorderApp {
    fn id(&self) -> u32 {
        12
    }
    fn key(&self) -> &'static str {
        "screen-recorder"
    }
    fn name(&self) -> &'static str {
        "Screen Recorder"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["CaptureScheduler.offer", "shouldRoll", "chooseSourceRate", "frameBudgetMs"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media", "device"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Scheduling and accounting are real; the host captures the screen and encodes."
    }
    fn run(&self, c: &mut Checks) {
        let cfg = |source_fps: f64, target_fps: f64, keyframe_seconds: f64, segment_seconds: f64| CaptureConfig {
            source_fps,
            target_fps,
            keyframe_seconds,
            segment_seconds,
        };
        let mut exact = CaptureScheduler::new(cfg(30.0, 30.0, 1.0, 0.0)).expect("valid config");
        for i in 0..30 {
            let _ = exact.offer(i);
        }
        c.eq_usize("a one-to-one capture writes every frame", exact.written(), 30);
        c.eq_usize("nothing is dropped", exact.counters().dropped, 0);
        c.eq_usize("nothing is duplicated", exact.counters().duplicated, 0);
        c.eq_usize("a one-second interval gives one keyframe in one second", exact.counters().keyframes, 1);

        let mut down = CaptureScheduler::new(cfg(60.0, 30.0, 2.0, 0.0)).expect("valid config");
        for i in 0..60 {
            let _ = down.offer(i);
        }
        c.eq_usize("sixty source frames become thirty output frames", down.written(), 30);
        c.eq_usize("the surplus frames are counted as dropped", down.counters().dropped, 30);
        c.ok(
            "a target above the source is refused",
            CaptureScheduler::new(cfg(15.0, 30.0, 1.0, 0.0)).is_err(),
        );

        let mut key = CaptureScheduler::new(cfg(30.0, 30.0, 0.5, 0.0)).expect("valid config");
        let mut flags = Vec::new();
        for i in 0..45 {
            if let Ok(Some(decision)) = key.offer(i) {
                flags.push(decision.keyframe);
            }
        }
        c.eq_usize("a half-second interval gives three keyframes in 1.5 s", flags.iter().filter(|v| **v).count(), 3);
        c.ok("the first frame is a keyframe", flags.first().copied().unwrap_or(false));
        c.ok("and the one at the interval", flags.get(15).copied().unwrap_or(false));
        c.ok("the frames between are not", !flags.get(1).copied().unwrap_or(true));

        let mut rolls = CaptureScheduler::new(cfg(30.0, 30.0, 1.0, 1.0)).expect("valid config");
        for i in 0..90 {
            let _ = rolls.offer(i);
        }
        c.eq_usize("one-second segments produce three files", rolls.counters().segments, 3);
        c.eq_usize("the current segment index is reported", rolls.current_segment(), 3);
        c.ok("the boundary frame rolls the file", rolls.should_roll(30));
        c.ok("inside a segment no roll happens", !rolls.should_roll(31));

        c.eq_usize("a duration converts to frames", rolls.frames_for(2.5).unwrap_or(-1) as usize, 75);
        c.close("the storage estimate is frames times frame size", rolls.estimated_bytes(2.0, 1000.0).unwrap_or(-1.0), 60_000.0, 1e-9);
        c.ok("a negative duration is rejected", rolls.frames_for(-1.0).is_err());
        c.ok("a negative frame size is rejected", rolls.estimated_bytes(1.0, -1.0).is_err());

        let budget = frame_budget_ms(30.0, 10.0, 20.0).expect("valid rate");
        c.ok("30 ms of work fits a 33 ms budget", budget.ok);
        c.ok(
            "45 ms of work does not",
            !frame_budget_ms(30.0, 25.0, 20.0).map(|b| b.ok).unwrap_or(true),
        );
        c.close("the budget is one frame interval", budget.budget_ms, 1000.0 / 30.0, 1e-9);

        c.close("the exact supported rate is chosen", choose_source_rate(30.0, &[15.0, 24.0, 30.0, 60.0]).unwrap_or(-1.0), 30.0, 1e-9);
        c.close("the next higher rate is chosen", choose_source_rate(25.0, &[15.0, 24.0, 30.0, 60.0]).unwrap_or(-1.0), 30.0, 1e-9);
        c.close("when none is high enough, the fastest is reported", choose_source_rate(120.0, &[15.0, 30.0]).unwrap_or(-1.0), 30.0, 1e-9);
        c.ok("an empty rate list is an error", choose_source_rate(30.0, &[]).is_err());

        let mut slow = CaptureScheduler::new(cfg(30.0, 30.0, 1.0, 0.0)).expect("valid config");
        let _ = slow.offer(0);
        let _ = slow.offer(0);
        c.eq_usize("a repeated source frame is counted as duplicated", slow.counters().duplicated, 1);
        c.ok("frames cannot go backwards", slow.offer(-1).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ScreenRecorderApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
