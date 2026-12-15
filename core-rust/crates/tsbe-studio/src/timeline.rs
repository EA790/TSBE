//! timeline — keyframe tracks, cubic Hermite interpolation and event markers.
//!
//! A clip is a set of tracks plus event markers on one shared clock. Tracks
//! interpolate with step, linear or cubic Hermite tangents. Playback wraps or
//! ping-pongs, and events fire exactly once when the playhead crosses them
//! moving forward; scrubbing backwards deliberately does not re-fire, because a
//! sound effect that repeats on every reversed frame is a bug, not a feature.
//!
//! Simplified: one scalar channel per track (rotation is stored as a component,
//! not slerped), no animation layers or blending, no root motion, and no
//! compression. Tangents are authored values, not auto-computed Catmull-Rom.
//! Those gaps are Designed rows in the catalog.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interp {
    Step,
    Linear,
    Cubic,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub time: f32,
    pub value: f32,
    /// Outgoing tangent (slope at this key), used by cubic.
    pub tangent: f32,
}

impl Key {
    pub fn new(time: f32, value: f32) -> Key {
        Key { time, value, tangent: 0.0 }
    }

    pub fn with_tangent(mut self, tangent: f32) -> Key {
        self.tangent = tangent;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub name: String,
    pub keys: Vec<Key>,
    pub interp: Interp,
}

impl Track {
    pub fn new(name: &str, interp: Interp, mut keys: Vec<Key>) -> Track {
        keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        Track { name: name.to_string(), keys, interp }
    }

    pub fn duration(&self) -> f32 {
        self.keys.last().map(|k| k.time).unwrap_or(0.0)
    }

    /// Value at time `t`. Before the first key and after the last key the track
    /// holds, which is the behaviour a looping clip needs at the seam.
    pub fn eval(&self, t: f32) -> f32 {
        match self.keys.len() {
            0 => 0.0,
            1 => self.keys[0].value,
            _ => {
                if t <= self.keys[0].time {
                    return self.keys[0].value;
                }
                let last = self.keys.len() - 1;
                if t >= self.keys[last].time {
                    return self.keys[last].value;
                }
                let i = match self
                    .keys
                    .binary_search_by(|k| k.time.partial_cmp(&t).unwrap_or(std::cmp::Ordering::Equal))
                {
                    Ok(exact) => return self.keys[exact].value,
                    Err(next) => next - 1,
                };
                let a = &self.keys[i];
                let b = &self.keys[i + 1];
                let span = b.time - a.time;
                if span <= 1e-9 {
                    return b.value;
                }
                let s = (t - a.time) / span;
                match self.interp {
                    Interp::Step => a.value,
                    Interp::Linear => a.value + (b.value - a.value) * s,
                    Interp::Cubic => {
                        // Hermite bases with tangents scaled by the segment
                        // length, which is what makes the result frame-rate
                        // independent.
                        let s2 = s * s;
                        let s3 = s2 * s;
                        let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
                        let h10 = s3 - 2.0 * s2 + s;
                        let h01 = -2.0 * s3 + 3.0 * s2;
                        let h11 = s3 - s2;
                        h00 * a.value
                            + h10 * span * a.tangent
                            + h01 * b.value
                            + h11 * span * b.tangent
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub time: f32,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    pub tracks: Vec<Track>,
    pub events: Vec<Event>,
    pub looping: bool,
    pub ping_pong: bool,
}

impl Clip {
    pub fn new(name: &str) -> Clip {
        Clip {
            name: name.to_string(),
            tracks: Vec::new(),
            events: Vec::new(),
            looping: true,
            ping_pong: false,
        }
    }

    pub fn duration(&self) -> f32 {
        let track_end = self.tracks.iter().map(Track::duration).fold(0.0, f32::max);
        let event_end = self.events.iter().map(|e| e.time).fold(0.0, f32::max);
        track_end.max(event_end)
    }

    pub fn track(&self, name: &str) -> Option<&Track> {
        self.tracks.iter().find(|t| t.name == name)
    }

    /// Events in `(from, to]`, sorted by time. A zero-length step fires nothing.
    pub fn events_between(&self, from: f32, to: f32) -> Vec<&Event> {
        if to <= from {
            return Vec::new();
        }
        let mut hits: Vec<&Event> = self
            .events
            .iter()
            .filter(|e| e.time > from && e.time <= to)
            .collect();
        hits.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
        hits
    }
}

/// Playhead with wrap/ping-pong and edge-triggered events.
#[derive(Clone, Debug)]
pub struct Player {
    pub clip: Clip,
    pub time: f32,
    /// +1 forward, -1 backward.
    pub direction: f32,
    /// Events already fired on this lap, so a scrub back and forth does not
    /// machine-gun a sound effect.
    pub fired: Vec<bool>,
}

impl Player {
    pub fn new(clip: Clip) -> Player {
        let fired = vec![false; clip.events.len()];
        Player { clip, time: 0.0, direction: 1.0, fired }
    }

    /// Advance by `dt` (negative allowed) and return the names of events that
    /// fired. Firing happens only while moving forward.
    pub fn advance(&mut self, dt: f32) -> Vec<String> {
        let duration = self.clip.duration();
        let mut fired_now = Vec::new();
        if duration <= 0.0 {
            self.time = 0.0;
            return fired_now;
        }

        let mut t = self.time + dt;
        // Wrap or bounce, firing events along the way.
        let mut guard = 0;
        loop {
            guard += 1;
            if guard > 64 {
                break;
            }
            if t > duration {
                if self.clip.ping_pong {
                    t = 2.0 * duration - t;
                    self.direction = -1.0;
                    // Events in the traversed span fire once.
                    if dt > 0.0 {
                        for name in self.event_names(self.time, duration) {
                             self.mark(&name, &mut fired_now);
                        }
                    }
                } else if self.clip.looping {
                    if dt > 0.0 {
                        for name in self.event_names(self.time, duration) {
                             self.mark(&name, &mut fired_now);
                        }
                        for name in self.event_names(0.0, t - duration) {
                             self.mark(&name, &mut fired_now);
                        }
                        self.fired.iter_mut().for_each(|f| *f = false);
                    }
                    t -= duration;
                } else {
                    if dt > 0.0 {
                        for name in self.event_names(self.time, duration) {
                             self.mark(&name, &mut fired_now);
                        }
                    }
                    t = duration;
                }
            } else if t < 0.0 {
                if self.clip.ping_pong {
                    t = -t;
                    self.direction = 1.0;
                } else if self.clip.looping {
                    t += duration;
                } else {
                    t = 0.0;
                }
            } else {
                if dt > 0.0 {
                    for name in self.event_names(self.time, t) {
                         self.mark(&name, &mut fired_now);
                    }
                }
                break;
            }
        }
        self.time = t.clamp(0.0, duration);
        fired_now
    }

    /// Event names in a span, cloned so the caller can take `&mut self`.
    fn event_names(&self, from: f32, to: f32) -> Vec<String> {
        self.clip
            .events_between(from, to)
            .into_iter()
            .map(|e| e.name.clone())
            .collect()
    }

    fn mark(&mut self, name: &str, out: &mut Vec<String>) {
        if let Some(i) = self.clip.events.iter().position(|e| e.name == name) {
            if self.fired[i] {
                return;
            }
            self.fired[i] = true;
        }
        if !out.iter().any(|n| n == name) {
            out.push(name.to_string());
        }
    }

    /// Sample every track at the playhead.
    pub fn sample(&self) -> Vec<(String, f32)> {
        self.clip
            .tracks
            .iter()
            .map(|t| (t.name.clone(), t.eval(self.time)))
            .collect()
    }
}

pub struct TimelineFeature;

impl Feature for TimelineFeature {
    fn key(&self) -> &'static str {
        "studio.p2.timeline"
    }
    fn name(&self) -> &'static str {
        "Animation timeline"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Track::eval", "Clip::events_between", "Player::advance"]
    }
    fn run(&self, c: &mut Checks) {
        // Linear interpolation is exact at the ends and the midpoint.
        let linear = Track::new(
            "x",
            Interp::Linear,
            vec![Key::new(0.0, 0.0), Key::new(2.0, 10.0)],
        );
        c.close("linear at start", linear.eval(0.0) as f64, 0.0, 1e-6);
        c.close("linear at end", linear.eval(2.0) as f64, 10.0, 1e-6);
        c.close("linear midpoint", linear.eval(1.0) as f64, 5.0, 1e-6);
        c.close("holds after end", linear.eval(9.0) as f64, 10.0, 1e-6);

        // Step holds the left key until the next.
        let step = Track::new("s", Interp::Step, vec![Key::new(0.0, 1.0), Key::new(1.0, 4.0)]);
        c.close("step holds", step.eval(0.99) as f64, 1.0, 1e-6);
        c.close("step flips", step.eval(1.0) as f64, 4.0, 1e-6);

        // Hermite matches endpoints and honours a zero tangent as flat.
        let cubic = Track::new(
            "c",
            Interp::Cubic,
            vec![Key::new(0.0, 0.0).with_tangent(0.0), Key::new(1.0, 1.0).with_tangent(0.0)],
        );
        c.close("hermite start", cubic.eval(0.0) as f64, 0.0, 1e-6);
        c.close("hermite end", cubic.eval(1.0) as f64, 1.0, 1e-6);
        c.close("hermite midpoint", cubic.eval(0.5) as f64, 0.5, 1e-6);
        // With a positive outgoing tangent the curve rises early (ease out).
        let eager = Track::new(
            "e",
            Interp::Cubic,
            vec![Key::new(0.0, 0.0).with_tangent(2.0), Key::new(1.0, 1.0).with_tangent(0.0)],
        );
        c.ok("tangent changes the shape", eager.eval(0.25) > cubic.eval(0.25));

        // Keys are sorted on construction even if given out of order.
        let unsorted = Track::new(
            "u",
            Interp::Linear,
            vec![Key::new(2.0, 2.0), Key::new(0.0, 0.0)],
        );
        c.close("sorted keys", unsorted.eval(1.0) as f64, 1.0, 1e-6);

        // Events fire between, exclusive at the start.
        let mut clip = Clip::new("walk");
        clip.tracks.push(linear);
        clip.events.push(Event { time: 0.5, name: "footstep_l".into() });
        clip.events.push(Event { time: 1.5, name: "footstep_r".into() });
        c.eq_usize("duration from tracks", (clip.duration() * 10.0) as usize, 20);
        c.eq_usize("events in span", clip.events_between(0.0, 1.0).len(), 1);
        c.eq_usize("exclusive start", clip.events_between(0.5, 0.9).len(), 0);
        c.eq_usize("inclusive end", clip.events_between(0.4, 0.5).len(), 1);
        c.eq_usize("reverse span silent", clip.events_between(1.0, 0.0).len(), 0);

        // Player fires once while crossing forward.
        let mut player = Player::new(clip.clone());
        let first = player.advance(0.6);
        c.eq_usize("one event on first step", first.len(), 1);
        c.eq_str("left foot", &first[0], "footstep_l");
        let again = player.advance(0.01);
        c.ok("does not re-fire", again.is_empty());

        // Reverse playback does not fire.
        let mut back = Player::new(clip.clone());
        back.time = 1.2;
        back.fired[0] = true;
        let reversed = back.advance(-0.5);
        c.ok("reverse fires nothing", reversed.is_empty());

        // Looping wraps the time and resets the fired set for the next lap.
        let mut looping = Player::new(clip.clone());
        looping.advance(2.5);
        c.ok("looped back inside", looping.time < 2.0);

        // Ping-pong reverses direction at the end.
        let mut ping = Player::new(clip.clone());
        ping.clip.ping_pong = true;
        ping.advance(2.5);
        c.ok("ping pong reverses", ping.direction < 0.0);
        c.ok("ping pong in range", ping.time >= 0.0 && ping.time <= 2.0);

        // Clamping without looping or bouncing.
        let mut once = Player::new(clip);
        once.clip.looping = false;
        once.advance(10.0);
        c.close("clamped at end", once.time as f64, 2.0, 1e-5);

        // Sample returns every track.
        c.eq_usize("sample count", once.sample().len(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        TimelineFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn single_key_track_is_constant() {
        let track = Track::new("k", Interp::Cubic, vec![Key::new(5.0, 3.0)]);
        assert_eq!(track.eval(0.0), 3.0);
        assert_eq!(track.eval(99.0), 3.0);
    }

    #[test]
    fn empty_track_is_zero() {
        let track = Track::new("e", Interp::Linear, vec![]);
        assert_eq!(track.eval(1.0), 0.0);
    }

    #[test]
    fn many_small_steps_equal_one_big_step_for_linear() {
        let clip = {
            let mut c = Clip::new("c");
            c.tracks.push(Track::new("x", Interp::Linear, vec![Key::new(0.0, 0.0), Key::new(4.0, 8.0)]));
            c.looping = false;
            c
        };
        let mut a = Player::new(clip.clone());
        a.advance(2.0);
        let mut b = Player::new(clip);
        for _ in 0..20 {
            b.advance(0.1);
        }
        assert!((a.time - b.time).abs() < 1e-3);
    }
}
