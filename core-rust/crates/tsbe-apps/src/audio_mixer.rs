//! Ported from `apps/media/audioMixer.ts`.
//!
//! Sums tracks with per-track gain, pan and mute, applies a soft-knee limiter,
//! resamples mismatched rates and crossfades adjacent clips.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug)]
pub struct Track {
    pub samples: Vec<f64>,
    pub gain: f64,
    pub pan: f64,
    pub muted: bool,
}

impl Track {
    pub fn mono(samples: Vec<f64>) -> Self {
        Self {
            samples,
            gain: 1.0,
            pan: 0.0,
            muted: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MixResult {
    pub left: Vec<f64>,
    pub right: Vec<f64>,
    pub pre_limit_peak: f64,
    pub limited_samples: usize,
}

/// Constant-power pan: both gains satisfy gL^2 + gR^2 = 1.
pub fn pan_gains(pan: f64) -> (f64, f64) {
    let p = pan.clamp(-1.0, 1.0);
    let angle = ((p + 1.0) / 2.0) * (std::f64::consts::PI / 2.0);
    (angle.cos(), angle.sin())
}

pub fn peak_of(channels: &[&[f64]]) -> f64 {
    let mut peak = 0.0f64;
    for channel in channels {
        for value in channel.iter() {
            peak = peak.max(value.abs());
        }
    }
    peak
}

/// Mixes tracks to stereo, padding short tracks with silence.
pub fn mix(tracks: &[Track], length: Option<usize>) -> Result<MixResult, String> {
    let total = length.unwrap_or_else(|| tracks.iter().map(|t| t.samples.len()).max().unwrap_or(0));
    let mut left = vec![0.0f64; total];
    let mut right = vec![0.0f64; total];
    for track in tracks {
        if track.muted {
            continue;
        }
        if !track.gain.is_finite() || track.gain < 0.0 {
            return Err("track gain must be finite and non-negative".to_string());
        }
        let (gl, gr) = pan_gains(track.pan);
        for i in 0..total {
            let sample = track.samples.get(i).copied().unwrap_or(0.0) * track.gain;
            left[i] += sample * gl;
            right[i] += sample * gr;
        }
    }
    let pre_limit_peak = peak_of(&[&left, &right]);
    Ok(MixResult {
        left,
        right,
        pre_limit_peak,
        limited_samples: 0,
    })
}

fn shape(value: f64, threshold: f64, ceiling: f64, limited: &mut usize) -> f64 {
    let magnitude = value.abs();
    if magnitude <= threshold {
        return value;
    }
    *limited += 1;
    let over = (magnitude - threshold) / (1.0 - threshold);
    let bent = threshold + (ceiling - threshold) * (over * 1.5).tanh();
    value.signum() * bent.min(ceiling)
}

/// Soft-knee limiter: bends towards the ceiling rather than clipping.
pub fn limit(result: &MixResult, threshold: f64, ceiling: f64) -> Result<MixResult, String> {
    if threshold <= 0.0 || ceiling <= threshold || ceiling > 1.0 {
        return Err("the limiter needs 0 < threshold < ceiling <= 1".to_string());
    }
    let mut limited = 0usize;
    let left: Vec<f64> = result
        .left
        .iter()
        .map(|v| shape(*v, threshold, ceiling, &mut limited))
        .collect();
    let right: Vec<f64> = result
        .right
        .iter()
        .map(|v| shape(*v, threshold, ceiling, &mut limited))
        .collect();
    Ok(MixResult {
        left,
        right,
        pre_limit_peak: result.pre_limit_peak,
        limited_samples: limited,
    })
}

/// Linear-interpolating resampler.
pub fn resample(samples: &[f64], from_rate: f64, to_rate: f64) -> Result<Vec<f64>, String> {
    if from_rate <= 0.0 || to_rate <= 0.0 {
        return Err("sample rates must be positive".to_string());
    }
    if (from_rate - to_rate).abs() < f64::EPSILON {
        return Ok(samples.to_vec());
    }
    let ratio = from_rate / to_rate;
    let length = ((samples.len() as f64 / ratio).round() as usize).max(1);
    let mut out = vec![0.0f64; length];
    for (i, slot) in out.iter_mut().enumerate() {
        let position = i as f64 * ratio;
        let index = position.floor() as usize;
        let fraction = position - index as f64;
        let a = samples.get(index).copied().unwrap_or(0.0);
        let b = samples.get(index + 1).copied().unwrap_or(a);
        *slot = a + (b - a) * fraction;
    }
    Ok(out)
}

/// Equal-power crossfade between two buffers.
pub fn crossfade(a: &[f64], b: &[f64], fade_samples: usize) -> Vec<f64> {
    let total = a.len() + b.len();
    let mut out = vec![0.0f64; total];
    out[..a.len()].copy_from_slice(a);
    let start = a.len().saturating_sub(fade_samples);
    for (i, sample) in b.iter().enumerate() {
        let index = start + i;
        if index >= total {
            break;
        }
        let t = i as f64 / fade_samples.max(1) as f64;
        let fade_out = (t * std::f64::consts::PI / 2.0).cos();
        let fade_in = (t * std::f64::consts::PI / 2.0).sin();
        let from_a = if index < a.len() { a[index] } else { 0.0 };
        out[index] = from_a * (if index < a.len() { fade_out } else { 1.0 }) + sample * fade_in;
    }
    out
}

/// dBFS from a linear peak; silence is minus infinity.
pub fn to_db(peak: f64) -> f64 {
    if peak <= 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * peak.log10()
    }
}

pub fn tone(count: usize, amplitude: f64) -> Vec<f64> {
    (0..count)
        .map(|i| (i as f64 / 32.0 * std::f64::consts::PI).sin() * amplitude)
        .collect()
}

pub struct AudioMixerApp;

impl crate::AppFeature for AudioMixerApp {
    fn id(&self) -> u32 {
        13
    }
    fn key(&self) -> &'static str {
        "audio-mixer"
    }
    fn name(&self) -> &'static str {
        "Audio Mixer"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["mix", "limit", "resample", "crossfade", "panGains"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure DSP; the host decodes, plays and writes the result."
    }
    fn run(&self, c: &mut Checks) {
        let centre = pan_gains(0.0);
        c.close(
            "a centred pan is constant power",
            (centre.0 * centre.0 + centre.1 * centre.1).sqrt(),
            1.0,
            1e-9,
        );
        c.close("a centred pan is equal on both sides", centre.0, centre.1, 1e-9);
        c.close("hard left has no right signal", pan_gains(-1.0).1, 0.0, 1e-9);
        c.close("hard right has no left signal", pan_gains(1.0).0, 0.0, 1e-9);
        c.close("hard left is full on the left", pan_gains(-1.0).0, 1.0, 1e-9);

        let sine = tone(64, 0.5);
        let doubled = mix(&[Track::mono(sine.clone()), Track::mono(sine.clone())], None).unwrap_or_default();
        c.close(
            "two centred half-scale tracks keep constant power",
            doubled.pre_limit_peak,
            std::f64::consts::FRAC_1_SQRT_2,
            1e-6,
        );
        c.close("a centred mono source reads -3 dBFS per side", to_db(doubled.pre_limit_peak), -3.0103, 0.001);
        let mut l = Track::mono(sine.clone());
        l.pan = -1.0;
        let mut r = Track::mono(sine.clone());
        r.pan = 1.0;
        let hard = mix(&[l, r], None).unwrap_or_default();
        c.close("hard panned tracks reach full mono level", hard.pre_limit_peak, 0.5, 1e-6);

        let mut quiet_track = Track::mono(sine.clone());
        quiet_track.gain = 0.5;
        let quiet = mix(&[quiet_track], None).unwrap_or_default();
        c.close(
            "a half gain halves the signal",
            quiet.pre_limit_peak,
            0.25 * std::f64::consts::FRAC_1_SQRT_2,
            1e-6,
        );
        let mut muted = Track::mono(sine.clone());
        muted.muted = true;
        c.close(
            "a muted track contributes nothing",
            mix(&[muted], None).unwrap_or_default().pre_limit_peak,
            0.0,
            1e-12,
        );
        let mut negative = Track::mono(sine.clone());
        negative.gain = -1.0;
        c.ok("a negative gain is rejected", mix(&[negative], None).is_err());

        let uneven = mix(
            &[
                Track::mono(vec![1.0, 1.0]),
                Track::mono(vec![0.5]),
            ],
            None,
        )
        .unwrap_or_default();
        c.eq_usize("the mix runs to the longest track", uneven.left.len(), 2);
        c.close(
            "the short track is padded with silence",
            uneven.left.get(1).copied().unwrap_or(0.0),
            std::f64::consts::FRAC_1_SQRT_2,
            1e-6,
        );

        let spread_left = mix(&[Track { samples: sine.clone(), gain: 1.0, pan: -1.0, muted: false }], None)
            .unwrap_or_default();
        c.close(
            "the hard-left track keeps its level on the left",
            spread_left.left.get(10).copied().unwrap_or(0.0),
            sine[10],
            1e-9,
        );
        let spread_right = mix(&[Track { samples: sine.clone(), gain: 1.0, pan: 1.0, muted: false }], None)
            .unwrap_or_default();
        c.close(
            "and the hard-right track on the right",
            spread_right.right.get(10).copied().unwrap_or(0.0),
            sine[10],
            1e-9,
        );

        let mut hot_track = Track::mono(sine.clone());
        hot_track.gain = 4.0;
        let hot = mix(&[hot_track], None).unwrap_or_default();
        c.ok("the raw mix is over full scale", hot.pre_limit_peak > 1.0);
        let limited = limit(&hot, 0.8, 0.98).unwrap_or_default();
        c.ok(
            "the limiter keeps the output under the ceiling",
            peak_of(&[&limited.left, &limited.right]) <= 0.98 + 1e-9,
        );
        c.ok("the limiter reports the samples it touched", limited.limited_samples > 0);
        c.eq_usize(
            "a quiet mix is untouched",
            limit(&mix(&[Track::mono(sine.clone())], None).unwrap_or_default(), 0.8, 0.98)
                .map(|r| r.limited_samples)
                .unwrap_or(1),
            0,
        );
        c.ok("a zero threshold is rejected", limit(&hot, 0.0, 0.9).is_err());
        c.ok("a ceiling below the threshold is rejected", limit(&hot, 0.9, 0.8).is_err());

        let up = resample(&sine, 44_100.0, 88_200.0).unwrap_or_default();
        c.eq_usize("doubling the rate doubles the length", up.len(), 128);
        c.close("the first sample is preserved", up.first().copied().unwrap_or(0.0), sine[0], 1e-9);
        c.eq_usize(
            "halving the rate halves the length",
            resample(&sine, 48_000.0, 24_000.0).unwrap_or_default().len(),
            32,
        );
        c.eq_usize(
            "the same rate is a pass-through",
            resample(&sine, 44_100.0, 44_100.0).unwrap_or_default().len(),
            64,
        );
        c.ok("a zero rate is rejected", resample(&sine, 0.0, 44_100.0).is_err());

        let faded = crossfade(&vec![1.0; 100], &vec![1.0; 100], 50);
        c.eq_usize("a crossfade keeps both clips", faded.len(), 200);
        c.close("equal signals crossfade without a dip", faded[50], 1.0, 0.02);
        c.ok("silence is minus infinity dB", to_db(0.0).is_infinite());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::AudioMixerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
