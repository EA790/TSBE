//! 3D audio mixing, ported from `games/three/spatialAudio.ts`.
//!
//! Turns a world position into a mix instruction: distance attenuation,
//! equal-power stereo panning from the listener's right vector, occlusion that
//! muffles rather than silences, and a Doppler pitch ratio. The host applies the
//! numbers to its audio backend.

use crate::math3d::{dot3, normalize3};
use tsbe_core::clamp;
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

#[derive(Clone, Copy, Debug)]
pub struct Listener {
    pub position: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    /// World units per second, for Doppler.
    pub velocity: Vec3,
}

impl Default for Listener {
    fn default() -> Self {
        Listener {
            position: Vec3::ZERO,
            forward: Vec3::new(0.0, 0.0, -1.0),
            up: Vec3::new(0.0, 1.0, 0.0),
            velocity: Vec3::ZERO,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Emitter {
    pub position: Vec3,
    pub gain: f64,
    /// Distance at which gain has not yet fallen.
    pub ref_distance: f64,
    /// Silence beyond this distance.
    pub max_distance: f64,
    pub velocity: Vec3,
    /// 0 = clear line of sight, 1 = fully behind a wall.
    pub occlusion: f64,
}

impl Default for Emitter {
    fn default() -> Self {
        Emitter {
            position: Vec3::new(0.0, 0.0, -10.0),
            gain: 1.0,
            ref_distance: 20.0,
            max_distance: 100.0,
            velocity: Vec3::ZERO,
            occlusion: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mix {
    pub id: String,
    pub volume: f64,
    pub pan: f64,
    pub left: f64,
    pub right: f64,
    /// 0 = bright, 1 = muffled; drives a low-pass filter.
    pub muffle: f64,
    /// Playback rate ratio, 1 = no shift.
    pub pitch: f64,
    pub audible: bool,
}

/// Inverse-distance attenuation, normalised so a listener inside `ref_distance`
/// hears full gain and the emitter fades to zero at `max_distance`.
pub fn attenuation(distance: f64, ref_distance: f64, max_distance: f64) -> f64 {
    let reference = ref_distance.max(1e-3);
    if distance >= max_distance {
        return 0.0;
    }
    let raw = reference / (reference + (distance - reference).max(0.0));
    let fade = 1.0 - clamp01((distance - reference) / (max_distance - reference).max(1e-3));
    clamp01(raw * fade)
}

/// Equal-power pan gains from -1 (left) to 1 (right).
pub fn pan_gains(pan: f64) -> (f64, f64) {
    let p = clamp(pan, -1.0, 1.0);
    let angle = ((p + 1.0) / 2.0) * (std::f64::consts::PI / 2.0);
    (angle.cos(), angle.sin())
}

#[derive(Clone, Debug)]
pub struct SpatialAudio {
    pub listener: Listener,
}

impl Default for SpatialAudio {
    fn default() -> Self {
        SpatialAudio { listener: Listener::default() }
    }
}

impl SpatialAudio {
    pub fn new() -> Self {
        SpatialAudio::default()
    }

    /// The listener's right axis, derived from forward and up.
    pub fn right(&self) -> Vec3 {
        let f = normalize3(self.listener.forward);
        let u = normalize3(self.listener.up);
        normalize3(Vec3::new(
            f.y * u.z - f.z * u.y,
            f.z * u.x - f.x * u.z,
            f.x * u.y - f.y * u.x,
        ))
    }

    pub fn mix(&self, id: &str, emitter: &Emitter) -> Mix {
        let to_source = emitter.position.sub(self.listener.position);
        let distance = to_source.length();
        let falloff = attenuation(distance, emitter.ref_distance, emitter.max_distance);
        let occlusion = clamp01(emitter.occlusion);
        let volume = clamp01(emitter.gain) * falloff * (1.0 - occlusion * 0.65);
        let audible = volume > 1e-4 && falloff > 0.0;

        let mut pan = 0.0;
        if distance > 1e-6 {
            let dir = Vec3::new(
                to_source.x / distance,
                to_source.y / distance,
                to_source.z / distance,
            );
            pan = clamp(dot3(dir, self.right()), -1.0, 1.0);
        }
        let (gain_left, gain_right) = pan_gains(pan);

        // Doppler: positive radial velocity means moving toward the listener.
        let radial = if distance > 1e-6 {
            ((self.listener.velocity.x - emitter.velocity.x) * to_source.x
                + (self.listener.velocity.y - emitter.velocity.y) * to_source.y
                + (self.listener.velocity.z - emitter.velocity.z) * to_source.z)
                / distance
        } else {
            0.0
        };
        let pitch = clamp(1.0 + radial / 340.0, 0.5, 2.0);

        Mix {
            id: id.to_string(),
            volume,
            pan,
            left: volume * gain_left,
            right: volume * gain_right,
            muffle: occlusion,
            pitch: (pitch * 1000.0).round() / 1000.0,
            audible,
        }
    }

    /// All audible emitters, loudest first, for voice budgeting.
    pub fn audible(&self, emitters: &[(String, Emitter)], max_voices: usize) -> Vec<Mix> {
        let mut mixes: Vec<Mix> = emitters
            .iter()
            .map(|(id, emitter)| self.mix(id, emitter))
            .filter(|m| m.audible)
            .collect();
        mixes.sort_by(|a, b| b.volume.partial_cmp(&a.volume).unwrap_or(std::cmp::Ordering::Equal));
        mixes.truncate(max_voices);
        mixes
    }

    /// Moves the listener and keeps the basis orthonormal.
    pub fn place(&mut self, position: Vec3, yaw: f64) {
        self.listener.position = position;
        self.listener.forward = Vec3::new(yaw.sin(), 0.0, -yaw.cos());
    }
}

fn emitter(over: impl FnOnce(&mut Emitter)) -> Emitter {
    let mut base = Emitter::default();
    over(&mut base);
    base
}

pub struct SpatialAudioFeature;

impl Feature for SpatialAudioFeature {
    fn key(&self) -> &'static str {
        "spatial-audio"
    }
    fn name(&self) -> &'static str {
        "3D audio (spatial)"
    }
    fn id(&self) -> u32 {
        52
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["SpatialAudio.mix", "audible", "place", "attenuation", "panGains"]
    }

    fn run(&self, c: &mut Checks) {
        let mut audio = SpatialAudio::new();
        audio.listener = Listener::default();

        c.close("no attenuation at the source", attenuation(0.0, 1.0, 100.0), 1.0, 1e-9);
        c.ok("distance attenuates", attenuation(10.0, 1.0, 100.0) < 1.0);
        c.ok(
            "further is quieter",
            attenuation(10.0, 1.0, 100.0) > attenuation(40.0, 1.0, 100.0),
        );
        c.close("silence at max distance", attenuation(100.0, 1.0, 100.0), 0.0, 1e-9);
        c.close("silent beyond max distance", attenuation(500.0, 1.0, 100.0), 0.0, 1e-9);

        let straight = audio.mix("src", &emitter(|_| {}));
        c.ok("a nearby source is loud", straight.volume > 0.9);
        c.close("a source dead ahead is centred", straight.pan, 0.0, 1e-9);
        c.close("centre pan is equal power", straight.left, straight.right, 1e-9);

        let right = audio.mix("src", &emitter(|e| e.position = Vec3::new(10.0, 0.0, 0.0)));
        c.ok("a source to the right pans right", right.pan > 0.9);
        c.ok("right channel is louder", right.right > right.left);

        let behind = audio.mix("src", &emitter(|e| e.position = Vec3::new(0.0, 0.0, 10.0)));
        c.close("a source directly behind is centred", behind.pan, 0.0, 1e-9);
        c.ok("behind still audible", behind.volume > 0.0);

        let far = audio.mix("src", &emitter(|e| e.position = Vec3::new(0.0, 0.0, -60.0)));
        c.ok("distance lowers volume", far.volume < straight.volume);
        c.ok("still audible at range", far.audible);

        let gone = audio.mix("src", &emitter(|e| e.position = Vec3::new(0.0, 0.0, -300.0)));
        c.ok("beyond max distance is silent", !gone.audible);
        c.close("silent volume is zero", gone.volume, 0.0, 0.0);

        let walled = audio.mix("src", &emitter(|e| e.occlusion = 1.0));
        c.ok("occlusion lowers volume", walled.volume < straight.volume);
        c.close("occlusion muffles the sound", walled.muffle, 1.0, 1e-9);
        c.ok("a wall does not silence completely", walled.audible);

        let approaching = audio.mix(
            "src",
            &emitter(|e| {
                e.position = Vec3::new(0.0, 0.0, -10.0);
                e.velocity = Vec3::new(0.0, 0.0, 50.0);
            }),
        );
        c.ok("approach raises pitch", approaching.pitch > 1.0);
        let leaving = audio.mix(
            "src",
            &emitter(|e| {
                e.position = Vec3::new(0.0, 0.0, -10.0);
                e.velocity = Vec3::new(0.0, 0.0, -50.0);
            }),
        );
        c.ok("departure lowers pitch", leaving.pitch < 1.0);
        c.ok("pitch is clamped", leaving.pitch >= 0.5 && leaving.pitch <= 2.0);

        // Rotation changes the pan axis.
        audio.place(Vec3::ZERO, std::f64::consts::PI / 2.0);
        let turned = audio.mix("src", &emitter(|e| e.position = Vec3::new(10.0, 0.0, 0.0)));
        c.ok("a source to the old right is now ahead", turned.pan.abs() < 0.2);

        // Voice budget keeps the loudest sources.
        let many: Vec<(String, Emitter)> = (0..6)
            .map(|i| {
                (
                    format!("e{i}"),
                    emitter(|e| e.position = Vec3::new(0.0, 0.0, -2.0 - i as f64 * 5.0)),
                )
            })
            .collect();
        let budgeted = audio.audible(&many, 3);
        c.eq_usize("voice budget is enforced", budgeted.len(), 3);
        c.eq_str("loudest source is kept first", &budgeted[0].id, "e0");
        c.close("hard left has unity left gain", pan_gains(-1.0).0, 1.0, 1e-9);
        c.close("hard right has unity right gain", pan_gains(1.0).1, 1.0, 1e-9);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::SpatialAudioFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
