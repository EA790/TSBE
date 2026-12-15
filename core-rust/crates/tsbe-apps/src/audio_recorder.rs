//! Ported from `apps/media/audioRecorder.ts`.
//!
//! A 16-bit PCM WAV writer and chunk-walking reader, peak/RMS metering, a noise
//! gate and a size estimate.

use tsbe_core::feature::Checks;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WavFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
}

pub const DEFAULT_FORMAT: WavFormat = WavFormat {
    sample_rate: 44_100,
    channels: 1,
    bits_per_sample: 16,
};

fn sample_to_i16(value: f64) -> i16 {
    let clamped = value.clamp(-1.0, 1.0);
    if clamped < 0.0 {
        (clamped * 32_768.0).round() as i16
    } else {
        (clamped * 32_767.0).round() as i16
    }
}

fn i16_to_sample(value: i16) -> f64 {
    if value < 0 {
        value as f64 / 32_768.0
    } else {
        value as f64 / 32_767.0
    }
}

pub fn validate_format(format: WavFormat) -> Result<WavFormat, String> {
    if !(8000..=192_000).contains(&format.sample_rate) {
        return Err("sample rate must be 8000..192000 Hz".to_string());
    }
    if !(1..=8).contains(&format.channels) {
        return Err("channel count must be 1..8".to_string());
    }
    if format.bits_per_sample != 16 {
        return Err("this writer stores 16-bit PCM only".to_string());
    }
    Ok(format)
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Encodes interleaved samples as a RIFF/WAVE file.
pub fn write_wav(samples: &[f64], format: WavFormat) -> Result<Vec<u8>, String> {
    let fmt = validate_format(format)?;
    let block_align = fmt.channels as u32 * fmt.bits_per_sample as u32 / 8;
    let data_bytes = samples.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    push_u32(&mut out, 36 + data_bytes);
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    push_u32(&mut out, 16);
    push_u16(&mut out, 1);
    push_u16(&mut out, fmt.channels);
    push_u32(&mut out, fmt.sample_rate);
    push_u32(&mut out, fmt.sample_rate * block_align);
    push_u16(&mut out, block_align as u16);
    push_u16(&mut out, fmt.bits_per_sample);
    out.extend_from_slice(b"data");
    push_u32(&mut out, data_bytes);
    for sample in samples {
        out.extend_from_slice(&sample_to_i16(*sample).to_le_bytes());
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct DecodedWav {
    pub format: WavFormat,
    pub samples: Vec<f64>,
    pub duration_seconds: f64,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Reads a PCM WAV, walking chunks rather than assuming their order.
pub fn read_wav(bytes: &[u8]) -> Result<DecodedWav, String> {
    if bytes.len() < 12 {
        return Err("a WAV needs at least a RIFF header".to_string());
    }
    if &bytes[0..4] != b"RIFF" {
        return Err("not a RIFF file".to_string());
    }
    if &bytes[8..12] != b"WAVE" {
        return Err("not a WAVE file".to_string());
    }
    let mut offset = 12usize;
    let mut format: Option<WavFormat> = None;
    let mut data: Option<&[u8]> = None;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32_at(bytes, offset + 4) as usize;
        let body = offset + 8;
        if bytes.len() < body + size {
            return Err(format!(
                "chunk {} runs past the end of the file",
                String::from_utf8_lossy(id)
            ));
        }
        if id == b"fmt " {
            if size < 16 {
                return Err("the fmt chunk is too short".to_string());
            }
            let tag = u16_at(bytes, body);
            if tag != 1 {
                return Err(format!("compressed WAV (format {}) is not supported", tag));
            }
            format = Some(WavFormat {
                channels: u16_at(bytes, body + 2),
                sample_rate: u32_at(bytes, body + 4),
                bits_per_sample: u16_at(bytes, body + 14),
            });
        } else if id == b"data" {
            data = Some(&bytes[body..body + size]);
        }
        offset = body + size;
        // Chunks are word aligned.
        if size % 2 == 1 && offset < bytes.len() {
            offset += 1;
        }
    }
    let format = format.ok_or("WAV has no fmt chunk")?;
    let data = data.ok_or("WAV has no data chunk")?;
    let valid = validate_format(format)?;
    let sample_count = data.len() / 2;
    let samples: Vec<f64> = (0..sample_count)
        .map(|index| i16_to_sample(i16::from_le_bytes([data[index * 2], data[index * 2 + 1]])))
        .collect();
    Ok(DecodedWav {
        duration_seconds: sample_count as f64 / valid.channels as f64 / valid.sample_rate as f64,
        format: valid,
        samples,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Meter {
    pub peak: f64,
    pub rms: f64,
    pub peak_db: f64,
}

/// Peak and RMS over a window; both linear in 0..1.
pub fn meter(samples: &[f64], from: f64, to: f64) -> Meter {
    let start = from.floor().clamp(0.0, samples.len() as f64) as usize;
    let end = to.floor().clamp(start as f64, samples.len() as f64) as usize;
    if end == start {
        return Meter {
            peak: 0.0,
            rms: 0.0,
            peak_db: f64::NEG_INFINITY,
        };
    }
    let mut peak = 0.0f64;
    let mut sum_squares = 0.0f64;
    for value in &samples[start..end] {
        let magnitude = value.abs();
        if magnitude > peak {
            peak = magnitude;
        }
        sum_squares += magnitude * magnitude;
    }
    let rms = (sum_squares / (end - start) as f64).sqrt();
    Meter {
        peak,
        rms,
        peak_db: if peak == 0.0 { f64::NEG_INFINITY } else { 20.0 * peak.log10() },
    }
}

/// Applies a gate: samples below the threshold fade to zero over the attack.
pub fn gate(samples: &[f64], threshold_db: f64, attack_samples: usize) -> Vec<f64> {
    let threshold = 10f64.powf(threshold_db / 20.0);
    let step = 1.0 / attack_samples.max(1) as f64;
    let mut gain = 0.0f64;
    samples
        .iter()
        .map(|sample| {
            let target = if sample.abs() >= threshold { 1.0 } else { 0.0 };
            gain = if target > gain {
                (gain + step).min(1.0)
            } else {
                (gain - step).max(0.0)
            };
            sample * gain
        })
        .collect()
}

/// Bytes a recording will occupy, for a "storage left" warning before it starts.
pub fn estimate_bytes(seconds: f64, format: WavFormat) -> Result<u64, String> {
    let valid = validate_format(format)?;
    if seconds < 0.0 {
        return Err("duration cannot be negative".to_string());
    }
    Ok(44 + (seconds * valid.sample_rate as f64 * valid.channels as f64
        * (valid.bits_per_sample as f64 / 8.0))
        .round() as u64)
}

/// A short recording chunk with a signal, silence and a quiet tail.
pub fn fixture() -> Vec<f64> {
    let mut samples = vec![0.0f64; 4800];
    for (index, slot) in samples.iter_mut().enumerate().take(1200) {
        *slot = (index as f64 / 44_100.0 * 2.0 * std::f64::consts::PI * 440.0).sin() * 0.5;
    }
    for (index, slot) in samples.iter_mut().enumerate().skip(3600) {
        *slot = (index as f64 / 44_100.0 * 2.0 * std::f64::consts::PI * 1000.0).sin() * 0.001;
    }
    samples
}

pub struct AudioRecorderApp;

impl crate::AppFeature for AudioRecorderApp {
    fn id(&self) -> u32 {
        27
    }
    fn key(&self) -> &'static str {
        "audio-recorder"
    }
    fn name(&self) -> &'static str {
        "Audio Recorder"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["writeWav", "readWav", "meter", "gate", "estimateBytes"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media", "files"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "WAV encoding and metering are real; the host captures from the microphone."
    }
    fn run(&self, c: &mut Checks) {
        let sample = fixture();
        let bytes = write_wav(&sample, DEFAULT_FORMAT).unwrap_or_default();
        c.eq_str("the file starts with RIFF", &String::from_utf8_lossy(&bytes[0..4]), "RIFF");
        c.eq_str("and declares WAVE", &String::from_utf8_lossy(&bytes[8..12]), "WAVE");
        c.eq_usize("the size is header plus PCM", bytes.len(), 44 + sample.len() * 2);
        let riff_size = u32_at(&bytes, 4) as usize;
        c.eq_usize("the RIFF size field is correct", riff_size, bytes.len() - 8);
        c.eq_str("the data chunk follows fmt", &String::from_utf8_lossy(&bytes[36..40]), "data");
        c.eq_usize("the data size counts every PCM byte", u32_at(&bytes, 40) as usize, sample.len() * 2);

        let decoded = read_wav(&bytes).unwrap_or(DecodedWav {
            format: DEFAULT_FORMAT,
            samples: Vec::new(),
            duration_seconds: 0.0,
        });
        c.eq_usize("the sample rate is read back", decoded.format.sample_rate as usize, 44_100);
        c.eq_usize("the channel count is read back", decoded.format.channels as usize, 1);
        c.eq_usize("every sample comes back", decoded.samples.len(), sample.len());
        c.close(
            "the duration is derived",
            decoded.duration_seconds,
            sample.len() as f64 / 44_100.0,
            1e-12,
        );
        let mut worst = 0.0f64;
        for index in 0..200 {
            worst = worst.max((decoded.samples[index] - sample[index]).abs());
        }
        c.ok("the round trip is within 16-bit precision", worst < 0.0001);

        let clipping = read_wav(&write_wav(&[-2.0, -1.0, 0.0, 1.0, 2.0], DEFAULT_FORMAT).unwrap_or_default())
            .unwrap_or(DecodedWav {
                format: DEFAULT_FORMAT,
                samples: Vec::new(),
                duration_seconds: 0.0,
            });
        c.close("below full scale clamps to -1", clipping.samples.first().copied().unwrap_or(0.0), -1.0, 1e-9);
        c.close("negative full scale is exactly -1", clipping.samples.get(1).copied().unwrap_or(0.0), -1.0, 1e-4);
        c.close("silence is zero", clipping.samples.get(2).copied().unwrap_or(1.0), 0.0, 1e-9);
        c.close("positive full scale is 1", clipping.samples.get(3).copied().unwrap_or(0.0), 1.0, 1e-4);
        c.close("above full scale clamps to 1", clipping.samples.get(4).copied().unwrap_or(0.0), 1.0, 1e-9);

        let stereo = write_wav(
            &vec![0.0; 1000],
            WavFormat { sample_rate: 48_000, channels: 2, bits_per_sample: 16 },
        )
        .unwrap_or_default();
        c.eq_usize("stereo stores both channels", stereo.len(), 44 + 2000);
        c.close(
            "stereo duration counts frames, not samples",
            read_wav(&stereo).map(|d| d.duration_seconds).unwrap_or(0.0),
            500.0 / 48_000.0,
            1e-12,
        );

        let loud = meter(&sample, 0.0, 1200.0);
        c.close("the peak of a half-scale sine is 0.5", loud.peak, 0.5, 0.01);
        c.close("and it reads about -6 dBFS", loud.peak_db, -6.02, 0.05);
        c.close("the RMS of a sine is peak over root two", loud.rms, 0.354, 0.01);
        c.close("silence has no peak", meter(&sample, 1200.0, 3600.0).peak, 0.0, 1e-12);
        c.ok("an empty window is silent", meter(&[], 0.0, 0.0).peak_db.is_infinite());

        let gated = gate(&sample, -40.0, 64);
        c.ok("the loud section survives the gate", meter(&gated, 0.0, 1200.0).peak > 0.4);
        c.ok("the quiet tail is gated out", meter(&gated, 3700.0, 4800.0).peak < 0.0005);

        c.eq_usize(
            "one second of 8 kHz mono is 16000 bytes plus the header",
            estimate_bytes(1.0, WavFormat { sample_rate: 8000, channels: 1, bits_per_sample: 16 }).unwrap_or(0) as usize,
            16_044,
        );
        c.eq_usize("an empty recording is just the header", estimate_bytes(0.0, DEFAULT_FORMAT).unwrap_or(0) as usize, 44);
        c.ok("a negative duration is rejected", estimate_bytes(-1.0, DEFAULT_FORMAT).is_err());
        c.ok(
            "24-bit is refused rather than mislabelled",
            validate_format(WavFormat { sample_rate: 44_100, channels: 1, bits_per_sample: 24 }).is_err(),
        );
        c.ok(
            "an impossible rate is refused",
            validate_format(WavFormat { sample_rate: 100, channels: 1, bits_per_sample: 16 }).is_err(),
        );
        c.ok(
            "zero channels is refused",
            validate_format(WavFormat { sample_rate: 44_100, channels: 0, bits_per_sample: 16 }).is_err(),
        );
        c.ok("a truncated file is rejected", read_wav(&[0u8; 20]).is_err());
        c.ok(
            "a non-WAVE RIFF is rejected",
            read_wav(b"RIFF\0\0\0\0AVI \0\0\0\0").is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::AudioRecorderApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
