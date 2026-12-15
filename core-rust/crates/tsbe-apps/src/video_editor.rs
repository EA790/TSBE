//! Ported from `apps/media/videoEditor.ts`.
//!
//! A non-destructive timeline of frame-accurate clips: append, split, ripple
//! delete, trim, resolve and keyframe sampling, all in frames.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub id: String,
    pub start: i64,
    pub length: i64,
    pub source_in: i64,
    pub speed: f64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    pub fps: f64,
    pub clips: Vec<Clip>,
}

pub fn create_timeline(fps: f64) -> Result<Timeline, String> {
    if !fps.is_finite() || fps <= 0.0 {
        return Err("fps must be positive".to_string());
    }
    Ok(Timeline { fps, clips: Vec::new() })
}

/// Appends a clip after the current last frame.
pub fn append(timeline: &mut Timeline, length: f64, source_in: f64, speed: f64, label: &str) -> Result<Clip, String> {
    if length <= 0.0 {
        return Err("a clip needs a positive length".to_string());
    }
    if speed <= 0.0 {
        return Err("speed must be positive".to_string());
    }
    let start = timeline.clips.last().map(|last| last.start + last.length).unwrap_or(0);
    let created = Clip {
        id: format!("clip{}", timeline.clips.len() + 1),
        start,
        length: length.round() as i64,
        source_in: source_in.round().max(0.0) as i64,
        speed,
        label: label.to_string(),
    };
    timeline.clips.push(created.clone());
    Ok(created)
}

pub fn duration(timeline: &Timeline) -> i64 {
    timeline.clips.last().map(|last| last.start + last.length).unwrap_or(0)
}

/// Splits the clip under `frame` into two, preserving source continuity.
pub fn split(timeline: &mut Timeline, frame: i64) -> bool {
    let index = timeline
        .clips
        .iter()
        .position(|clip| frame > clip.start && frame < clip.start + clip.length);
    let index = match index {
        Some(index) => index,
        None => return false,
    };
    let clip = timeline.clips[index].clone();
    let offset = frame - clip.start;
    let right = Clip {
        id: format!("{}b", clip.id),
        start: frame,
        length: clip.length - offset,
        source_in: (clip.source_in as f64 + offset as f64 * clip.speed).round() as i64,
        speed: clip.speed,
        label: clip.label.clone(),
    };
    timeline.clips[index].length = offset;
    timeline.clips.insert(index + 1, right);
    true
}

/// Deletes a clip and closes the gap.
pub fn ripple_delete(timeline: &mut Timeline, id: &str) -> bool {
    let index = match timeline.clips.iter().position(|clip| clip.id == id) {
        Some(index) => index,
        None => return false,
    };
    let removed = timeline.clips.remove(index);
    for clip in timeline.clips.iter_mut().skip(index) {
        clip.start -= removed.length;
    }
    true
}

/// Trims the in point of a clip, keeping the source aligned.
pub fn trim_in(timeline: &mut Timeline, id: &str, frames: f64) -> bool {
    let index = match timeline.clips.iter().position(|clip| clip.id == id) {
        Some(index) => index,
        None => return false,
    };
    let delta = frames.round() as i64;
    let clip = &mut timeline.clips[index];
    if delta <= 0 || delta >= clip.length {
        return false;
    }
    clip.start += delta;
    clip.length -= delta;
    clip.source_in = (clip.source_in as f64 + delta as f64 * clip.speed).round() as i64;
    true
}

/// Resolves a timeline frame to the clip and source frame that should be shown.
pub fn resolve(timeline: &Timeline, frame: i64) -> Option<(Clip, i64)> {
    if frame < 0 || frame >= duration(timeline) {
        return None;
    }
    let clip = timeline
        .clips
        .iter()
        .find(|clip| frame >= clip.start && frame < clip.start + clip.length)?;
    let source_frame = (clip.source_in as f64 + (frame - clip.start) as f64 * clip.speed).round() as i64;
    Some((clip.clone(), source_frame))
}

/// Samples a linear keyframe track; values are held outside the range.
pub fn sample_keyframes(track: &[(i64, f64)], frame: i64) -> Result<f64, String> {
    if track.is_empty() {
        return Err("there are no keyframes to sample".to_string());
    }
    let mut sorted = track.to_vec();
    sorted.sort_by_key(|(at, _)| *at);
    let first = sorted[0];
    let last = sorted[sorted.len() - 1];
    if frame <= first.0 {
        return Ok(first.1);
    }
    if frame >= last.0 {
        return Ok(last.1);
    }
    for pair in sorted.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if frame <= b.0 {
            let t = (frame - a.0) as f64 / (b.0 - a.0) as f64;
            return Ok(a.1 + (b.1 - a.1) * t);
        }
    }
    Ok(last.1)
}

/// A transition cannot be longer than either neighbouring clip.
pub fn transition_frames(a: &Clip, b: &Clip, requested: f64) -> Result<i64, String> {
    if a.start + a.length != b.start {
        return Err("a transition needs adjacent clips".to_string());
    }
    let limit = a.length.min(b.length);
    Ok((requested.round() as i64).clamp(0, limit))
}

/// Frame-exact export segment plan, split by an encoder's GOP length.
pub fn export_segments(timeline: &Timeline, gop: i64) -> Result<Vec<(i64, i64)>, String> {
    if gop <= 0 {
        return Err("GOP length must be positive".to_string());
    }
    let total = duration(timeline);
    let mut segments = Vec::new();
    let mut start = 0i64;
    while start < total {
        segments.push((start, gop.min(total - start)));
        start += gop;
    }
    Ok(segments)
}

pub struct VideoEditorApp;

impl crate::AppFeature for VideoEditorApp {
    fn id(&self) -> u32 {
        10
    }
    fn key(&self) -> &'static str {
        "video-editor"
    }
    fn name(&self) -> &'static str {
        "Video Editor"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["createTimeline", "append", "split", "rippleDelete", "trimIn", "resolve", "sampleKeyframes", "exportSegments"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media", "files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Timeline arithmetic is real; the host decodes frames and encodes the export."
    }
    fn run(&self, c: &mut Checks) {
        let mut timeline = create_timeline(30.0).unwrap_or(Timeline { fps: 30.0, clips: Vec::new() });
        let a = append(&mut timeline, 90.0, 0.0, 1.0, "establishing").unwrap_or_else(|_| timeline.clips[0].clone());
        let b = append(&mut timeline, 60.0, 300.0, 1.0, "close-up").unwrap_or_else(|_| timeline.clips[0].clone());
        c.eq_usize("the first clip starts at zero", a.start as usize, 0);
        c.eq_usize("the second follows immediately", b.start as usize, 90);
        c.eq_usize("the timeline length is the end of the last clip", duration(&timeline) as usize, 150);

        c.eq_usize("the first frame maps to the source in point", resolve(&timeline, 0).map(|r| r.1).unwrap_or(-1) as usize, 0);
        c.eq_usize("a frame inside the first clip maps one-to-one", resolve(&timeline, 45).map(|r| r.1).unwrap_or(-1) as usize, 45);
        c.eq_usize("the second clip starts at its own in point", resolve(&timeline, 90).map(|r| r.1).unwrap_or(-1) as usize, 300);
        c.eq_str(
            "the last frame belongs to the last clip",
            &resolve(&timeline, 149).map(|r| r.0.id).unwrap_or_default(),
            &b.id,
        );
        c.ok("past the end there is no frame", resolve(&timeline, 150).is_none());

        c.ok("a frame inside a clip splits it", split(&mut timeline, 120));
        c.eq_usize("the split produces two clips", timeline.clips.len(), 3);
        let right = timeline.clips.get(2).cloned().unwrap_or(a.clone());
        c.eq_usize("the right half keeps the remaining length", right.length as usize, 30);
        c.eq_usize("and its source continues where the left ended", right.source_in as usize, 330);
        c.eq_usize("the split frame shows the right source frame", resolve(&timeline, 120).map(|r| r.1).unwrap_or(0) as usize, 330);
        c.ok("splitting on a boundary does nothing", !split(&mut timeline, 0));

        let mut fast = create_timeline(30.0).unwrap_or(Timeline { fps: 30.0, clips: Vec::new() });
        let _ = append(&mut fast, 60.0, 0.0, 2.0, "timelapse");
        c.eq_usize("double speed consumes twice the source", resolve(&fast, 30).map(|r| r.1).unwrap_or(0) as usize, 60);

        let mut ripple = create_timeline(30.0).unwrap_or(Timeline { fps: 30.0, clips: Vec::new() });
        let _ = append(&mut ripple, 30.0, 0.0, 1.0, "a");
        let _ = append(&mut ripple, 30.0, 0.0, 1.0, "b");
        let third = append(&mut ripple, 30.0, 0.0, 1.0, "c").unwrap_or(a.clone());
        c.eq_usize("the third clip starts after two", third.start as usize, 60);
        c.ok("the middle clip is deleted", ripple_delete(&mut ripple, "clip2"));
        c.eq_usize("the timeline shortens", duration(&ripple) as usize, 60);
        c.eq_usize("the following clip moves up", ripple.clips.get(1).map(|c| c.start).unwrap_or(-1) as usize, 30);
        c.ok("deleting an unknown clip is harmless", !ripple_delete(&mut ripple, "nope"));

        let mut trim = create_timeline(30.0).unwrap_or(Timeline { fps: 30.0, clips: Vec::new() });
        let _ = append(&mut trim, 100.0, 10.0, 1.0, "take");
        c.ok("the head can be trimmed", trim_in(&mut trim, "clip1", 20.0));
        c.eq_usize("the clip is shorter", trim.clips.first().map(|c| c.length).unwrap_or(0) as usize, 80);
        c.eq_usize("the source in point advances", trim.clips.first().map(|c| c.source_in).unwrap_or(0) as usize, 30);
        c.ok("a zero trim is a no-op", !trim_in(&mut trim, "clip1", 0.0));
        c.ok("a trim past the end is refused", !trim_in(&mut trim, "clip1", 500.0));

        let track = [(0i64, 0.0), (10, 100.0), (20, 0.0)];
        c.close("before the first keyframe the value is held", sample_keyframes(&track, -5).unwrap_or(-1.0), 0.0, 1e-9);
        c.close("between keyframes the value is interpolated", sample_keyframes(&track, 5).unwrap_or(-1.0), 50.0, 1e-9);
        c.close("on a keyframe the exact value is used", sample_keyframes(&track, 10).unwrap_or(-1.0), 100.0, 1e-9);
        c.close("the second segment interpolates back down", sample_keyframes(&track, 15).unwrap_or(-1.0), 50.0, 1e-9);
        c.close("after the last keyframe the value is held", sample_keyframes(&track, 99).unwrap_or(-1.0), 0.0, 1e-9);
        c.ok("sampling an empty track is an error", sample_keyframes(&[], 0).is_err());

        let t1 = Clip { id: "x".into(), start: 0, length: 30, source_in: 0, speed: 1.0, label: "x".into() };
        let t2 = Clip { id: "y".into(), start: 30, length: 20, source_in: 0, speed: 1.0, label: "y".into() };
        c.eq_usize("a valid transition length is kept", transition_frames(&t1, &t2, 10.0).unwrap_or(-1) as usize, 10);
        c.eq_usize("an overlong transition is clamped to the shorter clip", transition_frames(&t1, &t2, 99.0).unwrap_or(-1) as usize, 20);
        c.ok(
            "non-adjacent clips cannot transition",
            transition_frames(&t1, &Clip { start: 40, ..t2.clone() }, 5.0).is_err(),
        );

        let segments = export_segments(&timeline, 40).unwrap_or_default();
        let covered: i64 = segments.iter().map(|segment| segment.1).sum();
        c.eq_usize("the export covers every frame", covered as usize, duration(&timeline) as usize);
        c.eq_usize("the first segment starts at zero", segments.first().map(|s| s.0).unwrap_or(-1) as usize, 0);
        let mut contiguous = true;
        for pair in segments.windows(2) {
            if pair[1].0 != pair[0].0 + pair[0].1 {
                contiguous = false;
            }
        }
        c.ok("segments are contiguous", contiguous);
        c.ok("a zero GOP is rejected", export_segments(&timeline, 0).is_err());
        c.close(
            "an empty timeline is zero frames",
            duration(&create_timeline(24.0).unwrap_or(Timeline { fps: 24.0, clips: Vec::new() })) as f64,
            0.0,
            1e-9,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::VideoEditorApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
