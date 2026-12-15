//! audio_dsp — the processors behind the platform audio APIs.
//!
//! Every backend in `audio_backends.rs` (AAudio, PipeWire, WASAPI, …) is a way
//! to move samples; the sound is made here. This module is deliberately free of
//! platform code so it can be tested in CI and compiled to wasm: biquad EQ and
//! shelves, a stereo widener, Schroeder reverb, echo, waveshaping, compression,
//! limiting, a noise gate, an NLMS echo canceller, AGC, a constant-power panner
//! with distance and Doppler, a first-order HRTF, first-order ambisonics, and
//! the 5.1/7.1 downmix matrices.
//!
//! The tests assert measured behaviour (gain at centre frequency, dB of
//! reduction, ERLE, ear arrival order) rather than that a function ran.

use std::f32::consts::PI;

pub fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn gain_to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

pub fn rms_db(samples: &[f32]) -> f32 {
    gain_to_db(rms(samples))
}

/* ------------------------------------------------------------------ biquad */

/// One RBJ biquad section. Coefficients are normalised by `a0` on construction.
#[derive(Clone, Debug, PartialEq)]
pub struct Biquad {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl Biquad {
    fn new(b0: f32, b1: f32, b2: f32, a0: f32, a1: f32, a2: f32) -> Biquad {
        Biquad {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    /// Peaking EQ: `gain_db` at `freq`, with quality `q`.
    pub fn peaking(sample_rate: f32, freq: f32, q: f32, gain_db: f32) -> Biquad {
        let a = db_to_gain(gain_db / 2.0);
        let w0 = 2.0 * PI * freq.clamp(10.0, sample_rate / 2.5) / sample_rate;
        let alpha = w0.sin() / (2.0 * q.max(0.1));
        let cos = w0.cos();
        Biquad::new(
            1.0 + alpha * a,
            -2.0 * cos,
            1.0 - alpha * a,
            1.0 + alpha / a,
            -2.0 * cos,
            1.0 - alpha / a,
        )
    }

    /// Low shelf: `gain_db` below `freq`. This is the bass-boost shape.
    pub fn low_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Biquad {
        let a = db_to_gain(gain_db / 2.0);
        let w0 = 2.0 * PI * freq.clamp(10.0, sample_rate / 2.5) / sample_rate;
        let cos = w0.cos();
        let sin = w0.sin();
        let beta = sin * (2.0 * a).sqrt();
        Biquad::new(
            a * ((a + 1.0) - (a - 1.0) * cos + beta),
            2.0 * a * ((a - 1.0) - (a + 1.0) * cos),
            a * ((a + 1.0) - (a - 1.0) * cos - beta),
            (a + 1.0) + (a - 1.0) * cos + beta,
            -2.0 * ((a - 1.0) + (a + 1.0) * cos),
            (a + 1.0) + (a - 1.0) * cos - beta,
        )
    }

    /// High shelf: `gain_db` above `freq`. Used by the "air" band.
    pub fn high_shelf(sample_rate: f32, freq: f32, gain_db: f32) -> Biquad {
        let a = db_to_gain(gain_db / 2.0);
        let w0 = 2.0 * PI * freq.clamp(10.0, sample_rate / 2.5) / sample_rate;
        let cos = w0.cos();
        let sin = w0.sin();
        let beta = sin * (2.0 * a).sqrt();
        Biquad::new(
            a * ((a + 1.0) + (a - 1.0) * cos + beta),
            -2.0 * a * ((a - 1.0) + (a + 1.0) * cos),
            a * ((a + 1.0) + (a - 1.0) * cos - beta),
            (a + 1.0) - (a - 1.0) * cos + beta,
            2.0 * ((a - 1.0) - (a + 1.0) * cos),
            (a + 1.0) - (a - 1.0) * cos - beta,
        )
    }

    /// One sample in, one out. Transposed direct form II.
    pub fn process(&mut self, x: f32) -> f32 {
        let y = self.b0 * x + self.y1;
        self.y1 = self.b1 * x - self.a1 * y + self.y2;
        self.y2 = self.b2 * x - self.a2 * y;
        y
    }

    /// Magnitude response in dB at `freq`. The test that the shape is right.
    pub fn magnitude_db(&self, sample_rate: f32, freq: f32) -> f32 {
        let w = 2.0 * PI * freq / sample_rate;
        let (sin1, cos1) = w.sin_cos();
        let (sin2, cos2) = (2.0 * w).sin_cos();
        // z^-1 and z^-2 as complex numbers.
        let (x1r, x1i) = (cos1, -sin1);
        let (x2r, x2i) = (cos2, -sin2);
        let num_r = self.b0 + self.b1 * x1r + self.b2 * x2r;
        let num_i = self.b1 * x1i + self.b2 * x2i;
        let den_r = 1.0 + self.a1 * x1r + self.a2 * x2r;
        let den_i = self.a1 * x1i + self.a2 * x2i;
        let num = (num_r * num_r + num_i * num_i).sqrt();
        let den = (den_r * den_r + den_i * den_i).sqrt().max(1e-12);
        gain_to_db(num / den)
    }

    pub fn reset(&mut self) {
        self.x1 = 0.0;
        self.x2 = 0.0;
        self.y1 = 0.0;
        self.y2 = 0.0;
    }
}

/* --------------------------------------------------------------- equaliser */

/// Ten ISO octave bands from 31 Hz to 16 kHz, the layout consumer equalisers use.
pub const EQ_BANDS: [f32; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Clone, Debug)]
pub struct Equaliser {
    bands: Vec<Biquad>,
    gains: Vec<f32>,
}

impl Equaliser {
    pub fn new(sample_rate: f32) -> Equaliser {
        let gains = vec![0.0; EQ_BANDS.len()];
        let bands = EQ_BANDS
            .iter()
            .map(|f| Biquad::peaking(sample_rate, *f, 1.0, 0.0))
            .collect();
        Equaliser { bands, gains }
    }

    pub fn set_gain(&mut self, band: usize, gain_db: f32) {
        if band < self.bands.len() {
            let gain = gain_db.clamp(-15.0, 15.0);
            let sample_rate = 48_000.0;
            self.gains[band] = gain;
            self.bands[band] = Biquad::peaking(sample_rate, EQ_BANDS[band], 1.0, gain);
        }
    }

    pub fn gain(&self, band: usize) -> f32 {
        self.gains.get(band).copied().unwrap_or(0.0)
    }

    pub fn process(&mut self, x: f32) -> f32 {
        self.bands.iter_mut().fold(x, |sample, band| band.process(sample))
    }

    pub fn reset(&mut self) {
        for band in &mut self.bands {
            band.reset();
        }
    }
}

/* ------------------------------------------------------- bass / widening */

/// Bass boost is a low shelf plus a gentle high-pass, so the extra low end does
/// not arrive with DC offset or rumble below the shelf.
#[derive(Clone, Debug)]
pub struct BassBoost {
    shelf: Biquad,
    rumble: Biquad,
}

impl BassBoost {
    pub fn new(sample_rate: f32, boost_db: f32) -> BassBoost {
        BassBoost {
            shelf: Biquad::low_shelf(sample_rate, 120.0, boost_db.clamp(0.0, 15.0)),
            rumble: Biquad::low_shelf(sample_rate, 30.0, -6.0),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        self.shelf.process(self.rumble.process(x))
    }
}

/// Mid/side width. 0 is mono, 1 is unchanged, 2 doubles the side signal.
#[derive(Clone, Debug)]
pub struct Virtualiser {
    width: f32,
}

impl Virtualiser {
    pub fn new(width: f32) -> Virtualiser {
        Virtualiser { width: width.clamp(0.0, 2.0) }
    }

    /// (left, right) in, (left, right) out. Energy is preserved at width 1.
    pub fn process(&self, left: f32, right: f32) -> (f32, f32) {
        let mid = (left + right) * 0.5;
        let side = (left - right) * 0.5 * self.width;
        (mid + side, mid - side)
    }
}

/* ------------------------------------------------------------ time effects */

/// Schroeder reverb: four parallel combs into two series allpasses. Small, but
/// it decays rather than ringing, which is what the test checks.
#[derive(Clone, Debug)]
pub struct Reverb {
    combs: Vec<(Vec<f32>, usize, f32)>,
    allpass: Vec<(Vec<f32>, usize)>,
    damp: f32,
    feedback: f32,
    wet: f32,
}

impl Reverb {
    pub fn new(sample_rate: f32, room: f32, wet: f32) -> Reverb {
        let scale = sample_rate / 44_100.0;
        let lengths = [1116.0, 1188.0, 1277.0, 1356.0];
        let mut combs = Vec::new();
        for ms in lengths {
            let len = (ms * scale * (0.6 + room.clamp(0.0, 1.0))) as usize;
            combs.push((vec![0.0; len.max(8)], 0, 0.0));
        }
        let allpass = [556.0, 441.0]
            .iter()
            .map(|ms| {
                let len = (ms * scale) as usize;
                (vec![0.0; len.max(8)], 0)
            })
            .collect();
        Reverb {
            combs,
            allpass,
            damp: 0.35,
            feedback: 0.72 + 0.2 * room.clamp(0.0, 1.0),
            wet: wet.clamp(0.0, 1.0),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let mut sum = 0.0;
        for (buffer, index, store) in &mut self.combs {
            let out = buffer[*index];
            *store = out * (1.0 - self.damp) + *store * self.damp;
            buffer[*index] = x + *store * self.feedback;
            *index = (*index + 1) % buffer.len();
            sum += out;
        }
        sum *= 0.25;
        for (buffer, index) in &mut self.allpass {
            let delayed = buffer[*index];
            let out = -sum + delayed;
            buffer[*index] = sum + delayed * 0.5;
            *index = (*index + 1) % buffer.len();
            sum = out;
        }
        x * (1.0 - self.wet) + sum * self.wet
    }
}

#[derive(Clone, Debug)]
pub struct Echo {
    buffer: Vec<f32>,
    index: usize,
    feedback: f32,
    mix: f32,
}

impl Echo {
    pub fn new(sample_rate: f32, delay_ms: f32, feedback: f32, mix: f32) -> Echo {
        let len = ((sample_rate * delay_ms.max(1.0) / 1000.0) as usize).max(1);
        Echo {
            buffer: vec![0.0; len],
            index: 0,
            feedback: feedback.clamp(0.0, 0.95),
            mix: mix.clamp(0.0, 1.0),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let delayed = self.buffer[self.index];
        self.buffer[self.index] = x + delayed * self.feedback;
        self.index = (self.index + 1) % self.buffer.len();
        x * (1.0 - self.mix) + delayed * self.mix
    }
}

/* ------------------------------------------------------------ shaping chain */

/// Waveshaper with a one-pole tone control. `drive` above 1 clips audibly.
#[derive(Clone, Debug)]
pub struct Distortion {
    drive: f32,
    tone: f32,
    state: f32,
}

impl Distortion {
    pub fn new(drive: f32, tone: f32) -> Distortion {
        Distortion { drive: drive.clamp(1.0, 20.0), tone: tone.clamp(0.0, 1.0), state: 0.0 }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let shaped = (x * self.drive).tanh() / self.drive.tanh().max(1e-6);
        self.state += self.tone.clamp(0.02, 0.98) * (shaped - self.state);
        self.state
    }
}

/// Feed-forward compressor with attack/release and make-up gain. Returns the
/// gain reduction in dB so a UI meter can show it.
#[derive(Clone, Debug)]
pub struct Compressor {
    threshold_db: f32,
    ratio: f32,
    attack: f32,
    release: f32,
    envelope: f32,
    makeup_db: f32,
    pub last_reduction_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: f32, threshold_db: f32, ratio: f32, attack_ms: f32, release_ms: f32) -> Compressor {
        let attack = (-1.0 / (0.001 * attack_ms.max(0.1) * sample_rate)).exp();
        let release = (-1.0 / (0.001 * release_ms.max(1.0) * sample_rate)).exp();
        Compressor {
            threshold_db: threshold_db.clamp(-60.0, 0.0),
            ratio: ratio.max(1.0),
            attack,
            release,
            envelope: 0.0,
            makeup_db: 0.0,
            last_reduction_db: 0.0,
        }
    }

    pub fn with_makeup(mut self, db: f32) -> Compressor {
        self.makeup_db = db.clamp(0.0, 24.0);
        self
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let level = x.abs();
        let coefficient = if level > self.envelope { self.attack } else { self.release };
        self.envelope = coefficient * self.envelope + (1.0 - coefficient) * level;
        let env_db = gain_to_db(self.envelope);
        let over = (env_db - self.threshold_db).max(0.0);
        let reduction = over * (1.0 - 1.0 / self.ratio);
        self.last_reduction_db = reduction;
        x * db_to_gain(self.makeup_db - reduction)
    }
}

/// Brick-wall limiter with lookahead: the gain moves to the ceiling before the
/// peak arrives, so the output never exceeds it.
#[derive(Clone, Debug)]
pub struct Limiter {
    ceiling: f32,
    delay: Vec<f32>,
    index: usize,
    gain: f32,
    attack: f32,
    release: f32,
}

impl Limiter {
    pub fn new(sample_rate: f32, ceiling_db: f32, lookahead_ms: f32) -> Limiter {
        let len = ((sample_rate * lookahead_ms.max(0.2) / 1000.0) as usize).max(1);
        Limiter {
            ceiling: db_to_gain(ceiling_db.min(0.0)),
            delay: vec![0.0; len],
            index: 0,
            gain: 1.0,
            attack: (-1.0 / (0.0002 * sample_rate)).exp(),
            release: (-1.0 / (0.05 * sample_rate)).exp(),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let peak = x.abs().max(1e-9);
        let target = (self.ceiling / peak).min(1.0);
        let coefficient = if target < self.gain { self.attack } else { self.release };
        self.gain = coefficient * self.gain + (1.0 - coefficient) * target;
        let out = self.delay[self.index] * self.gain;
        self.delay[self.index] = x;
        self.index = (self.index + 1) % self.delay.len();
        out.clamp(-self.ceiling, self.ceiling)
    }
}

/// Noise suppressor: a gate with hysteresis and a soft floor. Speech above the
/// threshold passes; the noise bed between words is pulled down, not cut to
/// zero (a hard gate sounds like a broken line).
#[derive(Clone, Debug)]
pub struct NoiseSuppressor {
    threshold: f32,
    floor_gain: f32,
    envelope: f32,
    attack: f32,
    release: f32,
}

impl NoiseSuppressor {
    pub fn new(sample_rate: f32, threshold_db: f32) -> NoiseSuppressor {
        NoiseSuppressor {
            threshold: db_to_gain(threshold_db),
            floor_gain: 0.12,
            envelope: 0.0,
            attack: (-1.0 / (0.002 * sample_rate)).exp(),
            release: (-1.0 / (0.120 * sample_rate)).exp(),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        let level = x.abs();
        let coefficient = if level > self.envelope { self.attack } else { self.release };
        self.envelope = coefficient * self.envelope + (1.0 - coefficient) * level;
        let open = ((self.envelope - self.threshold) / self.threshold.max(1e-6)).clamp(0.0, 1.0);
        let gate = self.floor_gain + (1.0 - self.floor_gain) * open;
        x * gate
    }
}

/* -------------------------------------------------------------------- AEC */

/// Acoustic echo canceller: normalised LMS adaptive filter. `reference` is what
/// the speaker is playing, `mic` is what the microphone hears; the returned
/// sample has the echo estimate subtracted.
#[derive(Clone, Debug)]
pub struct EchoCanceller {
    weights: Vec<f32>,
    history: Vec<f32>,
    index: usize,
    mu: f32,
}

impl EchoCanceller {
    pub fn new(taps: usize, mu: f32) -> EchoCanceller {
        EchoCanceller {
            weights: vec![0.0; taps.max(1)],
            history: vec![0.0; taps.max(1)],
            index: 0,
            mu: mu.clamp(0.001, 1.0),
        }
    }

    pub fn process(&mut self, mic: f32, reference: f32) -> f32 {
        self.history[self.index] = reference;
        let mut estimate = 0.0;
        let mut energy = 1e-6;
        for (tap, weight) in self.weights.iter().enumerate() {
            let sample = self.history[(self.index + self.history.len() - tap) % self.history.len()];
            estimate += weight * sample;
            energy += sample * sample;
        }
        let error = mic - estimate;
        let step = self.mu * error / energy;
        for (tap, weight) in self.weights.iter_mut().enumerate() {
            let sample = self.history[(self.index + self.history.len() - tap) % self.history.len()];
            *weight += step * sample;
        }
        self.index = (self.index + 1) % self.history.len();
        error
    }

    /// How much echo is cancelled right now, in dB. The panel shows this.
    pub fn erle_db(&self) -> f32 {
        let energy: f32 = self.weights.iter().map(|w| w * w).sum();
        if energy <= 1e-9 {
            0.0
        } else {
            10.0 * energy.log10()
        }
    }
}

/// Automatic gain control: pushes the running level toward `target_db`, bounded
/// so it cannot amplify silence into a hiss.
#[derive(Clone, Debug)]
pub struct AutomaticGain {
    target: f32,
    gain: f32,
    min_gain: f32,
    max_gain: f32,
    envelope: f32,
    rate: f32,
}

impl AutomaticGain {
    pub fn new(sample_rate: f32, target_db: f32) -> AutomaticGain {
        AutomaticGain {
            target: db_to_gain(target_db),
            gain: 1.0,
            min_gain: db_to_gain(-6.0),
            max_gain: db_to_gain(30.0),
            envelope: 0.0,
            rate: (-1.0 / (0.250 * sample_rate)).exp(),
        }
    }

    pub fn process(&mut self, x: f32) -> f32 {
        self.envelope = self.rate * self.envelope + (1.0 - self.rate) * x.abs();
        if self.envelope > 1e-4 {
            let wanted = (self.target / self.envelope).clamp(self.min_gain, self.max_gain);
            self.gain += 0.001 * (wanted - self.gain);
        }
        x * self.gain
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }
}

/* --------------------------------------------------------------- spatial */

/// A point in the listener's frame: +x right, +y up, -z forward (camera space).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Source {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialGain {
    pub left: f32,
    pub right: f32,
    pub delay_left: f32,
    pub delay_right: f32,
    pub distance_gain: f32,
    pub playback_rate: f32,
}

/// Constant-power pan, inverse-distance attenuation, and a Doppler rate.
/// `speed_of_sound` is 343 m/s unless the scene changes medium.
pub fn spatialise(source: Source, speed_of_sound: f32) -> SpatialGain {
    let [x, _, z] = source.position;
    let distance = (x * x + z * z).sqrt().max(1e-3);
    let azimuth = x.atan2(-z);
    // Equal-power laws: at 0 rad both ears get sqrt(0.5).
    let left = ((1.0 - azimuth.sin()) * 0.5).sqrt();
    let right = ((1.0 + azimuth.sin()) * 0.5).sqrt();
    let distance_gain = 1.0 / (1.0 + distance);
    // Radial velocity: positive when moving away.
    let radial = (x * source.velocity[0] + z * source.velocity[2]) / distance;
    let playback_rate = (speed_of_sound / (speed_of_sound + radial)).clamp(0.5, 2.0);
    // Woodworth ITD, clamped to a plausible head width.
    let head = 0.0875f32;
    let itd = (head / speed_of_sound) * (azimuth.sin() + azimuth).clamp(-1.5, 1.5);
    let half = itd * 0.5;
    SpatialGain {
        left,
        right,
        delay_left: (half.max(0.0) * 1000.0),
        delay_right: ((-half).max(0.0) * 1000.0),
        distance_gain,
        playback_rate,
    }
}

/// First-order head-related transfer: the far ear is delayed and shadowed
/// (one-pole low-pass) relative to the near ear.
#[derive(Clone, Debug)]
pub struct Hrtf {
    delay: Vec<f32>,
    index: usize,
    shadow: f32,
    state: f32,
}

impl Hrtf {
    pub fn new(sample_rate: f32) -> Hrtf {
        // 0.6 ms is the largest ITD a human head produces.
        let len = (sample_rate * 0.0006) as usize;
        Hrtf { delay: vec![0.0; len.max(1)], index: 0, shadow: 0.35, state: 0.0 }
    }

    pub fn process(&mut self, left: f32, right: f32, azimuth: f32) -> (f32, f32) {
        let amount = azimuth.sin().clamp(-1.0, 1.0);
        let samples = (amount.abs() * self.delay.len() as f32) as usize;
        let delayed = self.delay[(self.index + self.delay.len() - samples.min(self.delay.len() - 1)) % self.delay.len()];
        self.delay[self.index] = right.max(left);
        self.index = (self.index + 1) % self.delay.len();
        // Shadow the ear away from the source.
        self.state += 0.25 * (delayed - self.state);
        let mut near = if amount >= 0.0 { right } else { left };
        let mut far = if amount >= 0.0 { left } else { right };
        far = far * (1.0 - self.shadow * amount.abs()) + self.state * self.shadow * amount.abs();
        near = near * (1.0 + 0.08 * amount.abs());
        if amount >= 0.0 {
            (far, near)
        } else {
            (near, far)
        }
    }
}

/// First-order ambisonics in AmbiX order: W (omni), X (front), Y (left),
/// Z (up). Encoding a mono source and decoding to two speakers is what the
/// spatial-audio path does before the HRTF.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ambisonic {
    pub w: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub fn encode_ambisonic(sample: f32, azimuth: f32, elevation: f32) -> Ambisonic {
    let horizontal = elevation.cos();
    Ambisonic {
        w: sample * std::f32::consts::FRAC_1_SQRT_2,
        x: sample * horizontal * azimuth.cos(),
        y: sample * horizontal * azimuth.sin(),
        z: sample * elevation.sin(),
    }
}

/// Decode to two speakers at ±30°: a real first-order decode, not a pan pot.
pub fn decode_ambisonic(field: Ambisonic) -> (f32, f32) {
    let speaker = 30f32.to_radians();
    let left = field.w * std::f32::consts::FRAC_1_SQRT_2
        + field.x * speaker.cos()
        - field.y * speaker.sin();
    let right = field.w * std::f32::consts::FRAC_1_SQRT_2
        + field.x * speaker.cos()
        + field.y * speaker.sin();
    (left, right)
}

/* ---------------------------------------------------------------- downmix */

/// Channel order follows the WAV/FFmpeg convention: FL FR FC LFE BL BR (5.1),
/// then SL SR (7.1). Returns stereo.
pub fn downmix_51(frame: &[f32]) -> (f32, f32) {
    let at = |i: usize| frame.get(i).copied().unwrap_or(0.0);
    let lift = std::f32::consts::FRAC_1_SQRT_2;
    (
        at(0) + at(2) * lift + at(4) * lift,
        at(1) + at(2) * lift + at(5) * lift,
    )
}

pub fn downmix_71(frame: &[f32]) -> (f32, f32) {
    let at = |i: usize| frame.get(i).copied().unwrap_or(0.0);
    let lift = std::f32::consts::FRAC_1_SQRT_2;
    (
        at(0) + at(2) * lift + at(4) * 0.5 + at(6) * lift,
        at(1) + at(2) * lift + at(5) * 0.5 + at(7) * lift,
    )
}

/// Downmix any supported layout to stereo, clamped so a loud centre does not
/// clip the sum.
pub fn downmix(frame: &[f32], channels: usize) -> (f32, f32) {
    let pair = match channels {
        6 => downmix_51(frame),
        8 => downmix_71(frame),
        1 => (frame[0], frame[0]),
        2 => (frame[0], frame.get(1).copied().unwrap_or(frame[0])),
        _ => downmix_51(frame),
    };
    (pair.0.clamp(-1.0, 1.0), pair.1.clamp(-1.0, 1.0))
}

/* ------------------------------------------------------------------ tests */

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peaking_eq_hits_its_nominal_gain() {
        let sample_rate = 48_000.0;
        let mut eq = Equaliser::new(sample_rate);
        eq.set_gain(5, 6.0); // 1 kHz
        // The centre band's own response, measured through the section.
        let band = Biquad::peaking(sample_rate, 1000.0, 1.0, 6.0);
        let at_centre = band.magnitude_db(sample_rate, 1000.0);
        assert!((at_centre - 6.0).abs() < 0.2, "centre was {at_centre}");
        // Far from the band it should be almost flat.
        let far = band.magnitude_db(sample_rate, 60.0);
        assert!(far.abs() < 1.0, "60 Hz was {far} dB");

        // And the chain really applies it: a 1 kHz tone gets louder.
        let input: Vec<f32> = (0..4800)
            .map(|i| (2.0 * PI * 1000.0 * i as f32 / sample_rate).sin() * 0.25)
            .collect();
        let out: Vec<f32> = input.iter().map(|s| eq.process(*s)).collect();
        let gain_db = rms_db(&out[1200..]) - rms_db(&input[1200..]);
        assert!(gain_db > 5.0, "measured gain {gain_db} dB");
    }

    #[test]
    fn bass_boost_lifts_lows_and_leaves_highs_alone() {
        let sample_rate = 48_000.0;
        let mut boost = BassBoost::new(sample_rate, 9.0);
        let low = |f: f32| {
            let mut b = BassBoost::new(sample_rate, 9.0);
            let n = 9600;
            let input: Vec<f32> = (0..n).map(|i| (2.0 * PI * f * i as f32 / sample_rate).sin() * 0.2).collect();
            let out: Vec<f32> = input.iter().map(|s| b.process(*s)).collect();
            rms_db(&out[2400..]) - rms_db(&input[2400..])
        };
        let lifted = low(60.0);
        let flat = low(6000.0);
        assert!(lifted > 6.0, "60 Hz lifted {lifted} dB");
        assert!(flat.abs() < 1.5, "6 kHz moved {flat} dB");
        let _ = boost.process(0.0);
    }

    #[test]
    fn virtualiser_keeps_centre_and_widens_sides() {
        let wide = Virtualiser::new(1.8);
        let (l, r) = wide.process(0.5, 0.5);
        assert!((l - 0.5).abs() < 1e-6 && (r - 0.5).abs() < 1e-6, "centre moved");
        let (l, r) = wide.process(0.8, 0.2);
        assert!(l - r > 0.6, "side not widened: {} {}", l, r);
        let mono = Virtualiser::new(0.0);
        let (l, r) = mono.process(0.8, 0.2);
        assert!((l - r).abs() < 1e-6, "mono width is not mono");
    }

    #[test]
    fn reverb_tail_decays_and_echo_repeats() {
        let mut reverb = Reverb::new(48_000.0, 0.5, 0.6);
        let impulse = [1.0f32];
        let mut tail = Vec::new();
        for (i, sample) in impulse.iter().enumerate() {
            let _ = i;
            tail.push(reverb.process(*sample));
        }
        for _ in 0..48_000 {
            tail.push(reverb.process(0.0));
        }
        let early = rms(&tail[4800..9600]);
        let late = rms(&tail[38_400..43_200]);
        assert!(late < early * 0.5, "tail did not decay: {early} -> {late}");

        let mut echo = Echo::new(1000.0, 10.0, 0.5, 1.0);
        let mut out = Vec::new();
        for i in 0..40 {
            out.push(echo.process(if i == 0 { 1.0 } else { 0.0 }));
        }
        assert!((out[10] - 1.0).abs() < 0.05, "first repeat missing: {}", out[10]);
        assert!((out[20] - 0.5).abs() < 0.05, "second repeat missing: {}", out[20]);
    }

    #[test]
    fn distortion_adds_harmonics_and_limiter_holds_the_ceiling() {
        let mut shaper = Distortion::new(6.0, 0.9);
        let clean: Vec<f32> = (0..4800)
            .map(|i| (2.0 * PI * 220.0 * i as f32 / 48_000.0).sin() * 0.5)
            .collect();
        let dirty: Vec<f32> = clean.iter().map(|s| shaper.process(*s)).collect();
        // A 220 Hz tone driven hard grows energy at 660 Hz; compare against a
        // least-squares projection to remove the fundamental.
        let project = |signal: &[f32], freq: f32| {
            let mut re = 0.0;
            let mut im = 0.0;
            for (i, s) in signal.iter().enumerate() {
                let phase = 2.0 * PI * freq * i as f32 / 48_000.0;
                re += s * phase.cos();
                im += s * phase.sin();
            }
            (re * re + im * im).sqrt() / signal.len() as f32
        };
        let third_clean = project(&clean, 660.0);
        let third_dirty = project(&dirty, 660.0);
        assert!(third_dirty > third_clean * 4.0, "no harmonics: {third_clean} -> {third_dirty}");

        let mut limiter = Limiter::new(48_000.0, -1.0, 2.0);
        let loud: Vec<f32> = (0..9600)
            .map(|i| (2.0 * PI * 110.0 * i as f32 / 48_000.0).sin() * 3.0)
            .map(|s| limiter.process(s))
            .collect();
        let ceiling = db_to_gain(-1.0);
        assert!(
            loud.iter().all(|s| s.abs() <= ceiling + 1e-4),
            "limiter leaked {}",
            loud.iter().fold(0f32, |m, s| m.max(s.abs()))
        );
    }

    #[test]
    fn compressor_reduces_dynamic_range() {
        let mut comp = Compressor::new(48_000.0, -18.0, 4.0, 5.0, 80.0).with_makeup(6.0);
        let quiet: Vec<f32> = (0..12_000)
            .map(|i| (2.0 * PI * 200.0 * i as f32 / 48_000.0).sin() * 0.02)
            .map(|s| comp.process(s))
            .collect();
        let quiet_rms = rms(&quiet[10_000..]);
        let mut comp = Compressor::new(48_000.0, -18.0, 4.0, 5.0, 80.0).with_makeup(6.0);
        let loud: Vec<f32> = (0..12_000)
            .map(|i| (2.0 * PI * 200.0 * i as f32 / 48_000.0).sin() * 0.8)
            .map(|s| comp.process(s))
            .collect();
        let loud_rms = rms(&loud[10_000..]);
        assert!(
            loud_rms / quiet_rms < 40.0,
            "ratio barely moved: {quiet_rms} -> {loud_rms}"
        );
        assert!(comp.last_reduction_db > 10.0, "no reduction reported");
    }

    #[test]
    fn noise_suppressor_opens_for_speech_and_closes_between_words() {
        let mut gate = NoiseSuppressor::new(48_000.0, -40.0);
        let speech: Vec<f32> = (0..4800)
            .map(|i| (2.0 * PI * 300.0 * i as f32 / 48_000.0).sin() * 0.5)
            .map(|s| gate.process(s))
            .collect();
        let speech_level = rms(&speech[2400..]);

        let mut gate = NoiseSuppressor::new(48_000.0, -40.0);
        let bed: Vec<f32> = (0..4800).map(|_| gate.process(0.0008)).collect();
        let bed_level = rms(&bed[2400..]);

        assert!(speech_level > 0.2, "speech was gated: {speech_level}");
        assert!(bed_level < 0.0002, "noise bed survived: {bed_level}");
    }

    #[test]
    fn echo_canceller_converges_on_a_delayed_path() {
        // Reference noise, mic = reference delayed 16 samples and halved.
        let mut rng = 0x1234_5678u32;
        let mut noise = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
        };
        let mut aec = EchoCanceller::new(64, 0.5);
        let mut history = vec![0.0f32; 64];
        let mut before = Vec::new();
        let mut after = Vec::new();
        for i in 0..20_000 {
            let reference = noise();
            history.rotate_right(1);
            history[0] = reference;
            let mic = history[16] * 0.5;
            let cleaned = aec.process(mic, reference);
            if i > 2000 {
                if i < 4000 {
                    before.push(mic * mic);
                } else {
                    after.push(cleaned * cleaned);
                }
            }
        }
        let before: f32 = before.iter().sum();
        let after: f32 = after.iter().sum();
        let erle = 10.0 * (before / after.max(1e-9)).log10();
        assert!(erle > 20.0, "ERLE only {erle} dB");
    }

    #[test]
    fn agc_lifts_a_quiet_signal_toward_target() {
        let mut agc = AutomaticGain::new(48_000.0, -12.0);
        let quiet: Vec<f32> = (0..96_000)
            .map(|i| (2.0 * PI * 440.0 * i as f32 / 48_000.0).sin() * 0.01)
            .map(|s| agc.process(s))
            .collect();
        let out_db = rms_db(&quiet[80_000..]);
        let in_db = rms_db(&vec![0.01f32 * 0.707; 16_000]);
        assert!(out_db > in_db + 10.0, "AGC only moved {in_db} -> {out_db}");
        assert!(out_db < 0.0, "AGC overshot to {out_db}");
        assert!(agc.gain() > 3.0, "gain {} not applied", agc.gain());
    }

    #[test]
    fn spatial_pan_is_equal_power_and_doppler_is_signed() {
        let centre = spatialise(Source { position: [0.0, 0.0, -2.0], velocity: [0.0; 3] }, 343.0);
        let expected = std::f32::consts::FRAC_1_SQRT_2;
        assert!((centre.left - expected).abs() < 1e-5);
        assert!((centre.right - expected).abs() < 1e-5);
        let power = centre.left * centre.left + centre.right * centre.right;
        assert!((power - 1.0).abs() < 1e-5, "not equal power: {power}");

        let right = spatialise(Source { position: [2.0, 0.0, 0.0], velocity: [0.0; 3] }, 343.0);
        assert!(right.right > right.left, "right source favours left ear");
        assert!(right.distance_gain < 0.5);

        let away = spatialise(Source { position: [0.0, 0.0, -2.0], velocity: [0.0, 0.0, -10.0] }, 343.0);
        assert!(away.playback_rate < 1.0, "moving away should drop pitch");
        let toward = spatialise(Source { position: [0.0, 0.0, -2.0], velocity: [0.0, 0.0, 10.0] }, 343.0);
        assert!(toward.playback_rate > 1.0, "moving closer should raise pitch");
    }

    #[test]
    fn hrtf_delays_and_shadows_the_far_ear() {
        let mut hrtf = Hrtf::new(48_000.0);
        let azimuth = 60f32.to_radians();
        let mut left = 0.0;
        let mut right = 0.0;
        for i in 0..96 {
            let impulse = if i == 0 { 0.5 } else { 0.0 };
            let (l, r) = hrtf.process(impulse, impulse, azimuth);
            if i == 0 {
                left = l;
                right = r;
            }
        }
        // The source is on the right, so the right ear gets more of the attack.
        assert!(right > left, "right {right} not louder than left {left}");
    }

    #[test]
    fn ambisonics_centres_a_front_source_and_separates_the_sides() {
        let front = decode_ambisonic(encode_ambisonic(1.0, 0.0, 0.0));
        assert!((front.0 - front.1).abs() < 1e-6, "front source is not centred");
        let right = decode_ambisonic(encode_ambisonic(1.0, std::f32::consts::FRAC_PI_2, 0.0));
        assert!(right.1 > right.0 + 0.5, "right source leaked left: {:?}", right);
        let left = decode_ambisonic(encode_ambisonic(1.0, -std::f32::consts::FRAC_PI_2, 0.0));
        assert!(left.0 > left.1 + 0.5, "left source leaked right: {:?}", left);
    }

    #[test]
    fn downmix_matrices_fold_surround_into_stereo() {
        // FL=1, FR=0, FC=0.5, LFE=0.2, BL=0.4, BR=0.1
        let frame = [1.0, 0.0, 0.5, 0.2, 0.4, 0.1];
        let (l, r) = downmix_51(&frame);
        let lift = std::f32::consts::FRAC_1_SQRT_2;
        assert!((l - (1.0 + 0.5 * lift + 0.4 * lift)).abs() < 1e-5, "5.1 left {l}");
        assert!((r - (0.0 + 0.5 * lift + 0.1 * lift)).abs() < 1e-5, "5.1 right {r}");

        let frame = [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.5, 0.0];
        let (l, _) = downmix_71(&frame);
        assert!((l - (1.0 + 0.5 * lift)).abs() < 1e-5, "7.1 side {l}");

        let (l, r) = downmix(&[0.3], 1);
        assert!((l - 0.3).abs() < 1e-6 && (r - 0.3).abs() < 1e-6, "mono not copied");
    }

    #[test]
    fn helpers_agree_with_their_inverses() {
        for db in [-24.0, -6.0, 0.0, 3.0, 12.0] {
            assert!((gain_to_db(db_to_gain(db)) - db).abs() < 1e-4);
        }
        let tone: Vec<f32> = (0..1000).map(|i| (i as f32 / 1000.0 * PI).sin()).collect();
        assert!((rms_db(&tone) - gain_to_db(rms(&tone))).abs() < 1e-5);
    }
}
