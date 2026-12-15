//! face — FACS action units, blendshapes, visemes, correctives and blinking.
//!
//! The face is driven by action units (AUs), the small set of muscle motions
//! FACS names. Each AU is a weight in [0,1]; blendshapes are linear combinations
//! of AUs, and a corrective shape switches on when two AUs combine past a
//! threshold (a smile plus raised brows needs a different cheek shape than
//! either alone). Speech is driven by visemes blended by coarticulation, and a
//! blink is a fixed time curve.
//!
//! Simplified: this is a weight blender, not a solver. There is no wrinkle map,
//! no eyeball gaze physics and no lip-sync from audio — a caller supplies
//! phonemes from whatever parser it uses. Weights clamp at 1 because two AUs
//! summing past full deformation is the classic "face explodes" bug.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

pub type AuMap = BTreeMap<&'static str, f64>;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct FacePose {
    pub aus: AuMap,
}

impl FacePose {
    pub fn new() -> FacePose {
        FacePose { aus: BTreeMap::new() }
    }

    /// Set one AU, clamped to [0,1]. Negative weights are meaningless and a
    /// mirrored AU exists for the other direction.
    pub fn set(&mut self, au: &'static str, weight: f64) {
        self.aus.insert(au, weight.clamp(0.0, 1.0));
    }

    pub fn with(mut self, au: &'static str, weight: f64) -> FacePose {
        self.set(au, weight);
        self
    }

    pub fn get(&self, au: &str) -> f64 {
        self.aus.get(au).copied().unwrap_or(0.0)
    }

    pub fn is_neutral(&self) -> bool {
        self.aus.values().all(|w| *w <= 1e-9)
    }
}

/// Linear blend of two poses. Missing AUs count as zero, so blending toward a
/// pose that does not mention an AU relaxes it.
pub fn blend(a: &FacePose, b: &FacePose, t: f64) -> FacePose {
    let t = t.clamp(0.0, 1.0);
    let mut out = FacePose::new();
    let keys: Vec<&'static str> = a.aus.keys().chain(b.aus.keys()).copied().collect();
    for key in keys {
        let v = a.get(key) * (1.0 - t) + b.get(key) * t;
        if v > 1e-9 {
            out.set(key, v);
        }
    }
    out
}

/// One blendshape: a weighted sum of AUs.
#[derive(Clone, Debug, PartialEq)]
pub struct Blendshape {
    pub name: String,
    pub contributions: Vec<(&'static str, f64)>,
}

impl Blendshape {
    pub fn new(name: &str, contributions: Vec<(&'static str, f64)>) -> Blendshape {
        Blendshape { name: name.to_string(), contributions }
    }

    pub fn weight(&self, pose: &FacePose) -> f64 {
        self.contributions
            .iter()
            .map(|(au, k)| pose.get(au) * k)
            .sum::<f64>()
            .clamp(0.0, 1.0)
    }
}

/// A corrective shape added when two AUs co-occur above a threshold.
#[derive(Clone, Debug, PartialEq)]
pub struct Corrective {
    pub shape: String,
    pub first: (&'static str, f64),
    pub second: (&'static str, f64),
    pub threshold: f64,
    pub amount: f64,
}

impl Corrective {
    /// Zero below the threshold, ramping linearly to `amount` once both
    /// components pass it. A hard step at the threshold would pop.
    pub fn weight(&self, pose: &FacePose) -> f64 {
        let a = pose.get(self.first.0) * self.first.1;
        let b = pose.get(self.second.0) * self.second.1;
        let both = a.min(b);
        if both <= self.threshold {
            return 0.0;
        }
        let span = (1.0 - self.threshold).max(1e-9);
        (self.amount * (both - self.threshold) / span).clamp(0.0, self.amount)
    }
}

/// Evaluate every blendshape and corrective into a shape-weight map. Shapes
/// that would be zero are omitted, so a renderer only touches live slots.
pub fn evaluate(pose: &FacePose, shapes: &[Blendshape], correctives: &[Corrective]) -> BTreeMap<String, f64> {
    let mut out: BTreeMap<String, f64> = BTreeMap::new();
    for shape in shapes {
        let w = shape.weight(pose);
        if w > 1e-9 {
            *out.entry(shape.name.clone()).or_insert(0.0) += w;
        }
    }
    for corrective in correctives {
        let w = corrective.weight(pose);
        if w > 1e-9 {
            *out.entry(corrective.shape.clone()).or_insert(0.0) += w;
        }
    }
    for w in out.values_mut() {
        *w = w.clamp(0.0, 1.0);
    }
    out
}

/// Viseme for one phoneme class. Weights are the usual mouth shapes: `aa` is a
/// wide jaw, `oo` a round pucker, `mm` a closed lip, `fv` a lip-teeth contact.
pub fn viseme(phoneme: &str) -> FacePose {
    let mut pose = FacePose::new();
    match phoneme {
        "aa" | "a" => {
            pose.set("jaw_open", 0.8);
            pose.set("mouth_wide", 0.5);
        }
        "ee" | "e" | "i" => {
            pose.set("jaw_open", 0.35);
            pose.set("mouth_wide", 0.7);
        }
        "oo" | "o" | "u" => {
            pose.set("jaw_open", 0.3);
            pose.set("mouth_pucker", 0.8);
        }
        "mm" | "m" | "b" | "p" => {
            pose.set("mouth_close", 0.9);
        }
        "fv" | "f" | "v" => {
            pose.set("mouth_close", 0.4);
            pose.set("lip_teeth", 0.7);
        }
        "th" | "t" | "d" | "n" | "l" => {
            pose.set("jaw_open", 0.2);
            pose.set("tongue_tip", 0.6);
        }
        _ => {
            pose.set("mouth_rest", 0.5);
        }
    }
    pose
}

/// Coarticulation: a viseme does not snap, it slides. `t` is progress through
/// the transition window.
pub fn coarticulate(from: &FacePose, to: &FacePose, t: f64) -> FacePose {
    blend(from, to, t)
}

/// Blink curve over one blink of `duration` seconds. Close is fast, open is
/// slower, which is how a real lid moves; `phase` is seconds since the blink
/// started and the result is 0..1 closing weight.
pub fn blink(phase: f64, duration: f64) -> f64 {
    if duration <= 0.0 || phase < 0.0 || phase > duration {
        return 0.0;
    }
    let close = duration * 0.35;
    let hold = duration * 0.1;
    if phase <= close {
        // smoothstep up
        let t = phase / close;
        t * t * (3.0 - 2.0 * t)
    } else if phase <= close + hold {
        1.0
    } else {
        // smoothstep down
        let t = (phase - close - hold) / (duration - close - hold).max(1e-9);
        1.0 - t * t * (3.0 - 2.0 * t)
    }
}

/// A full blink pose for both eyes at `phase`.
pub fn blink_pose(phase: f64, duration: f64) -> FacePose {
    let w = blink(phase, duration);
    FacePose::new().with("eye_close_l", w).with("eye_close_r", w)
}

/// Gaze: yaw and pitch in radians, clamped to a comfortable range, turned into
/// eye rotation weights. Real eyes rotate; this backs a shader that does.
pub fn gaze(yaw: f64, pitch: f64) -> BTreeMap<&'static str, f64> {
    let mut out = BTreeMap::new();
    out.insert("eye_yaw", yaw.clamp(-0.7, 0.7));
    out.insert("eye_pitch", pitch.clamp(-0.5, 0.5));
    out
}

pub struct FaceFeature;

impl Feature for FaceFeature {
    fn key(&self) -> &'static str {
        "studio.p5.face"
    }
    fn name(&self) -> &'static str {
        "Facial rig and visemes"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["FacePose::set", "blend", "evaluate", "viseme", "blink"]
    }
    fn run(&self, c: &mut Checks) {
        // AU weights clamp to [0,1].
        let mut pose = FacePose::new();
        pose.set("jaw_open", 1.7);
        c.close("au clamps high", pose.get("jaw_open"), 1.0, 1e-9);
        pose.set("jaw_open", -0.5);
        c.close("au clamps low", pose.get("jaw_open"), 0.0, 1e-9);
        c.ok("zeroed pose is neutral", pose.is_neutral());
        c.close("missing au is zero", pose.get("smile_l"), 0.0, 1e-9);

        // Blending is linear and hits both endpoints.
        let neutral = FacePose::new();
        let smile = FacePose::new().with("smile_l", 1.0).with("smile_r", 1.0);
        c.close("blend at zero", blend(&neutral, &smile, 0.0).get("smile_l"), 0.0, 1e-9);
        c.close("blend at one", blend(&neutral, &smile, 1.0).get("smile_l"), 1.0, 1e-9);
        c.close("blend at half", blend(&neutral, &smile, 0.5).get("smile_l"), 0.5, 1e-9);
        c.close("blend clamps t", blend(&neutral, &smile, 5.0).get("smile_l"), 1.0, 1e-9);

        // Blendshapes sum their contributions.
        let shapes = vec![
            Blendshape::new("jaw", vec![("jaw_open", 1.0)]),
            Blendshape::new("smile", vec![("smile_l", 0.5), ("smile_r", 0.5)]),
        ];
        let shaped = evaluate(&smile, &shapes, &[]);
        c.close("smile shape", *shaped.get("smile").unwrap(), 1.0, 1e-9);
        c.ok("neutral zero shape omitted", !evaluate(&neutral, &shapes, &[]).contains_key("smile"));
        let half_smile = FacePose::new().with("smile_l", 0.6).with("smile_r", 0.4);
        c.close("asymmetric smile", *evaluate(&half_smile, &shapes, &[]).get("smile").unwrap(), 0.5, 1e-9);

        // Corrective only fires above its threshold and ramps smoothly.
        let corrective = Corrective {
            shape: "cheek_raise".into(),
            first: ("smile_l", 1.0),
            second: ("brow_up", 1.0),
            threshold: 0.5,
            amount: 0.8,
        };
        let low = FacePose::new().with("smile_l", 0.3).with("brow_up", 0.3);
        c.close("below threshold is zero", corrective.weight(&low), 0.0, 1e-9);
        let high = FacePose::new().with("smile_l", 1.0).with("brow_up", 1.0);
        c.close("above threshold is full", corrective.weight(&high), 0.8, 1e-9);
        let mid = FacePose::new().with("smile_l", 0.75).with("brow_up", 1.0);
        c.ok("ramp is between", corrective.weight(&mid) > 0.0 && corrective.weight(&mid) < 0.8);
        let with_corrective = evaluate(&high, &shapes, &[corrective.clone()]);
        c.close("corrective appears", *with_corrective.get("cheek_raise").unwrap(), 0.8, 1e-9);

        // Visemes: each phoneme class moves a different AU.
        let aa = viseme("aa");
        let oo = viseme("oo");
        let mm = viseme("mm");
        c.ok("aa opens the jaw", aa.get("jaw_open") > 0.5);
        c.ok("oo puckers", oo.get("mouth_pucker") > 0.5);
        c.ok("mm closes the mouth", mm.get("mouth_close") > 0.5);
        c.ok("aa and oo differ", aa != oo);
        let between = coarticulate(&aa, &oo, 0.5);
        c.close("coarticulation halfway", between.get("jaw_open"), (aa.get("jaw_open") + oo.get("jaw_open")) * 0.5, 1e-9);
        c.ok("unknown phoneme uses rest", viseme("zz").get("mouth_rest") > 0.0);

        // Blink: closed at the hold, open at both ends, symmetric-ish.
        c.close("blink starts open", blink(0.0, 0.3), 0.0, 1e-9);
        c.close("blink ends open", blink(0.3, 0.3), 0.0, 1e-9);
        c.close("blink peak closed", blink(0.12, 0.3), 1.0, 1e-9);
        c.ok("blink closes fast", blink(0.05, 0.3) > blink(0.25, 0.3));
        c.ok("blink outside range is open", blink(-1.0, 0.3) == 0.0 && blink(9.0, 0.3) == 0.0);
        c.close("blink pose closes both eyes", blink_pose(0.12, 0.3).get("eye_close_l"), 1.0, 1e-9);

        // Gaze clamps.
        let g = gaze(2.0, -3.0);
        c.close("yaw clamps", *g.get("eye_yaw").unwrap(), 0.7, 1e-9);
        c.close("pitch clamps", *g.get("eye_pitch").unwrap(), -0.5, 1e-9);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        FaceFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn blink_is_continuous_across_the_pieces() {
        let duration = 0.3;
        let samples: Vec<f64> = (0..=300).map(|i| blink(i as f64 * duration / 300.0, duration)).collect();
        for w in samples.windows(2) {
            // No jump larger than the smoothstep slope allows.
            assert!((w[1] - w[0]).abs() < 0.08, "{:?}", w);
        }
        assert!(samples.iter().cloned().fold(0.0, f64::max) > 0.99);
    }

    #[test]
    fn blend_missing_au_relaxes_toward_zero() {
        let a = FacePose::new().with("jaw_open", 1.0);
        let b = FacePose::new();
        assert!((blend(&a, &b, 0.5).get("jaw_open") - 0.5).abs() < 1e-9);
    }

    #[test]
    fn evaluate_clamps_summed_shapes() {
        let pose = FacePose::new().with("smile_l", 1.0).with("smile_r", 1.0);
        let shapes = vec![
            Blendshape::new("smile", vec![("smile_l", 1.0), ("smile_r", 1.0)]),
            Blendshape::new("smile", vec![("smile_l", 1.0)]),
        ];
        let out = evaluate(&pose, &shapes, &[]);
        assert!((out["smile"] - 1.0).abs() < 1e-9);
    }
}
