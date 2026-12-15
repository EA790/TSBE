//! Cinematic sequencer: shots on a timeline with keyframed camera tracks.
//!
//! Real here: each shot owns a half-open time range `[start, end)`, a camera track
//! of position/target/fov keys with selectable easing, and actor transform tracks.
//! Validation rejects overlapping shots, empty ranges and keys outside their shot's
//! local time. Sampling finds the bracketing keys, eases the parameter and
//! interpolates; a cross-fade composes two shots with a normalised weight.
//!
//! Simplified: interpolation is linear between keys on each component, so camera
//! orientation is not slerped and a fast pan can shear. Blending is a straight mix of
//! position, target and fov rather than a physical rig, and actor tracks carry no
//! constraints. There is no curve editor or motion blur: the playhead is a pure
//! function of time.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

/// Easing applied to the segment leading into a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Easing {
    Linear,
    Smooth,
    EaseIn,
    EaseOut,
}

impl Easing {
    /// Remap normalised segment time. Every curve maps 0 to 0 and 1 to 1.
    pub fn apply(self, t: f64) -> f64 {
        let t = t.clamp(0.0, 1.0);
        match self {
            Easing::Linear => t,
            Easing::Smooth => t * t * (3.0 - 2.0 * t),
            Easing::EaseIn => t * t,
            Easing::EaseOut => 1.0 - (1.0 - t) * (1.0 - t),
        }
    }
}

/// One camera key, in seconds local to its shot.
#[derive(Clone, Copy, Debug)]
pub struct CameraKey {
    pub time: f64,
    pub position: Vec3,
    pub target: Vec3,
    pub fov: f64,
    pub easing: Easing,
}

impl CameraKey {
    pub fn new(time: f64, position: Vec3, target: Vec3, fov: f64) -> Self {
        CameraKey { time, position, target, fov, easing: Easing::Linear }
    }
    pub fn with_easing(mut self, easing: Easing) -> Self {
        self.easing = easing;
        self
    }
}

/// The composed camera for a moment in time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraState {
    pub position: Vec3,
    pub target: Vec3,
    pub fov: f64,
}

impl CameraState {
    pub fn new(position: Vec3, target: Vec3, fov: f64) -> Self {
        CameraState { position, target, fov }
    }

    /// Weighted mix of two camera states. `weight` 0 returns `a`, 1 returns `b`.
    pub fn blend(a: CameraState, b: CameraState, weight: f64) -> CameraState {
        let w = weight.clamp(0.0, 1.0);
        CameraState {
            position: a.position.lerp(b.position, w),
            target: a.target.lerp(b.target, w),
            fov: a.fov + (b.fov - a.fov) * w,
        }
    }
}

/// A track of actor transform keys, independent of the camera track.
#[derive(Clone, Debug)]
pub struct ActorTrack {
    pub actor: String,
    pub keys: Vec<CameraKey>,
}

impl ActorTrack {
    pub fn new(actor: &str, keys: Vec<CameraKey>) -> Self {
        ActorTrack { actor: actor.to_string(), keys }
    }
    fn sample(&self, local: f64) -> Option<CameraState> {
        sample_keys(&self.keys, local)
    }
}

/// One shot: a time range plus camera and actor tracks.
#[derive(Clone, Debug)]
pub struct Shot {
    pub name: String,
    pub start: f64,
    pub end: f64,
    pub camera: Vec<CameraKey>,
    pub actors: Vec<ActorTrack>,
}

impl Shot {
    pub fn new(name: &str, start: f64, end: f64) -> Self {
        Shot { name: name.to_string(), start, end, camera: Vec::new(), actors: Vec::new() }
    }
    pub fn duration(&self) -> f64 { (self.end - self.start).max(0.0) }
    pub fn contains(&self, time: f64) -> bool { time >= self.start && time < self.end }

    /// Camera state at an absolute timeline time, clamped to the shot range.
    pub fn camera_at(&self, time: f64) -> Option<CameraState> {
        let local = (time - self.start).clamp(0.0, self.duration());
        sample_keys(&self.camera, local)
    }

    /// Actor state at an absolute time, if the actor has a track here.
    pub fn actor_at(&self, actor: &str, time: f64) -> Option<CameraState> {
        let local = (time - self.start).clamp(0.0, self.duration());
        self.actors
            .iter()
            .find(|track| track.actor == actor)
            .and_then(|track| track.sample(local))
    }

    /// Range and key-time problems, empty when the shot is sound.
    pub fn errors(&self) -> Vec<String> {
        let mut out = Vec::new();
        if !(self.end > self.start) {
            out.push(format!("{}: empty time range", self.name));
        }
        for key in &self.camera {
            if key.time < 0.0 || key.time > self.duration() + 1.0e-9 {
                out.push(format!("{}: camera key at {} is outside the shot", self.name, key.time));
            }
        }
        for track in &self.actors {
            for key in &track.keys {
                if key.time < 0.0 || key.time > self.duration() + 1.0e-9 {
                    out.push(format!(
                        "{}: {} key at {} is outside the shot",
                        self.name, track.actor, key.time
                    ));
                }
            }
        }
        out
    }
}
fn sample_keys(keys: &[CameraKey], time: f64) -> Option<CameraState> {
    if keys.is_empty() {
        return None;
    }
    if time <= keys[0].time {
        return Some(state_of(keys[0]));
    }
    if let Some(last) = keys.last() {
        if time >= last.time {
            return Some(state_of(*last));
        }
    }
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if time >= a.time && time <= b.time {
            let span = b.time - a.time;
            let raw = if span.abs() < 1.0e-12 { 0.0 } else { (time - a.time) / span };
            let t = b.easing.apply(raw);
            return Some(CameraState::new(
                a.position.lerp(b.position, t),
                a.target.lerp(b.target, t),
                a.fov + (b.fov - a.fov) * t,
            ));
        }
    }
    None
}
fn state_of(key: CameraKey) -> CameraState {
    CameraState::new(key.position, key.target, key.fov)
}

/// An ordered set of shots. Overlap is a validation error, not a silent sort.
#[derive(Clone, Debug, Default)]
pub struct Sequencer {
    pub shots: Vec<Shot>,
}

impl Sequencer {
    pub fn new() -> Self {
        Sequencer::default()
    }
    pub fn push(&mut self, shot: Shot) {
        self.shots.push(shot);
    }

    /// Sort by start time and reject overlaps, empty ranges and bad keys.
    pub fn validate(&mut self) -> Result<(), String> {
        self.shots.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
        let mut problems = Vec::new();
        for (index, shot) in self.shots.iter().enumerate() {
            problems.extend(shot.errors());
            if index > 0 {
                let previous = &self.shots[index - 1];
                if shot.start < previous.end - 1.0e-9 {
                    problems.push(format!(
                        "{} overlaps {} ({:.3} < {:.3})",
                        shot.name, previous.name, shot.start, previous.end
                    ));
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }

    /// Timeline length: the latest shot end.
    pub fn duration(&self) -> f64 { self.shots.iter().map(|shot| shot.end).fold(0.0, f64::max) }


    /// Index of the shot that owns `time`, if any.
    pub fn shot_at(&self, time: f64) -> Option<usize> {
        self.shots.iter().position(|shot| shot.contains(time))
    }

    /// Composed camera at a time: the owning shot, or the nearest shot clamped
    /// when the playhead sits past the last cut.
    pub fn playhead(&self, time: f64) -> Option<CameraState> {
        if let Some(index) = self.shot_at(time) {
            return self.shots[index].camera_at(time);
        }
        let last = self.shots.last()?;
        if time >= last.end {
            return last.camera_at(last.end);
        }
        let first = self.shots.first()?;
        first.camera_at(first.start)
    }

    /// Cross-fade between the shots at two local times. Weight 0 is `a`, 1 is `b`.
    pub fn crossfade(&self, a: usize, time_a: f64, b: usize, time_b: f64, weight: f64) -> Option<CameraState> {
        let cam_a = self.shots.get(a)?.camera_at(time_a)?;
        let cam_b = self.shots.get(b)?.camera_at(time_b)?;
        Some(CameraState::blend(cam_a, cam_b, weight))
    }

    /// All shots, sorted, as `(name, start, end)` for the timeline view.
    pub fn summary(&self) -> Vec<(&str, f64, f64)> {
        self.shots
            .iter()
            .map(|shot| (shot.name.as_str(), shot.start, shot.end))
            .collect()
    }
}

/// A two-shot demo track used by the feature check and the tests.
pub fn demo_sequencer() -> Sequencer {
    let mut seq = Sequencer::new();
    let mut wide = Shot::new("wide", 0.0, 4.0);
    wide.camera.push(CameraKey::new(0.0, Vec3::new(0.0, 2.0, -6.0), Vec3::ZERO, 60.0));
    wide.camera.push(
        CameraKey::new(4.0, Vec3::new(6.0, 2.0, -6.0), Vec3::new(6.0, 0.0, 0.0), 60.0)
            .with_easing(Easing::Smooth),
    );
    wide.actors.push(ActorTrack::new(
        "hero",
        vec![
            CameraKey::new(0.0, Vec3::ZERO, Vec3::new(0.0, 0.0, 1.0), 50.0),
            CameraKey::new(4.0, Vec3::new(3.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 50.0),
        ],
    ));

    let mut close = Shot::new("close", 4.0, 9.0);
    close.camera.push(CameraKey::new(0.0, Vec3::new(6.0, 2.0, -6.0), Vec3::new(6.0, 0.0, 0.0), 50.0));
    close.camera.push(CameraKey::new(5.0, Vec3::new(6.0, 1.0, -2.0), Vec3::new(6.0, 1.0, 0.0), 35.0));

    seq.push(wide);
    seq.push(close);
    seq
}

pub struct SequencerFeature;

impl Feature for SequencerFeature {
    fn key(&self) -> &'static str { "studio.p3.sequencer" }
    fn name(&self) -> &'static str { "Cinematic sequencer" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["Sequencer::validate", "Sequencer::playhead", "Sequencer::crossfade", "Shot::camera_at"]
    }
    fn run(&self, c: &mut Checks) {
        let mut seq = demo_sequencer();
        let sorted = seq.validate();
        c.ok("demo sequence validates", sorted.is_ok());
        c.close("duration is last end", seq.duration(), 9.0, 1.0e-12);
        c.eq_usize("two shots", seq.shots.len(), 2);
        c.eq_str("first shot name", seq.shots[0].name.as_str(), "wide");

        // Keyframe times return the key value exactly.
        let start = seq.shots[0].camera_at(0.0).unwrap();
        c.close("key at zero x", start.position.x, 0.0, 1.0e-12);
        c.close("key at zero fov", start.fov, 60.0, 1.0e-12);
        let end = seq.shots[0].camera_at(4.0).unwrap();
        c.close("key at end x", end.position.x, 6.0, 1.0e-12);
        c.close("key at end target", end.target.x, 6.0, 1.0e-12);

        // Halfway through a linear span is the midpoint.
        let mid = seq.shots[1].camera_at(6.5).unwrap();
        c.close("halfway position", mid.position.y, 1.5, 1.0e-12);
        c.close("halfway fov", mid.fov, 42.5, 1.0e-12);

        // Blending: 0 and 1 select endpoints, 0.5 is the midpoint.
        let a = seq.shots[0].camera_at(4.0).unwrap();
        let b = seq.shots[1].camera_at(4.0).unwrap();
        let only_a = seq.crossfade(0, 4.0, 1, 4.0, 0.0).unwrap();
        let only_b = seq.crossfade(0, 4.0, 1, 4.0, 1.0).unwrap();
        let half = seq.crossfade(0, 4.0, 1, 4.0, 0.5).unwrap();
        c.close("weight zero picks a", only_a.fov, a.fov, 1.0e-12);
        c.close("weight one picks b", only_b.fov, b.fov, 1.0e-12);
        c.close("weight half averages fov", half.fov, (a.fov + b.fov) * 0.5, 1.0e-12);

        // Overlap is rejected, and touching ranges are not an overlap.
        let mut overlapping = demo_sequencer();
        overlapping.push(Shot::new("dupe", 2.0, 5.0));
        c.ok("overlap rejected", overlapping.validate().is_err());
        let mut touching = Sequencer::new();
        touching.push(Shot::new("one", 0.0, 3.0));
        touching.push(Shot::new("two", 3.0, 6.0));
        c.ok("touching shots allowed", touching.validate().is_ok());
        c.close("touching duration", touching.duration(), 6.0, 1.0e-12);

        // An empty shot and a key outside the range are both errors.
        let empty = Shot::new("empty", 2.0, 2.0);
        c.ok("empty shot rejected", !empty.errors().is_empty());
        let mut stray = Shot::new("stray", 0.0, 2.0);
        stray.camera.push(CameraKey::new(5.0, Vec3::ZERO, Vec3::ZERO, 60.0));
        c.ok("stray key rejected", !stray.errors().is_empty());

        // Playhead picks the owning shot and the actor track follows it.
        c.eq_usize("playhead at 1 is wide", seq.shot_at(1.0).unwrap(), 0);
        c.eq_usize("playhead at 5 is close", seq.shot_at(5.0).unwrap(), 1);
        let hero = seq.shots[0].actor_at("hero", 2.0).unwrap();
        c.close("actor track midpoint", hero.position.x, 1.5, 1.0e-12);
        c.ok("unknown actor has no track", seq.shots[0].actor_at("nobody", 1.0).is_none());

        // Easing keeps endpoints and bends the middle.
        c.close("smooth endpoints", Easing::Smooth.apply(1.0), 1.0, 1.0e-12);
        c.close("ease in is slower early", Easing::EaseIn.apply(0.25), 0.0625, 1.0e-12);
        c.ok("easing bends the middle", Easing::Smooth.apply(0.25) < 0.25);

        // Past the end the last shot clamps rather than disappearing.
        let past = seq.playhead(20.0).unwrap();
        c.close("clamped past end", past.position.y, 1.0, 1.0e-12);
        c.eq_usize("summary covers all shots", seq.summary().len(), 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        SequencerFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn shots_do_not_overlap_after_validation() {
        let mut seq = demo_sequencer();
        assert!(seq.validate().is_ok());
        for pair in seq.shots.windows(2) {
            assert!(pair[1].start >= pair[0].end - 1.0e-9);
        }
        seq.push(Shot::new("bad", 1.0, 3.0));
        assert!(seq.validate().is_err());
        assert!(seq.validate().unwrap_err().contains("overlaps"));
    }

    #[test]
    fn keyframe_sample_and_blend_endpoints() {
        let mut seq = demo_sequencer();
        seq.validate().unwrap();
        let key = seq.shots[0].camera[1];
        let at_key = seq.shots[0].camera_at(4.0).unwrap();
        assert_eq!(at_key.position.x, key.position.x);
        assert_eq!(at_key.fov, key.fov);

        let a = seq.shots[0].camera_at(2.0).unwrap();
        let b = seq.shots[1].camera_at(6.0).unwrap();
        assert_eq!(CameraState::blend(a, b, 0.0).fov, a.fov);
        assert_eq!(CameraState::blend(a, b, 1.0).fov, b.fov);
        let half = CameraState::blend(a, b, 0.5);
        assert!((half.fov - (a.fov + b.fov) / 2.0).abs() < 1.0e-12);
    }

    #[test]
    fn duration_is_max_end_and_empty_shots_fail() {
        let mut seq = Sequencer::new();
        seq.push(Shot::new("a", 0.0, 2.5));
        seq.push(Shot::new("b", 2.5, 7.5));
        assert!(seq.validate().is_ok());
        assert!((seq.duration() - 7.5).abs() < 1.0e-12);
        let mut bad = Sequencer::new();
        bad.push(Shot::new("zero", 1.0, 1.0));
        assert!(bad.validate().is_err());
    }
}
