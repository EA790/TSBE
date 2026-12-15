//! Ported from `apps/media/ocr.ts`.
//!
//! A small recogniser for fixed-pitch glyphs: binarise, segment into connected
//! columns, then match each blob against a 5x7 font by Hamming distance. This is
//! the OCR a document scanner uses for a receipt or a form, not a handwriting
//! engine. Confidence is per character and aggregated by the weakest link.

use tsbe_core::feature::Checks;

pub const GLYPH_WIDTH: usize = 5;
pub const GLYPH_HEIGHT: usize = 7;

/// A 5x7 font, one 35-character string per glyph, '1' for ink.
pub const FONT: &[(char, &str)] = &[
    ('A', "01110100011000111111100011000110001"),
    ('B', "11110100011000111110100011000111110"),
    ('C', "01111100001000010000100001000001111"),
    ('D', "11110100011000110001100011000111110"),
    ('E', "11111100001000011110100001000011111"),
    ('F', "11111100001000011110100001000010000"),
    ('G', "01111100001000010111100011000101111"),
    ('H', "10001100011000111111100011000110001"),
    ('I', "11111001000010000100001000010011111"),
    ('J', "00111000100001000010000101001001100"),
    ('K', "10001100101010011000101001001010001"),
    ('L', "10000100001000010000100001000011111"),
    ('M', "10001110111010110101100011000110001"),
    ('N', "10001110011010110011100011000110001"),
    ('O', "01110100011000110001100011000101110"),
    ('P', "11110100011000111110100001000010000"),
    ('Q', "01110100011000110001101011001001101"),
    ('R', "11110100011000111110101001001010001"),
    ('S', "01111100001000001110000010000111110"),
    ('T', "11111001000010000100001000010000100"),
    ('U', "10001100011000110001100011000101110"),
    ('V', "10001100011000110001100010101000100"),
    ('W', "10001100011000110101101011010101010"),
    ('X', "10001100010101000100010101000110001"),
    ('Y', "10001100010101000100001000010000100"),
    ('Z', "11111000010001000100010001000011111"),
    ('0', "01110100011001110101110011000101110"),
    ('1', "00100011000010000100001000010001110"),
    ('2', "01110100010000100010001000100011111"),
    ('3', "11111000100010000010000011000101110"),
    ('4', "00010001100101010010111110001000010"),
    ('5', "11111100001111000001000011000101110"),
    ('6', "00110010001000011110100011000101110"),
    ('7', "11111000010001000100010000100001000"),
    ('8', "01110100011000101110100011000101110"),
    ('9', "01110100011000101111000010001001100"),
    (' ', "00000000000000000000000000000000000"),
    ('-', "00000000000000011111000000000000000"),
    ('.', "00000000000000000000000000110001100"),
];

fn glyph_rows(ch: char) -> &'static str {
    FONT.iter()
        .find(|(candidate, _)| *candidate == ch)
        .map(|(_, bits)| *bits)
        .unwrap_or("00000000000000000000000000000000000")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    /// 1 = ink, 0 = paper, one byte per pixel.
    pub pixels: Vec<u8>,
}

/// Otsu threshold: splits the histogram where between-class variance is greatest.
pub fn otsu_threshold(grey: &[u8]) -> u8 {
    if grey.is_empty() {
        return 128;
    }
    let mut histogram = [0u32; 256];
    for value in grey {
        histogram[*value as usize] += 1;
    }
    let total = grey.len() as f64;
    let mut sum = 0.0;
    for (level, count) in histogram.iter().enumerate() {
        sum += level as f64 * *count as f64;
    }

    let mut sum_background = 0.0;
    let mut weight_background = 0.0;
    let mut best = 0u8;
    let mut best_variance = -1.0f64;
    for level in 0..256 {
        weight_background += histogram[level] as f64;
        if weight_background == 0.0 {
            continue;
        }
        let weight_foreground = total - weight_background;
        if weight_foreground == 0.0 {
            break;
        }
        sum_background += level as f64 * histogram[level] as f64;
        let mean_background = sum_background / weight_background;
        let mean_foreground = (sum - sum_background) / weight_foreground;
        let variance =
            weight_background * weight_foreground * (mean_background - mean_foreground).powi(2);
        if variance > best_variance {
            best_variance = variance;
            best = level as u8;
        }
    }
    best
}

/// Dark ink on light paper becomes 1. Otsu returns the last level of the dark
/// class, so the test is `<=`: `<` would drop every pixel exactly on the
/// threshold, which for a two-level image is all the ink.
pub fn binarise(grey: &[u8], width: usize, height: usize) -> Result<Bitmap, String> {
    if grey.len() != width * height {
        return Err("the buffer does not match the frame size".to_string());
    }
    let threshold = otsu_threshold(grey);
    let pixels = grey
        .iter()
        .map(|value| if *value <= threshold { 1 } else { 0 })
        .collect();
    Ok(Bitmap {
        width,
        height,
        pixels,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct CharHit {
    pub ch: char,
    /// 1 - hamming/35, so a perfect match is 1.
    pub confidence: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OcrResult {
    pub text: String,
    pub characters: Vec<CharHit>,
    /// The weakest character's confidence.
    pub confidence: f64,
}

/// Hamming distance between a normalised 5x7 blob and a font glyph.
pub fn glyph_distance(blob: &[u8], ch: char) -> usize {
    let rows = glyph_rows(ch);
    let bits = rows.as_bytes();
    let mut distance = 0usize;
    for y in 0..GLYPH_HEIGHT {
        for x in 0..GLYPH_WIDTH {
            let ink = if blob[y * GLYPH_WIDTH + x] == 1 { 1 } else { 0 };
            let expected = if bits[y * GLYPH_WIDTH + x] == b'1' { 1 } else { 0 };
            if ink != expected {
                distance += 1;
            }
        }
    }
    distance
}

/// Scales a blob to 5x7 by nearest-neighbour, which is all a monospaced glyph needs.
pub fn normalise(bitmap: &Bitmap, x0: usize, y0: usize, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; GLYPH_WIDTH * GLYPH_HEIGHT];
    for y in 0..GLYPH_HEIGHT {
        for x in 0..GLYPH_WIDTH {
            let sx = x0 + ((x as f64 / GLYPH_WIDTH as f64) * w as f64).floor().min((w - 1) as f64) as usize;
            let sy = y0 + ((y as f64 / GLYPH_HEIGHT as f64) * h as f64).floor().min((h - 1) as f64) as usize;
            out[y * GLYPH_WIDTH + x] = bitmap.pixels.get(sy * bitmap.width + sx).copied().unwrap_or(0);
        }
    }
    out
}

/// Splits a bitmap into column ranges with any ink, merging 1-pixel gaps.
pub fn segment_columns(bitmap: &Bitmap, gap: usize) -> Vec<(usize, usize)> {
    let mut inked = vec![false; bitmap.width];
    for x in 0..bitmap.width {
        for y in 0..bitmap.height {
            if bitmap.pixels[y * bitmap.width + x] == 1 {
                inked[x] = true;
                break;
            }
        }
    }

    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    let mut blank = 0usize;
    for x in 0..=bitmap.width {
        let has = x < bitmap.width && inked[x];
        if has {
            if start.is_none() {
                start = Some(x);
            }
            blank = 0;
        } else if let Some(begin) = start {
            blank += 1;
            if blank > gap || x == bitmap.width {
                runs.push((begin, x - blank - begin + 1));
                start = None;
                blank = 0;
            }
        }
    }
    runs
}

/// Recognises a line of monospaced text.
pub fn recognise(bitmap: &Bitmap) -> OcrResult {
    let runs = segment_columns(bitmap, 1);
    let mut characters = Vec::new();
    for (x, w) in runs {
        // Vertically the glyph cell is the whole line, not the ink's tight
        // bounds: tight-cropping a dash then stretching it turns it into a block.
        let blob = normalise(bitmap, x, 0, w, bitmap.height);
        let mut best = ' ';
        let mut best_distance = f64::INFINITY;
        for (candidate, _) in FONT {
            let distance = glyph_distance(&blob, *candidate);
            if (distance as f64) < best_distance {
                best_distance = distance as f64;
                best = *candidate;
            }
        }
        characters.push(CharHit {
            ch: best,
            confidence: 1.0 - best_distance / (GLYPH_WIDTH * GLYPH_HEIGHT) as f64,
        });
    }
    let text: String = characters.iter().map(|hit| hit.ch).collect();
    let confidence = characters
        .iter()
        .map(|hit| hit.confidence)
        .fold(f64::INFINITY, f64::min);
    OcrResult {
        text,
        characters,
        confidence: if confidence.is_finite() { confidence } else { 0.0 },
    }
}

/// Renders a string into a bitmap using the same font, at a chosen scale.
pub fn render_line(text: &str, scale: usize, spacing: usize) -> Result<Bitmap, String> {
    if scale < 1 {
        return Err("scale must be at least one".to_string());
    }
    let glyph = GLYPH_WIDTH * scale;
    let width = (text.chars().count() * (glyph + spacing)).max(1);
    let height = GLYPH_HEIGHT * scale;
    let mut pixels = vec![0u8; width * height];
    for (i, ch) in text.chars().enumerate() {
        let bits = glyph_rows(ch).as_bytes().to_vec();
        let origin_x = i * (glyph + spacing);
        for y in 0..GLYPH_HEIGHT {
            for x in 0..GLYPH_WIDTH {
                if bits[y * GLYPH_WIDTH + x] != b'1' {
                    continue;
                }
                for dy in 0..scale {
                    for dx in 0..scale {
                        pixels[(y * scale + dy) * width + origin_x + x * scale + dx] = 1;
                    }
                }
            }
        }
    }
    Ok(Bitmap {
        width,
        height,
        pixels,
    })
}

/// Greyscale of a bitmap: ink is dark, paper is light, which is what a camera sees.
pub fn to_grey(bitmap: &Bitmap, ink: u8, paper: u8) -> Vec<u8> {
    bitmap
        .pixels
        .iter()
        .map(|value| if *value == 1 { ink } else { paper })
        .collect()
}

pub struct OcrApp;

impl crate::AppFeature for OcrApp {
    fn id(&self) -> u32 {
        3
    }
    fn key(&self) -> &'static str {
        "ocr"
    }
    fn name(&self) -> &'static str {
        "OCR"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["binarise", "otsuThreshold", "segmentColumns", "recognise", "renderLine", "glyphDistance"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Recognition is real for clean monospaced glyphs; the host supplies the camera frame."
    }
    fn run(&self, c: &mut Checks) {
        // Thresholds: a bimodal histogram splits between ink and paper.
        let mut grey = vec![0u8; 100];
        for value in grey.iter_mut().take(50) {
            *value = 20;
        }
        for value in grey.iter_mut().skip(50) {
            *value = 230;
        }
        let threshold = otsu_threshold(&grey);
        c.ok(
            "Otsu picks a threshold between the modes",
            threshold >= 20 && threshold < 230,
        );
        // The threshold belongs to the dark class, so ink on it must survive.
        c.eq_usize(
            "an ink pixel exactly on the threshold is kept",
            binarise(&grey, 10, 10).map(|b| b.pixels[0] as usize).unwrap_or(0),
            1,
        );

        let bitmap = render_line("HELLO", 3, 3).unwrap();
        c.ok(
            "a line renders to a bitmap",
            bitmap.width > 0 && bitmap.height > 0,
        );
        c.ok(
            "rendering produces ink",
            bitmap.pixels.iter().filter(|value| **value == 1).count() > 0,
        );

        let binary = binarise(&to_grey(&bitmap, 20, 235), bitmap.width, bitmap.height).unwrap();
        let runs = segment_columns(&binary, 1);
        c.eq_usize("five letters produce five column runs", runs.len(), 5);

        let result = recognise(&binary);
        c.eq_str("a clean line is recognised", &result.text, "HELLO");
        c.close("a perfect font match is fully confident", result.confidence, 1.0, 1e-9);
        c.eq_usize("each character reports a confidence", result.characters.len(), 5);

        // Mixed content, including digits and a dash.
        let mixed = render_line("AB-12", 2, 3).unwrap();
        let mixed_binary = binarise(&to_grey(&mixed, 20, 235), mixed.width, mixed.height).unwrap();
        c.eq_str(
            "digits and punctuation are recognised",
            &recognise(&mixed_binary).text,
            "AB-12",
        );

        // A single glyph match is exact and a distant glyph is worse.
        let a_bitmap = render_line("A", 3, 3).unwrap();
        let a_binary = binarise(&to_grey(&a_bitmap, 20, 235), a_bitmap.width, a_bitmap.height).unwrap();
        let a_blob = normalise(&a_binary, 0, 0, GLYPH_WIDTH * 3, GLYPH_HEIGHT * 3);
        c.ok("an A blob is close to the A glyph", glyph_distance(&a_blob, 'A') <= 2);
        c.ok(
            "and closer to A than to W",
            glyph_distance(&a_blob, 'W') > glyph_distance(&a_blob, 'A'),
        );

        // Confidence drops for a damaged glyph instead of silently lying.
        let mut damaged = bitmap.clone();
        for row in 0..GLYPH_HEIGHT {
            let at = row * 3 * damaged.width;
            damaged.pixels[at] ^= 1;
        }
        let damaged_result = recognise(&damaged);
        c.ok("a damaged glyph is less certain", damaged_result.confidence < 1.0);
        c.eq_usize("the character count is unchanged", damaged_result.text.chars().count(), 5);

        // An empty frame recognises as nothing rather than inventing text.
        let blank = binarise(&[255u8; 50 * 20], 50, 20).unwrap();
        c.eq_str("a blank frame has no characters", &recognise(&blank).text, "");
        c.close("and no confidence", recognise(&blank).confidence, 0.0, 1e-9);
        c.close(
            "an empty histogram falls back to mid grey",
            otsu_threshold(&[]) as f64,
            128.0,
            1e-9,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::OcrApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
