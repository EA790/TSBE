//! Ported from `apps/media/stt.ts`.
//!
//! The verifiable front half of a recogniser: framing, a radix-2 FFT, a mel
//! filterbank, MFCCs, energy VAD with an adaptive noise floor and DTW template
//! matching.

use std::f64::consts::PI;

use tsbe_core::feature::Checks;

/* --------------------------------------------------------------------- FFT */

/// In-place iterative radix-2 FFT over matching power-of-two buffers.
pub fn fft(re: &mut [f64], im: &mut [f64]) -> Result<(), String> {
    let n = re.len();
    if n != im.len() {
        return Err("re and im must be the same length".to_string());
    }
    if n == 0 || (n & (n - 1)) != 0 {
        return Err("the FFT length must be a power of two".to_string());
    }

    // Bit-reversal permutation.
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }

    let mut length = 2usize;
    while length <= n {
        let angle = -2.0 * PI / length as f64;
        let wr = angle.cos();
        let wi = angle.sin();
        let mut start = 0usize;
        while start < n {
            let mut cr = 1.0f64;
            let mut ci = 0.0f64;
            let half = length >> 1;
            for k in 0..half {
                let a = start + k;
                let b = a + half;
                let br = re[b] * cr - im[b] * ci;
                let bi = re[b] * ci + im[b] * cr;
                re[b] = re[a] - br;
                im[b] = im[a] - bi;
                re[a] += br;
                im[a] += bi;
                let next = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = next;
            }
            start += length;
        }
        length <<= 1;
    }
    Ok(())
}

/// Magnitude spectrum of the first half of an FFT, with a Hann window.
pub fn spectrum(samples: &[f32], fft_size: usize) -> Result<Vec<f64>, String> {
    if fft_size < 2 || (fft_size & (fft_size - 1)) != 0 {
        return Err("the FFT size must be a power of two".to_string());
    }
    let mut re = vec![0.0f64; fft_size];
    let mut im = vec![0.0f64; fft_size];
    let last = samples.len().min(fft_size);
    for i in 0..last {
        let window = 0.5 - 0.5 * (2.0 * PI * i as f64 / (fft_size - 1) as f64).cos();
        re[i] = samples[i] as f64 * window;
    }
    fft(&mut re, &mut im)?;
    let mut out = vec![0.0f64; fft_size / 2];
    for (k, slot) in out.iter_mut().enumerate() {
        *slot = re[k].hypot(im[k]);
    }
    Ok(out)
}

/// Frequency, in Hz, of a bin.
pub fn bin_frequency(bin: usize, sample_rate: f64, fft_size: usize) -> f64 {
    bin as f64 * sample_rate / fft_size as f64
}

/* --------------------------------------------------------------------- mel */

pub fn hz_to_mel(hz: f64) -> f64 {
    2595.0 * (1.0 + hz / 700.0).log10()
}

pub fn mel_to_hz(mel: f64) -> f64 {
    700.0 * (10f64.powf(mel / 2595.0) - 1.0)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MelBand {
    /// Inclusive lower bin.
    pub start: usize,
    /// Peak bin.
    pub centre: usize,
    /// Exclusive upper bin.
    pub end: usize,
}

/// Triangular mel filters between `low_hz` and `high_hz`, clamped to Nyquist.
pub fn mel_filterbank(
    bands: usize,
    fft_size: usize,
    sample_rate: f64,
    low_hz: f64,
    high_hz: f64,
) -> Result<Vec<MelBand>, String> {
    if bands < 1 {
        return Err("a filterbank needs at least one band".to_string());
    }
    let nyquist = sample_rate / 2.0;
    let high = high_hz.min(nyquist);
    if !(low_hz > 0.0) || !(high > low_hz) {
        return Err("the filter range must be positive and ordered".to_string());
    }

    let bin = |hz: f64| -> usize {
        let raw = (hz * fft_size as f64 / sample_rate).round();
        (raw as isize).clamp(0, fft_size as isize / 2 - 1) as usize
    };
    let low_mel = hz_to_mel(low_hz);
    let high_mel = hz_to_mel(high);
    let mut points = Vec::with_capacity(bands + 2);
    for i in 0..bands + 2 {
        let mel = low_mel + (high_mel - low_mel) * i as f64 / (bands + 1) as f64;
        points.push(bin(mel_to_hz(mel)));
    }

    let mut filters = Vec::with_capacity(bands);
    for i in 0..bands {
        let start = points[i];
        let centre = points[i + 1];
        let end = points[i + 2];
        // A degenerate filter would divide by zero when weighted.
        if end <= start || centre <= start || end <= centre {
            let safe = (start + 1).max(centre);
            filters.push(MelBand {
                start,
                centre: safe,
                end: (safe + 1).max(end),
            });
        } else {
            filters.push(MelBand { start, centre, end });
        }
    }
    Ok(filters)
}

/// Mel energies of a magnitude spectrum, one per filter.
pub fn mel_energies(magnitudes: &[f64], filters: &[MelBand]) -> Vec<f64> {
    let mut out = vec![0.0f64; filters.len()];
    for (index, filter) in filters.iter().enumerate() {
        let mut sum = 0.0f64;
        let mut k = filter.start;
        while k < filter.end && k < magnitudes.len() {
            let weight = if k <= filter.centre {
                (k - filter.start) as f64 / (filter.centre - filter.start).max(1) as f64
            } else {
                (filter.end - k) as f64 / (filter.end - filter.centre).max(1) as f64
            };
            sum += magnitudes[k] * weight;
            k += 1;
        }
        out[index] = sum;
    }
    out
}

/// Orthonormal DCT-II, the transform that decorrelates mel bands into cepstra.
pub fn dct(input: &[f64], coefficients: usize) -> Vec<f64> {
    let n = input.len();
    let mut out = vec![0.0f64; coefficients];
    for (k, slot) in out.iter_mut().enumerate() {
        let mut sum = 0.0f64;
        for (i, value) in input.iter().enumerate() {
            sum += value * (PI * k as f64 * (i as f64 + 0.5) / n as f64).cos();
        }
        *slot = sum * if k == 0 {
            (1.0 / n as f64).sqrt()
        } else {
            (2.0 / n as f64).sqrt()
        };
    }
    out
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MfccOptions {
    pub sample_rate: Option<f64>,
    pub fft_size: Option<usize>,
    pub bands: Option<usize>,
    pub coefficients: Option<usize>,
    pub low_hz: Option<f64>,
    pub high_hz: Option<f64>,
}

/// MFCCs for one frame; coefficient 0 is log energy and is dropped for matching.
pub fn mfcc(frame: &[f32], options: MfccOptions) -> Result<Vec<f64>, String> {
    let sample_rate = options.sample_rate.unwrap_or(16_000.0);
    let fft_size = options.fft_size.unwrap_or(512);
    let bands = options.bands.unwrap_or(26);
    let count = options.coefficients.unwrap_or(13);

    let magnitudes = spectrum(frame, fft_size)?;
    let filters = mel_filterbank(
        bands,
        fft_size,
        sample_rate,
        options.low_hz.unwrap_or(80.0),
        options.high_hz.unwrap_or(sample_rate / 2.0),
    )?;
    let energies = mel_energies(&magnitudes, &filters);
    let logged: Vec<f64> = energies
        .iter()
        .map(|energy| energy.max(1e-10).ln())
        .collect();
    Ok(dct(&logged, count))
}

/// Sliding frames with a hop; a partial final frame is dropped.
pub fn frame_signal(samples: &[f32], frame_size: usize, hop: usize) -> Result<Vec<Vec<f32>>, String> {
    if frame_size < 2 || hop < 1 {
        return Err("the frame size and hop must be positive".to_string());
    }
    let mut frames = Vec::new();
    let mut start = 0usize;
    while start + frame_size <= samples.len() {
        frames.push(samples[start..start + frame_size].to_vec());
        start += hop;
    }
    Ok(frames)
}

/// Root-mean-square level of a frame, in dBFS.
pub fn frame_db(frame: &[f32]) -> f64 {
    if frame.is_empty() {
        return f64::NEG_INFINITY;
    }
    let mut sum = 0.0f64;
    for value in frame {
        let sample = *value as f64;
        sum += sample * sample;
    }
    let rms = (sum / frame.len() as f64).sqrt();
    if rms == 0.0 {
        f64::NEG_INFINITY
    } else {
        20.0 * rms.log10()
    }
}

/* ---------------------------------------------------------------------- VAD */

#[derive(Clone, Debug, PartialEq)]
pub struct SpeechRegion {
    pub start_sample: usize,
    pub end_sample: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct VadOptions {
    pub frame_size: Option<usize>,
    pub hop: Option<usize>,
    /// dB above the estimated noise floor that counts as speech.
    pub margin_db: Option<f64>,
    /// Regions shorter than this are discarded as clicks.
    pub min_speech_ms: Option<f64>,
    /// Gaps shorter than this are bridged, so a word is not split mid-vowel.
    pub pad_ms: Option<f64>,
    pub sample_rate: Option<f64>,
}

impl Default for VadOptions {
    fn default() -> Self {
        Self {
            frame_size: None,
            hop: None,
            margin_db: None,
            min_speech_ms: None,
            pad_ms: None,
            sample_rate: None,
        }
    }
}

/// Energy VAD with an adaptive noise floor taken from the quietest tenth of frames.
pub fn detect_speech(samples: &[f32], options: VadOptions) -> Vec<SpeechRegion> {
    let sample_rate = options.sample_rate.unwrap_or(16_000.0);
    let frame_size = options.frame_size.unwrap_or(400);
    let hop = options.hop.unwrap_or(160);
    let margin = options.margin_db.unwrap_or(9.0);
    let min_speech = (((options.min_speech_ms.unwrap_or(120.0)) / 1000.0) * sample_rate).round() as usize;
    let pad = (((options.pad_ms.unwrap_or(60.0)) / 1000.0) * sample_rate).round() as usize;

    let mut levels: Vec<(usize, f64)> = Vec::new();
    let mut start = 0usize;
    while start + frame_size <= samples.len() {
        levels.push((start, frame_db(&samples[start..start + frame_size])));
        start += hop;
    }
    if levels.is_empty() {
        return Vec::new();
    }

    // Digital silence is -Infinity dB, which would be dropped by a finite filter.
    const SILENT_DB: f64 = -100.0;
    let mut levels_db: Vec<f64> = levels
        .iter()
        .map(|(_, db)| if db.is_finite() { *db } else { SILENT_DB })
        .collect();
    levels_db.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    let floor_index = (levels_db.len() as f64 * 0.1).floor() as usize;
    let floor = levels_db[floor_index.min(levels_db.len() - 1)];
    let threshold = floor + margin;

    let mut raw: Vec<SpeechRegion> = Vec::new();
    let mut open: Option<usize> = None;
    for (start, db) in &levels {
        let voiced = db.is_finite() && *db > threshold;
        if voiced && open.is_none() {
            open = Some(*start);
        }
        if !voiced && open.is_some() {
            raw.push(SpeechRegion {
                start_sample: open.unwrap_or(0),
                end_sample: *start + frame_size,
            });
            open = None;
        }
    }
    if let Some(start) = open {
        raw.push(SpeechRegion {
            start_sample: start,
            end_sample: samples.len(),
        });
    }

    // Bridge short gaps, then drop clicks.
    let mut bridged: Vec<SpeechRegion> = Vec::new();
    for region in raw {
        match bridged.last_mut() {
            Some(previous) if region.start_sample.saturating_sub(previous.end_sample) <= pad => {
                previous.end_sample = region.end_sample;
            }
            _ => bridged.push(region),
        }
    }
    bridged
        .into_iter()
        .filter(|region| region.end_sample - region.start_sample >= min_speech)
        .collect()
}

/// The longest speech region, which is the utterance to transcribe.
pub fn longest_region(regions: &[SpeechRegion]) -> Option<SpeechRegion> {
    let mut best: Option<SpeechRegion> = None;
    for region in regions {
        let better = match &best {
            None => true,
            Some(current) => {
                region.end_sample - region.start_sample
                    > current.end_sample - current.start_sample
            }
        };
        if better {
            best = Some(region.clone());
        }
    }
    best
}

/* ---------------------------------------------------------------------- DTW */

/// Dynamic time warping distance between two MFCC sequences, with a Sakoe-Chiba band.
pub fn dtw(a: &[Vec<f64>], b: &[Vec<f64>], band: f64) -> f64 {
    if a.is_empty() || b.is_empty() {
        return f64::INFINITY;
    }
    let n = a.len();
    let m = b.len();
    let window = ((n as isize - m as isize).unsigned_abs() + 1)
        .max((n.max(m) as f64 * band).round() as usize);
    let cost = |i: usize, j: usize| -> f64 {
        let left = &a[i];
        let right = &b[j];
        let length = left.len().min(right.len());
        let mut sum = 0.0f64;
        // Skip coefficient 0: it is frame energy, which the VAD already handled.
        for k in 1..length {
            let delta = left[k] - right[k];
            sum += delta * delta;
        }
        (sum / (length as f64 - 1.0).max(1.0)).sqrt()
    };

    let mut previous = vec![f64::INFINITY; m + 1];
    let mut current = vec![f64::INFINITY; m + 1];
    previous[0] = 0.0;
    for i in 1..=n {
        current.iter_mut().for_each(|slot| *slot = f64::INFINITY);
        let low = (i as isize - window as isize).max(1) as usize;
        let high = (i + window).min(m);
        if low <= high {
            for j in low..=high {
                let best = previous[j].min(previous[j - 1]).min(current[j - 1]);
                current[j] = cost(i - 1, j - 1) + best;
            }
        }
        std::mem::swap(&mut previous, &mut current);
    }
    let distance = previous[m];
    if distance.is_finite() {
        distance / n.max(m) as f64
    } else {
        f64::INFINITY
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AudioTemplate {
    pub word: String,
    pub frames: Vec<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Recognition {
    pub word: String,
    /// Lower is better.
    pub distance: f64,
    /// True when the best match is close enough and clearly ahead of the runner-up.
    pub confident: bool,
}

/// Nearest template by DTW, with a confidence margin against the runner-up.
pub fn recognise(
    frames: &[Vec<f64>],
    templates: &[AudioTemplate],
    margin: f64,
) -> Option<Recognition> {
    if frames.is_empty() || templates.is_empty() {
        return None;
    }
    let mut scores: Vec<(String, f64)> = templates
        .iter()
        .map(|template| (template.word.clone(), dtw(frames, &template.frames, 0.3)))
        .collect();
    scores.sort_by(|left, right| left.1.partial_cmp(&right.1).unwrap_or(std::cmp::Ordering::Equal));
    let (word, distance) = scores[0].clone();
    let runner_up = scores.get(1).map(|(_, value)| *value);
    let confident = distance.is_finite()
        && runner_up.map(|value| value - distance > margin).unwrap_or(true);
    Some(Recognition { word, distance, confident })
}

/* ------------------------------------------------------------------ fixture */

const RATE: f64 = 16_000.0;

/// A formant-ish vowel: a carrier at `f0` with two resonances, plus a fade.
pub fn vowel(f0: f64, formants: [f64; 2], ms: f64, amplitude: f64) -> Vec<f32> {
    let count = ((ms / 1000.0) * RATE).round() as usize;
    let mut out = vec![0.0f32; count];
    for (i, slot) in out.iter_mut().enumerate() {
        let t = i as f64 / RATE;
        let value = (2.0 * PI * f0 * t).sin() * 0.5
            + (2.0 * PI * formants[0] * t).sin() * 0.3
            + (2.0 * PI * formants[1] * t).sin() * 0.2;
        let edge = ((i.min(count - 1 - i) as f64) / (0.01 * RATE)).min(1.0);
        *slot = (value * amplitude * edge) as f32;
    }
    out
}

pub fn silence(ms: f64) -> Vec<f32> {
    vec![0.0f32; ((ms / 1000.0) * RATE).round() as usize]
}

/// Two distinguishable "words" separated by silence.
pub fn utterance() -> Vec<f32> {
    let mut out = silence(150.0);
    out.extend(vowel(120.0, [700.0, 1200.0], 260.0, 0.5));
    out.extend(silence(140.0));
    out.extend(vowel(110.0, [300.0, 2300.0], 300.0, 0.5));
    out.extend(silence(150.0));
    out
}

fn code(result: Result<(), String>) -> &'static str {
    if result.is_err() { "err" } else { "ok" }
}

pub struct SttApp;

impl crate::AppFeature for SttApp {
    fn id(&self) -> u32 { 23 }
    fn key(&self) -> &'static str { "stt" }
    fn name(&self) -> &'static str { "Speech to Text" }
    fn group(&self) -> &'static str { "media" }
    fn api(&self) -> &'static [&'static str] {
        &["fft", "spectrum", "melFilterbank", "mfcc", "detectSpeech", "dtw", "recognise"]
    }
    fn requires(&self) -> &'static [&'static str] { &["media"] }
    fn simulated(&self) -> bool { true }
    fn note(&self) -> &'static str {
        "FFT, MFCC, endpointing and DTW matching are real; the acoustic model comes from the host."
    }
    fn run(&self, c: &mut Checks) {
        // FFT against a known transform: a bin-centred cosine has one bin of energy.
        let size = 64usize;
        let mut re = vec![0.0f64; size];
        let mut im = vec![0.0f64; size];
        for (i, slot) in re.iter_mut().enumerate() {
            *slot = (2.0 * PI * 5.0 * i as f64 / size as f64).cos();
        }
        if fft(&mut re, &mut im).is_ok() {
            c.close(
                "a unit cosine puts its energy in its own bin",
                re[5].hypot(im[5]),
                size as f64 / 2.0,
                1e-6,
            );
            c.close(
                "and nothing in the neighbouring bin",
                re[6].hypot(im[6]),
                0.0,
                1e-6,
            );
        }

        // Parseval: energy is preserved by the transform.
        let mut random = vec![0.0f64; 32];
        let mut random_im = vec![0.0f64; 32];
        let mut time_energy = 0.0f64;
        for (i, slot) in random.iter_mut().enumerate() {
            *slot = (i as f64 * 1.7).sin() + 0.3 * (i as f64 * 0.4).cos();
            time_energy += *slot * *slot;
        }
        if fft(&mut random, &mut random_im).is_ok() {
            let mut frequency_energy = 0.0f64;
            for k in 0..32 {
                frequency_energy += random[k] * random[k] + random_im[k] * random_im[k];
            }
            c.close(
                "Parseval holds: energy is conserved",
                frequency_energy / 32.0,
                time_energy,
                1e-9,
            );
        }
        c.eq_str(
            "a non-power-of-two length is rejected",
            code(fft(&mut vec![0.0; 6], &mut vec![0.0; 6])),
            "err",
        );
        c.eq_str(
            "mismatched array lengths are rejected",
            code(fft(&mut vec![0.0; 8], &mut vec![0.0; 4])),
            "err",
        );

        // Spectrum: a 1 kHz tone peaks near its bin.
        let tone: Vec<f32> = (0..512)
            .map(|i| ((2.0 * PI * 1000.0 * i as f64) / RATE).sin() as f32 * 0.9)
            .collect();
        let magnitudes = spectrum(&tone, 512).unwrap_or_default();
        let mut peak_bin = 0usize;
        for k in 1..magnitudes.len() {
            if magnitudes[k] > magnitudes[peak_bin] {
                peak_bin = k;
            }
        }
        c.ok(
            "the tone is found at its own frequency",
            (bin_frequency(peak_bin, RATE, 512) - 1000.0).abs() <= RATE / 512.0 + 1.0,
        );
        c.eq_usize(
            "a real spectrum has half as many bins as samples",
            magnitudes.len(),
            256,
        );
        c.eq_str(
            "a non-power-of-two FFT size is rejected",
            code(spectrum(&tone, 500).map(|_| ())),
            "err",
        );

        // Mel scale round-trips and is monotonic.
        c.close("the mel scale round-trips", mel_to_hz(hz_to_mel(1000.0)), 1000.0, 1e-6);
        c.ok("mel is monotonic", hz_to_mel(2000.0) > hz_to_mel(1000.0));
        c.close("1 kHz is about 1000 mel", hz_to_mel(1000.0), 999.99, 0.05);

        // Filterbank: ordered, covering, and inside Nyquist.
        let filters = mel_filterbank(26, 512, RATE, 80.0, RATE / 2.0).unwrap_or_default();
        c.eq_usize("one filter per band", filters.len(), 26);
        c.ok(
            "filters are ordered by frequency",
            filters
                .iter()
                .enumerate()
                .all(|(i, filter)| i == 0 || filter.start >= filters[i - 1].start),
        );
        c.ok("no filter is degenerate", filters.iter().all(|filter| filter.end > filter.start));
        c.ok(
            "filters stay inside the spectrum",
            filters.last().map(|filter| filter.end <= 256).unwrap_or(false),
        );
        c.eq_str(
            "a zero-band filterbank is rejected",
            code(mel_filterbank(0, 512, RATE, 80.0, RATE / 2.0).map(|_| ())),
            "err",
        );
        c.eq_str(
            "a zero low frequency is rejected",
            code(mel_filterbank(10, 512, RATE, 0.0, RATE / 2.0).map(|_| ())),
            "err",
        );

        // DCT: a constant input has all its energy in coefficient 0.
        let constant = vec![2.0f64; 26];
        let coefficients = dct(&constant, 13);
        c.ok(
            "the DC coefficient carries a constant",
            coefficients.first().map(|value| value.abs() > 5.0).unwrap_or(false),
        );
        c.close(
            "and the next coefficient is zero",
            coefficients.get(1).copied().unwrap_or(-1.0),
            0.0,
            1e-9,
        );

        // MFCCs are finite and mostly non-zero.
        let frame = vowel(120.0, [700.0, 1200.0], 30.0, 0.5);
        let features = mfcc(
            &frame,
            MfccOptions {
                sample_rate: Some(RATE),
                fft_size: Some(512),
                bands: Some(26),
                coefficients: Some(13),
                low_hz: None,
                high_hz: None,
            },
        )
        .unwrap_or_default();
        c.eq_usize("the requested coefficient count is returned", features.len(), 13);
        c.ok(
            "every coefficient is finite",
            features.iter().all(|value| value.is_finite()),
        );
        c.ok(
            "the shape coefficients are not all zero",
            features.iter().skip(1).any(|value| value.abs() > 1e-3),
        );
        c.eq_usize(
            "the coefficient count is configurable",
            mfcc(
                &frame,
                MfccOptions { coefficients: Some(20), ..Default::default() },
            )
            .map(|values| values.len())
            .unwrap_or(0),
            20,
        );

        // Framing.
        let frames = frame_signal(&vec![0.0f32; 1000], 400, 160).unwrap_or_default();
        c.eq_usize("a thousand samples at hop 160 hold four full frames", frames.len(), 4);
        c.eq_usize("each frame is the frame size", frames.first().map(Vec::len).unwrap_or(0), 400);
        c.eq_usize(
            "a signal shorter than a frame yields none",
            frame_signal(&vec![0.0f32; 100], 400, 160).map(|f| f.len()).unwrap_or(0),
            0,
        );
        c.eq_str(
            "a zero frame size is rejected",
            code(frame_signal(&vec![0.0f32; 10], 0, 1).map(|_| ())),
            "err",
        );

        // VAD: two bursts separated by silence are two regions.
        let speech = utterance();
        let regions = detect_speech(
            &speech,
            VadOptions {
                sample_rate: Some(RATE),
                frame_size: Some(400),
                hop: Some(160),
                min_speech_ms: Some(80.0),
                pad_ms: Some(40.0),
                margin_db: None,
            },
        );
        c.eq_usize("two bursts of speech are separated", regions.len(), 2);
        c.ok(
            "regions are in time order",
            regions.windows(2).all(|pair| pair[0].start_sample < pair[1].start_sample),
        );
        c.ok(
            "a region ends inside the signal",
            regions.last().map(|region| region.end_sample <= speech.len()).unwrap_or(false),
        );
        c.eq_usize(
            "a silent second has no speech",
            detect_speech(&vec![0.0f32; 16_000], VadOptions { sample_rate: Some(RATE), ..Default::default() }).len(),
            0,
        );
        c.eq_usize(
            "an empty buffer has no speech",
            detect_speech(&[], VadOptions { sample_rate: Some(RATE), ..Default::default() }).len(),
            0,
        );
        let longest = longest_region(&regions);
        c.ok(
            "the longest region is the longer word",
            longest
                .as_ref()
                .map(|region| region.end_sample - region.start_sample >= 300 * 16)
                .unwrap_or(false),
        );
        c.ok("no regions means no utterance", longest_region(&[]).is_none());
        // A click is not speech.
        let mut click = vec![0.0f32; 16_000];
        for slot in click.iter_mut().take(320).skip(300) {
            *slot = 0.9;
        }
        c.eq_usize(
            "a 20 ms click is discarded",
            detect_speech(
                &click,
                VadOptions { sample_rate: Some(RATE), min_speech_ms: Some(100.0), ..Default::default() },
            )
            .len(),
            0,
        );

        // DTW: identical, warped and different.
        let mfcc_frame = |f: &Vec<f32>| {
            mfcc(
                f,
                MfccOptions {
                    sample_rate: Some(RATE),
                    fft_size: Some(512),
                    coefficients: Some(13),
                    ..Default::default()
                },
            )
            .unwrap_or_default()
        };
        let prefix = &utterance()[..4000];
        let first: Vec<Vec<f64>> = frame_signal(prefix, 512, 256)
            .unwrap_or_default()
            .iter()
            .map(mfcc_frame)
            .collect();
        c.close("a sequence is at zero distance from itself", dtw(&first, &first, 0.3), 0.0, 1e-12);
        // A stretched sequence should warp back to nearly zero.
        let mut stretched: Vec<Vec<f64>> = Vec::new();
        for item in &first {
            stretched.push(item.clone());
            stretched.push(item.clone());
        }
        c.ok(
            "a time-stretched repeat matches closely",
            dtw(&first, &stretched, 0.5) < 0.5,
        );
        let other: Vec<Vec<f64>> = frame_signal(&vowel(110.0, [300.0, 2300.0], 60.0, 0.5), 512, 256)
            .unwrap_or_default()
            .iter()
            .map(mfcc_frame)
            .collect();
        c.ok(
            "a different sound is further away",
            dtw(&first, &other, 0.3) > dtw(&first, &first, 0.3),
        );
        c.ok(
            "an empty sequence cannot match",
            dtw(&[], &first, 0.3).is_infinite(),
        );

        // Recognition picks the right template and reports confidence.
        let templates = [
            AudioTemplate { word: "alpha".to_string(), frames: first.clone() },
            AudioTemplate { word: "bravo".to_string(), frames: other.clone() },
        ];
        let matched = recognise(&first, &templates, 0.35);
        c.eq_str(
            "the nearest template is selected",
            matched.as_ref().map(|m| m.word.as_str()).unwrap_or(""),
            "alpha",
        );
        c.ok(
            "a clear winner is reported as confident",
            matched.as_ref().map(|m| m.confident).unwrap_or(false),
        );
        c.ok(
            "no templates means no answer",
            recognise(&first, &[], 0.35).is_none(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::SttApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
