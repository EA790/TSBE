//! Ported from `apps/system/downloadManager.ts`.
//!
//! Range planning, resume and retry. A download is split into byte ranges; the
//! planner proves the ranges tile the file with no gap and no overlap, which is
//! what makes a resumed download correct instead of merely plausible. Resume is
//! conditional: if the server's ETag changed the partial bytes belong to a
//! different file and are discarded.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub index: usize,
    pub start: f64,
    pub end: f64,
    pub received: f64,
}

pub fn plan_segments(total_bytes: f64, count: f64) -> Result<Vec<Segment>, String> {
    if total_bytes < 0.0 || total_bytes.fract() != 0.0 || !total_bytes.is_finite() {
        return Err("total size must be a non-negative integer".to_string());
    }
    if count < 1.0 || count.fract() != 0.0 || !count.is_finite() {
        return Err("segment count must be at least one".to_string());
    }
    let size = if total_bytes == 0.0 {
        0.0
    } else {
        (total_bytes / count).ceil()
    };
    let mut segments = Vec::new();
    let mut i = 0.0;
    while i < count {
        let start = i * size;
        let end = total_bytes.min(start + size);
        if start >= end {
            break;
        }
        segments.push(Segment {
            index: segments.len(),
            start,
            end,
            received: 0.0,
        });
        i += 1.0;
    }
    Ok(segments)
}

/// The HTTP Range header for a segment, or `None` when it is already complete.
pub fn range_header(segment: &Segment) -> Option<String> {
    let from = segment.start + segment.received;
    if from >= segment.end {
        return None;
    }
    Some(format!("bytes={}-{}", from, segment.end - 1.0))
}

fn clamp(value: f64, min: f64, max: f64) -> f64 {
    min.max(max.min(value))
}

/// Exponential backoff with an optional deterministic jitter in [0, 0.5].
pub fn backoff_delay(attempt: f64, base_ms: f64, cap_ms: f64, jitter: f64) -> Result<f64, String> {
    if attempt < 0.0 {
        return Err("attempt cannot be negative".to_string());
    }
    let raw = base_ms * 2f64.powf(attempt);
    let bounded = cap_ms.min(raw) * (1.0 + clamp(jitter, 0.0, 0.5));
    Ok(bounded.round())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    Pending,
    Active,
    Paused,
    Done,
    Failed,
}

impl JobState {
    fn as_str(self) -> &'static str {
        match self {
            JobState::Pending => "pending",
            JobState::Active => "active",
            JobState::Paused => "paused",
            JobState::Done => "done",
            JobState::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub total_bytes: f64,
    pub segments: Vec<Segment>,
    pub etag: Option<String>,
    pub checksum: Option<String>,
    state: JobState,
    attempts: usize,
    last_error: Option<String>,
}

impl DownloadJob {
    pub fn new(
        total_bytes: f64,
        etag: Option<&str>,
        segments: f64,
        checksum: Option<&str>,
    ) -> Result<DownloadJob, String> {
        Ok(DownloadJob {
            total_bytes,
            segments: plan_segments(total_bytes, segments)?,
            etag: etag.map(|value| value.to_string()),
            checksum: checksum.map(|value| value.to_string()),
            state: JobState::Pending,
            attempts: 0,
            last_error: None,
        })
    }

    pub fn status(&self) -> JobState {
        self.state
    }

    pub fn received(&self) -> f64 {
        self.segments.iter().map(|segment| segment.received).sum()
    }

    pub fn progress(&self) -> f64 {
        if self.total_bytes == 0.0 {
            1.0
        } else {
            self.received() / self.total_bytes
        }
    }

    pub fn retry_count(&self) -> usize {
        self.attempts
    }

    pub fn error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    pub fn complete(&self) -> bool {
        self.received() == self.total_bytes
    }

    /// The segment that should be requested next.
    pub fn next_segment(&mut self) -> Option<&mut Segment> {
        self.segments
            .iter_mut()
            .find(|segment| segment.received < segment.end - segment.start)
    }

    /// The Range header for one segment, by index.
    pub fn range_header_of(&self, index: usize) -> Result<Option<String>, String> {
        let segment = self
            .segments
            .get(index)
            .ok_or_else(|| format!("there is no segment {index}"))?;
        Ok(range_header(segment))
    }

    pub fn start(&mut self) -> Result<(), String> {
        if self.state == JobState::Done {
            return Err("the download is already complete".to_string());
        }
        self.state = JobState::Active;
        Ok(())
    }

    /// Bytes from the server for the current segment. Stops at the segment end.
    pub fn receive(&mut self, bytes: f64) -> Result<(), String> {
        if self.state != JobState::Active {
            return Err(format!("cannot receive while {}", self.state.as_str()));
        }
        if bytes <= 0.0 {
            return Ok(());
        }
        let mut remaining = bytes;
        while remaining > 0.0 {
            let segment = match self.next_segment() {
                Some(segment) => segment,
                None => return Err("no segment is waiting for data".to_string()),
            };
            let capacity = segment.end - segment.start - segment.received;
            let take = capacity.min(remaining);
            segment.received += take;
            remaining -= take;
        }
        if self.complete() {
            self.state = JobState::Done;
        }
        Ok(())
    }

    pub fn pause(&mut self) {
        if self.state == JobState::Active {
            self.state = JobState::Paused;
        }
    }

    /// Resumes only when the remote identity is unchanged. A different ETag means
    /// the partial data is unusable, so the job restarts from zero.
    pub fn resume(&mut self, remote_etag: Option<&str>, at: f64) -> &'static str {
        if self.state == JobState::Done {
            return "resumed";
        }
        if self.etag.is_none() {
            self.etag = remote_etag.map(|value| value.to_string());
            self.state = JobState::Active;
            return "resumed";
        }
        if let Some(remote) = remote_etag {
            if Some(remote) != self.etag.as_deref() {
                for segment in &mut self.segments {
                    segment.received = 0.0;
                }
                self.etag = Some(remote.to_string());
                self.attempts += 1;
                self.last_error = Some(format!("remote file changed at {at}"));
                self.state = JobState::Active;
                return "restarted";
            }
        }
        self.state = JobState::Active;
        "resumed"
    }

    /// Records a failed attempt; returns the delay before the next try, or `None`
    /// when the retry budget is spent.
    pub fn fail(
        &mut self,
        reason: &str,
        max_attempts: usize,
        base_ms: f64,
        cap_ms: f64,
    ) -> Option<f64> {
        self.attempts += 1;
        self.last_error = Some(reason.to_string());
        self.state = JobState::Failed;
        if self.attempts >= max_attempts {
            return None;
        }
        backoff_delay((self.attempts - 1) as f64, base_ms, cap_ms, 0.0).ok()
    }

    /// Verifies a received file. `actual_checksum` is computed by the host over
    /// the assembled bytes; the engine never claims a check it did not run.
    pub fn verify(&mut self, actual_checksum: &str) -> Result<bool, String> {
        if !self.complete() {
            return Err("cannot verify an incomplete download".to_string());
        }
        let expected = match &self.checksum {
            Some(checksum) => checksum.clone(),
            None => return Ok(true),
        };
        let ok = actual_checksum.to_lowercase() == expected.to_lowercase();
        if !ok {
            self.state = JobState::Failed;
            self.last_error = Some("checksum mismatch".to_string());
        }
        Ok(ok)
    }
}

fn segment(index: usize, start: f64, end: f64, received: f64) -> Segment {
    Segment {
        index,
        start,
        end,
        received,
    }
}

pub struct DownloadManagerApp;

impl crate::AppFeature for DownloadManagerApp {
    fn id(&self) -> u32 {
        33
    }
    fn key(&self) -> &'static str {
        "download-manager"
    }
    fn name(&self) -> &'static str {
        "Download Manager"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &["planSegments", "rangeHeader", "backoffDelay", "DownloadJob"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network", "files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Planning and resume logic are pure; the host performs HTTP requests and writes bytes."
    }
    fn run(&self, c: &mut Checks) {
        let segments = plan_segments(1000.0, 4.0).unwrap();
        c.eq_usize("four segments are planned", segments.len(), 4);
        c.close("the first starts at zero", segments[0].start, 0.0, 1e-9);
        c.close("the last ends at the file size", segments[3].end, 1000.0, 1e-9);
        for i in 1..segments.len() {
            c.eq_str(
                "segments tile without a gap",
                &format!("{}", segments[i].start),
                &format!("{}", segments[i - 1].end),
            );
        }
        c.close(
            "the ranges cover the whole file",
            segments.iter().map(|s| s.end - s.start).sum::<f64>(),
            1000.0,
            1e-9,
        );
        c.eq_usize(
            "a small file splits into one range per two bytes",
            plan_segments(10.0, 8.0).unwrap().len(),
            5,
        );
        c.eq_usize("an empty file needs no ranges", plan_segments(0.0, 4.0).unwrap().len(), 0);
        c.ok("a negative size is rejected", plan_segments(-1.0, 4.0).is_err());
        c.ok("a zero segment count is rejected", plan_segments(100.0, 0.0).is_err());

        c.eq_str(
            "a range header is inclusive",
            &range_header(&segment(0, 0.0, 100.0, 0.0)).unwrap_or_default(),
            "bytes=0-99",
        );
        c.eq_str(
            "a partially received range resumes where it stopped",
            &range_header(&segment(0, 100.0, 200.0, 40.0)).unwrap_or_default(),
            "bytes=140-199",
        );
        c.ok(
            "a complete segment needs no request",
            range_header(&segment(0, 0.0, 100.0, 100.0)).is_none(),
        );

        // Backoff doubles and caps.
        c.close(
            "the first retry waits the base delay",
            backoff_delay(0.0, 1000.0, 60_000.0, 0.0).unwrap(),
            1000.0,
            1e-9,
        );
        c.close(
            "backoff doubles",
            backoff_delay(3.0, 1000.0, 60_000.0, 0.0).unwrap(),
            8000.0,
            1e-9,
        );
        c.close(
            "backoff is capped",
            backoff_delay(20.0, 1000.0, 60_000.0, 0.0).unwrap(),
            60_000.0,
            1e-9,
        );
        c.close(
            "jitter extends but stays bounded",
            backoff_delay(2.0, 1000.0, 60_000.0, 0.5).unwrap(),
            6000.0,
            1e-9,
        );

        // A job receives, pauses and resumes with the same ETag.
        let mut job = DownloadJob::new(100.0, Some("\"v1\""), 2.0, Some("ABC123")).unwrap();
        c.eq_str("a job starts pending", job.status().as_str(), "pending");
        c.ok("receiving before start is refused", job.receive(10.0).is_err());
        job.start().unwrap();
        job.receive(30.0).unwrap();
        c.close("received bytes accumulate", job.received(), 30.0, 1e-9);
        c.close("progress is the received fraction", job.progress(), 0.3, 1e-9);
        c.eq_usize(
            "the first segment is still open",
            job.segments
                .iter()
                .find(|s| s.received < s.end - s.start)
                .map(|s| s.index)
                .unwrap_or(99),
            0,
        );
        c.eq_str(
            "the next request resumes inside the segment",
            &job.range_header_of(0).unwrap().unwrap_or_default(),
            "bytes=30-49",
        );

        job.pause();
        c.eq_str("pause is recorded", job.status().as_str(), "paused");
        c.ok("a paused job does not receive", job.receive(1.0).is_err());
        c.eq_str("the same ETag resumes", job.resume(Some("\"v1\""), 0.0), "resumed");
        c.close("resume keeps the partial bytes", job.received(), 30.0, 1e-9);

        job.receive(70.0).unwrap();
        c.close("the rest of the file arrives", job.received(), 100.0, 1e-9);
        c.eq_str("a full job is done", job.status().as_str(), "done");
        c.close("a complete job reports full progress", job.progress(), 1.0, 1e-9);
        c.ok("a completed job cannot restart", job.start().is_err());
        c.ok(
            "the checksum matches case-insensitively",
            job.verify("abc123").unwrap(),
        );

        // A changed ETag discards the partial data.
        let mut changed = DownloadJob::new(200.0, Some("\"v1\""), 2.0, None).unwrap();
        changed.start().unwrap();
        changed.receive(50.0).unwrap();
        c.eq_str("a changed ETag restarts", changed.resume(Some("\"v2\""), 0.0), "restarted");
        c.close("the stale bytes are discarded", changed.received(), 0.0, 1e-9);
        c.eq_usize("the restart is recorded as an attempt", changed.retry_count(), 1);

        // Failures back off, then give up.
        let mut flaky = DownloadJob::new(10.0, None, 1.0, None).unwrap();
        flaky.start().unwrap();
        c.close(
            "the first retry delay is returned",
            flaky.fail("timeout", 3, 100.0, 1000.0).unwrap_or(-1.0),
            100.0,
            1e-9,
        );
        c.close(
            "the delay grows",
            flaky.fail("timeout", 3, 100.0, 1000.0).unwrap_or(-1.0),
            200.0,
            1e-9,
        );
        c.ok(
            "the retry budget is finite",
            flaky.fail("timeout", 3, 100.0, 1000.0).is_none(),
        );
        c.eq_str("the last error is kept", flaky.error().unwrap_or(""), "timeout");

        // Completion and checksum failure.
        let mut bad = DownloadJob::new(5.0, None, 1.0, Some("deadbeef")).unwrap();
        bad.start().unwrap();
        bad.receive(5.0).unwrap();
        c.ok(
            "a bad checksum fails verification",
            !bad.verify("deadbeee").unwrap(),
        );
        c.eq_str("a checksum failure marks the job failed", bad.status().as_str(), "failed");
        c.ok(
            "an incomplete job cannot be verified",
            DownloadJob::new(5.0, None, 4.0, None).unwrap().verify("x").is_err(),
        );
        c.ok(
            "an empty file is complete on creation",
            DownloadJob::new(0.0, None, 4.0, None).unwrap().complete(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::DownloadManagerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
