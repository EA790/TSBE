//! audio — audio assets: WAV decode/encode, resampling and waveform peaks.
//!
//! Import is PCM WAV only. That is the format every DAW and sound library can
//! write, and a correct 16-bit reader/writer is a page of code, whereas a
//! decoder for every compressed format is a dependency this crate does not take.
//! Samples are stored as planar f32 channels in [-1, 1].
//!
//! Resampling is linear interpolation, which is audibly fine for a preview and
//! wrong for a final master (it aliases above Nyquist). The waveform peak buckets
//! are what the asset panel draws; they are min/max per bucket, not decimated
//! samples, so a short transient never disappears from the display.
//!
//! Simplified: no compressed formats, no dithering, no loudness standard
//! (LUFS), no resampling filter, no channel mapping beyond mono/stereo. Mixing
//! lives in `mixer`.

use tsbe_core::feature::{Checks, Feature};

/// Planar audio. `samples[channel][frame]`.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub samples: Vec<Vec<f32>>,
}

impl AudioBuffer {
    pub fn new(sample_rate: u32, channels: usize, frames: usize) -> AudioBuffer {
        AudioBuffer {
            sample_rate: sample_rate.max(1),
            samples: vec![vec![0.0; frames]; channels.max(1)],
        }
    }

    pub fn channels(&self) -> usize {
        self.samples.len()
    }

    pub fn frames(&self) -> usize {
        self.samples.first().map(Vec::len).unwrap_or(0)
    }

    pub fn duration_secs(&self) -> f64 {
        self.frames() as f64 / self.sample_rate as f64
    }

    /// Largest absolute sample across all channels.
    pub fn peak(&self) -> f32 {
        self.samples
            .iter()
            .flat_map(|c| c.iter())
            .fold(0.0f32, |acc, s| acc.max(s.abs()))
    }

    /// Root-mean-square across all channels, the cheap loudness estimate.
    pub fn rms(&self) -> f32 {
        let n: usize = self.samples.iter().map(Vec::len).sum();
        if n == 0 {
            return 0.0;
        }
        let sum: f64 = self
            .samples
            .iter()
            .flat_map(|c| c.iter())
            .map(|s| (*s as f64) * (*s as f64))
            .sum();
        (sum / n as f64).sqrt() as f32
    }

    /// Scale so the peak hits `target`. Silence is left alone rather than
    /// multiplied to infinity.
    pub fn normalise(&mut self, target: f32) {
        let peak = self.peak();
        if peak <= 1e-9 {
            return;
        }
        let gain = target / peak;
        for channel in &mut self.samples {
            for sample in channel.iter_mut() {
                *sample = (*sample * gain).clamp(-1.0, 1.0);
            }
        }
    }

    /// Average all channels into one. Used for waveform display and for mono
    /// busses.
    pub fn to_mono(&self) -> Vec<f32> {
        let frames = self.frames();
        let channels = self.channels().max(1) as f32;
        (0..frames)
            .map(|i| self.samples.iter().map(|c| c[i]).sum::<f32>() / channels)
            .collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavError {
    NotRiff,
    NotWave,
    MissingFmt,
    MissingData,
    UnsupportedFormat(u16),
    UnsupportedBits(u16),
    Truncated,
}

impl std::fmt::Display for WavError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WavError::NotRiff => write!(f, "not a RIFF file"),
            WavError::NotWave => write!(f, "RIFF file is not WAVE"),
            WavError::MissingFmt => write!(f, "no fmt chunk"),
            WavError::MissingData => write!(f, "no data chunk"),
            WavError::UnsupportedFormat(code) => write!(f, "unsupported WAV format {code} (only PCM)"),
            WavError::UnsupportedBits(b) => write!(f, "unsupported bit depth {b} (only 16)"),
            WavError::Truncated => write!(f, "data chunk is shorter than its header claims"),
        }
    }
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes([
        *bytes.get(at)?,
        *bytes.get(at + 1)?,
        *bytes.get(at + 2)?,
        *bytes.get(at + 3)?,
    ]))
}

/// Decode a PCM16 WAV. Unknown chunks are skipped, which is what a robust
/// reader has to do — real files carry `LIST` and `fact` chunks.
pub fn wav_decode(bytes: &[u8]) -> Result<AudioBuffer, WavError> {
    if bytes.len() < 12 || &bytes[0..4] != b"RIFF" {
        return Err(WavError::NotRiff);
    }
    if &bytes[8..12] != b"WAVE" {
        return Err(WavError::NotWave);
    }
    let mut at = 12;
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Option<(usize, usize)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = read_u32(bytes, at + 4).ok_or(WavError::Truncated)? as usize;
        let start = at + 8;
        let end = start.saturating_add(size).min(bytes.len());
        match id {
            b"fmt " => {
                if size < 16 {
                    return Err(WavError::Truncated);
                }
                let format = read_u16(bytes, start).ok_or(WavError::Truncated)?;
                let channels = read_u16(bytes, start + 2).ok_or(WavError::Truncated)?;
                let rate = read_u32(bytes, start + 4).ok_or(WavError::Truncated)?;
                let bits = read_u16(bytes, start + 14).ok_or(WavError::Truncated)?;
                fmt = Some((format, channels, rate, bits));
            }
            b"data" => data = Some((start, end)),
            _ => {}
        }
        // Chunks are word-aligned.
        at = start + size + (size & 1);
    }
    let (format, channels, rate, bits) = fmt.ok_or(WavError::MissingFmt)?;
    if format != 1 {
        return Err(WavError::UnsupportedFormat(format));
    }
    if bits != 16 {
        return Err(WavError::UnsupportedBits(bits));
    }
    if channels == 0 {
        return Err(WavError::UnsupportedFormat(format));
    }
    let (start, end) = data.ok_or(WavError::MissingData)?;
    let payload = end.saturating_sub(start);
    let frame_bytes = channels as usize * 2;
    if payload < frame_bytes {
        return Err(WavError::Truncated);
    }
    let frames = payload / frame_bytes;
    let mut out = AudioBuffer::new(rate, channels as usize, frames);
    for frame in 0..frames {
        for ch in 0..channels as usize {
            let i = start + frame * frame_bytes + ch * 2;
            let raw = i16::from_le_bytes([bytes[i], bytes[i + 1]]);
            out.samples[ch][frame] = raw as f32 / 32768.0;
        }
    }
    Ok(out)
}

/// Encode PCM16 WAV. Samples outside [-1,1] are clamped before quantising.
pub fn wav_encode(buf: &AudioBuffer) -> Vec<u8> {
    let channels = buf.channels().max(1);
    let frames = buf.frames();
    let data_len = frames * channels * 2;
    let mut out = Vec::with_capacity(44 + data_len);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&((36 + data_len) as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&(channels as u16).to_le_bytes());
    out.extend_from_slice(&buf.sample_rate.to_le_bytes());
    let byte_rate = buf.sample_rate * channels as u32 * 2;
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&((channels * 2) as u16).to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for frame in 0..frames {
        for ch in 0..channels {
            let s = buf.samples.get(ch).and_then(|c| c.get(frame)).copied().unwrap_or(0.0);
            // Full-scale is 32768 on the way in, matching the decoder's divide
            // by 32768. Scaling by 32767 leaves a one-LSB-of-asymmetry error on
            // every sample near full scale.
            let quantised = (s.clamp(-1.0, 1.0) * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
            out.extend_from_slice(&quantised.to_le_bytes());
        }
    }
    out
}

/// Linear-interpolation resample. `new_rate` doubles or halves the frame count
/// proportionally; a DC signal stays at the same level, which is the property
/// the tests pin down.
pub fn resample(buf: &AudioBuffer, new_rate: u32) -> AudioBuffer {
    let new_rate = new_rate.max(1);
    if new_rate == buf.sample_rate || buf.frames() == 0 {
        return buf.clone();
    }
    let ratio = new_rate as f64 / buf.sample_rate as f64;
    let new_frames = ((buf.frames() as f64) * ratio).round().max(1.0) as usize;
    let mut out = AudioBuffer::new(new_rate, buf.channels(), new_frames);
    for ch in 0..buf.channels() {
        for frame in 0..new_frames {
            let src = frame as f64 / ratio;
            let i = src.floor() as usize;
            let t = (src - i as f64) as f32;
            let a = *buf.samples[ch].get(i).unwrap_or(&0.0);
            let b = *buf.samples[ch].get(i + 1).unwrap_or(&a);
            out.samples[ch][frame] = a * (1.0 - t) + b * t;
        }
    }
    out
}

/// Min/max per bucket for a waveform view. A bucket shorter than one frame
/// repeats the nearest sample rather than dividing by zero.
pub fn peaks(buf: &AudioBuffer, buckets: usize) -> Vec<(f32, f32)> {
    let mono = buf.to_mono();
    if mono.is_empty() || buckets == 0 {
        return Vec::new();
    }
    let per = (mono.len() as f64 / buckets as f64).max(1.0);
    (0..buckets)
        .map(|b| {
            let start = (b as f64 * per) as usize;
            let end = (((b + 1) as f64 * per) as usize).min(mono.len()).max(start + 1);
            let slice = &mono[start.min(mono.len() - 1)..end.min(mono.len())];
            let mut lo = 1.0f32;
            let mut hi = -1.0f32;
            for s in slice {
                lo = lo.min(*s);
                hi = hi.max(*s);
            }
            (lo, hi)
        })
        .collect()
}

/// Drop leading and trailing frames quieter than `threshold`.
pub fn trim_silence(buf: &AudioBuffer, threshold: f32) -> AudioBuffer {
    let frames = buf.frames();
    let loud = |frame: usize| {
        buf.samples
            .iter()
            .any(|c| c.get(frame).map(|s| s.abs() > threshold).unwrap_or(false))
    };
    let first = (0..frames).find(|f| loud(*f));
    let last = (0..frames).rev().find(|f| loud(*f));
    let (start, end) = match (first, last) {
        (Some(a), Some(b)) => (a, b + 1),
        _ => (0, 0),
    };
    let mut out = AudioBuffer::new(buf.sample_rate, buf.channels(), end - start);
    for ch in 0..buf.channels() {
        out.samples[ch].copy_from_slice(&buf.samples[ch][start..end]);
    }
    out
}

pub struct AudioAssetFeature;

impl Feature for AudioAssetFeature {
    fn key(&self) -> &'static str {
        "studio.p6.audio"
    }
    fn name(&self) -> &'static str {
        "Audio assets"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["wav_decode", "wav_encode", "resample", "peaks", "trim_silence"]
    }
    fn run(&self, c: &mut Checks) {
        // A 1 s stereo buffer with a ramp on the left and DC on the right.
        let mut buf = AudioBuffer::new(48_000, 2, 48_000);
        for i in 0..48_000 {
            buf.samples[0][i] = i as f32 / 48_000.0 * 2.0 - 1.0;
            buf.samples[1][i] = 0.5;
        }
        c.eq_usize("two channels", buf.channels(), 2);
        c.eq_usize("48000 frames", buf.frames(), 48_000);
        c.close("duration is one second", buf.duration_secs(), 1.0, 1e-9);
        c.close("peak is one", buf.peak() as f64, 1.0, 1e-6);
        c.ok("rms is between", buf.rms() > 0.4 && buf.rms() < 0.9);

        // WAV round trip within one quantisation step.
        let encoded = wav_encode(&buf);
        c.ok("has RIFF magic", &encoded[0..4] == b"RIFF");
        c.ok("has WAVE tag", &encoded[8..12] == b"WAVE");
        let decoded = wav_decode(&encoded).expect("decodes");
        c.eq_usize("decoded channels", decoded.channels(), 2);
        c.eq_usize("decoded frames", decoded.frames(), 48_000);
        c.eq_usize("decoded rate", decoded.sample_rate as usize, 48_000);
        let max_err = decoded.samples[0]
            .iter()
            .zip(&buf.samples[0])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        c.ok("round trip within one lsb", max_err <= 1.0 / 32768.0 + 1e-6);

        // Malformed files are diagnosed, not accepted.
        c.ok("not riff rejected", wav_decode(b"nope nope nope").unwrap_err() == WavError::NotRiff);
        let mut wrong = encoded.clone();
        wrong[8..12].copy_from_slice(b"AVI ");
        c.ok("not wave rejected", wav_decode(&wrong).unwrap_err() == WavError::NotWave);
        c.ok("truncated rejected", wav_decode(&encoded[0..20]).is_err());

        // Mono downmix averages the two channels.
        let mono = buf.to_mono();
        c.eq_usize("mono frame count", mono.len(), 48_000);
        c.close("mono midpoint averages", mono[0] as f64, (-1.0 + 0.5) / 2.0, 1e-6);

        // Normalise hits the requested peak; silence is left alone.
        let mut quiet = AudioBuffer::new(44_100, 1, 100);
        quiet.samples[0].iter_mut().for_each(|s| *s = 0.25);
        quiet.normalise(0.9);
        c.close("normalised peak", quiet.peak() as f64, 0.9, 1e-5);
        let mut silent = AudioBuffer::new(44_100, 1, 10);
        silent.normalise(0.9);
        c.close("silence stays silent", silent.peak() as f64, 0.0, 1e-9);

        // Resampling: doubles frames going up, halves coming down, keeps a DC
        // value at its level.
        let doubled = resample(&buf, 96_000);
        c.eq_usize("double rate doubles frames", doubled.frames(), 96_000);
        c.close("dc survives resampling", doubled.samples[1][100] as f64, 0.5, 1e-6);
        let halved = resample(&buf, 24_000);
        c.eq_usize("half rate halves frames", halved.frames(), 24_000);
        let same = resample(&buf, 48_000);
        c.eq_usize("same rate is a copy", same.frames(), 48_000);

        // Peaks: one bucket keeps the global min and max.
        let whole = peaks(&buf, 1);
        c.eq_usize("one bucket", whole.len(), 1);
        // Peaks are read from the mono downmix, so the DC right channel pulls
        // the ramp's extremes toward its own level.
        c.close("bucket max is the mono average", whole[0].1 as f64, 0.75, 1e-4); // ramp tops out at 1 - 1/48000
        c.close("bucket min is the mono average", whole[0].0 as f64, -0.25, 1e-6);
        c.eq_usize("requested bucket count", peaks(&buf, 64).len(), 64);
        c.ok("empty peaks for empty buffer", peaks(&AudioBuffer::new(48_000, 1, 0), 8).is_empty());

        // Trim removes silent edges but keeps the signal.
        let mut padded = AudioBuffer::new(48_000, 1, 1000);
        for i in 200..600 {
            padded.samples[0][i] = 0.8;
        }
        let trimmed = trim_silence(&padded, 0.01);
        c.eq_usize("trimmed frames", trimmed.frames(), 400);
        c.close("trimmed starts loud", trimmed.samples[0][0] as f64, 0.8, 1e-6);
        let all_silent = trim_silence(&AudioBuffer::new(48_000, 1, 100), 0.01);
        c.eq_usize("all-silent trims to nothing", all_silent.frames(), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        AudioAssetFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn encode_decode_is_stable_across_a_second_round_trip() {
        let mut buf = AudioBuffer::new(22_050, 1, 500);
        for i in 0..500 {
            buf.samples[0][i] = ((i as f32) * 0.01).sin() * 0.5;
        }
        let once = wav_decode(&wav_encode(&buf)).unwrap();
        let twice = wav_decode(&wav_encode(&once)).unwrap();
        assert_eq!(once.samples, twice.samples);
    }

    #[test]
    fn resample_preserves_frame_duration() {
        let mut buf = AudioBuffer::new(44_100, 1, 44_100);
        buf.samples[0].fill(0.3);
        for rate in [22_050, 48_000, 96_000] {
            let out = resample(&buf, rate);
            assert!((out.duration_secs() - 1.0).abs() < 0.01, "{rate}: {}", out.duration_secs());
        }
    }

    #[test]
    fn peaks_capture_a_single_transient() {
        let mut buf = AudioBuffer::new(1000, 1, 1000);
        buf.samples[0][500] = 1.0;
        let p = peaks(&buf, 10);
        assert_eq!(p.len(), 10);
        assert!(p.iter().any(|(_, hi)| *hi > 0.9), "{p:?}");
        assert!(p.iter().filter(|(_, hi)| *hi > 0.9).count() <= 2);
    }

    #[test]
    fn unsupported_bit_depth_is_reported() {
        let mut buf = AudioBuffer::new(8000, 1, 4);
        buf.samples[0].fill(0.1);
        let mut bytes = wav_encode(&buf);
        // bits-per-sample lives at byte 34.
        bytes[34] = 24;
        assert_eq!(wav_decode(&bytes).unwrap_err(), WavError::UnsupportedBits(24));
    }
}
