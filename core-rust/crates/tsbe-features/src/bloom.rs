//! Bloom (bright pass, separable blur), ported from `games/three/bloom.ts`.
//!
//! Buffers are `f32` like the TypeScript `Float32Array`s, while the arithmetic
//! runs in `f64` and is rounded back on write, so tolerances match the original
//! exactly.

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct ImageBuffer {
    pub data: Vec<f32>,
    pub width: usize,
    pub height: usize,
}

impl ImageBuffer {
    pub fn new(values: &[f64], width: usize, height: usize) -> Self {
        ImageBuffer {
            data: values.iter().map(|v| *v as f32).collect(),
            width,
            height,
        }
    }

    fn from_f32(data: Vec<f32>, width: usize, height: usize) -> Self {
        ImageBuffer { data, width, height }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct BloomOptions {
    pub threshold: f64,
    pub knee: f64,
    pub intensity: f64,
    pub radius: usize,
    pub levels: usize,
}

impl Default for BloomOptions {
    fn default() -> Self {
        BloomOptions { threshold: 0.8, knee: 0.2, intensity: 0.8, radius: 4, levels: 3 }
    }
}

fn assert_image_buffer(buffer: &ImageBuffer) -> Result<(), String> {
    if buffer.width < 1 || buffer.height < 1 {
        return Err("a buffer needs a size".to_string());
    }
    if buffer.data.len() != buffer.width * buffer.height {
        return Err(format!(
            "buffer holds {} values for {}x{}",
            buffer.data.len(),
            buffer.width,
            buffer.height
        ));
    }
    Ok(())
}

/// Separable gaussian weights, normalised to sum to one.
pub fn gaussian_kernel(radius: f64) -> Vec<f32> {
    let r = (radius.floor() as usize).max(1);
    let sigma = r as f64 / 2.0;
    let mut out = vec![0.0f32; r * 2 + 1];
    let mut total = 0.0f64;
    for i in -(r as i32)..=(r as i32) {
        let w = (-((i * i) as f64) / (2.0 * sigma * sigma)).exp();
        out[(i + r as i32) as usize] = w as f32;
        total += w;
    }
    for value in out.iter_mut() {
        *value = (*value as f64 / total) as f32;
    }
    out
}

fn at(buffer: &ImageBuffer, x: i64, y: i64) -> f64 {
    let cx = if x < 0 { 0 } else if x >= buffer.width as i64 { buffer.width - 1 } else { x as usize };
    let cy = if y < 0 { 0 } else if y >= buffer.height as i64 { buffer.height - 1 } else { y as usize };
    buffer.data[cy * buffer.width + cx] as f64
}

#[derive(Clone, Debug)]
pub struct Bloom {
    pub threshold: f64,
    pub knee: f64,
    pub intensity: f64,
    pub radius: usize,
    pub levels: usize,
}

impl Bloom {
    pub fn new(options: BloomOptions) -> Self {
        Bloom {
            threshold: options.threshold,
            knee: options.knee.max(0.0),
            intensity: options.intensity.max(0.0),
            radius: options.radius.max(1),
            levels: options.levels.max(1),
        }
    }

    /// Bright pass with a soft knee.
    pub fn bright_pass(&self, source: &ImageBuffer) -> Result<Vec<f32>, String> {
        assert_image_buffer(source)?;
        let knee = self.knee.max(1e-6);
        let out = source
            .data
            .iter()
            .map(|v| {
                let value = *v as f64;
                let soft = clamp01((value - self.threshold + knee) / (2.0 * knee));
                let weight = soft.min(1.0) * soft.min(1.0);
                ((value - self.threshold).max(0.0) * weight) as f32
            })
            .collect();
        Ok(out)
    }

    /// Horizontal then vertical gaussian pass, clamped at the borders.
    pub fn blur(&self, source: &ImageBuffer) -> Result<Vec<f32>, String> {
        assert_image_buffer(source)?;
        let kernel = gaussian_kernel(self.radius as f64);
        let r = (kernel.len() - 1) / 2;
        let mut horizontal = vec![0.0f32; source.data.len()];
        for y in 0..source.height {
            for x in 0..source.width {
                let mut sum = 0.0;
                for k in 0..kernel.len() {
                    sum += at(source, x as i64 + k as i64 - r as i64, y as i64) * kernel[k] as f64;
                }
                horizontal[y * source.width + x] = sum as f32;
            }
        }
        let mid = ImageBuffer::from_f32(horizontal, source.width, source.height);
        let mut out = vec![0.0f32; source.data.len()];
        for y in 0..source.height {
            for x in 0..source.width {
                let mut sum = 0.0;
                for k in 0..kernel.len() {
                    sum += at(&mid, x as i64, y as i64 + k as i64 - r as i64) * kernel[k] as f64;
                }
                out[y * source.width + x] = sum as f32;
            }
        }
        Ok(out)
    }

    /// Half-resolution copy (box average of each 2x2 block).
    pub fn downscale(&self, source: &ImageBuffer) -> Result<ImageBuffer, String> {
        assert_image_buffer(source)?;
        if source.width < 2 && source.height < 2 {
            return Err("buffer is already minimal".to_string());
        }
        let width = (source.width / 2).max(1);
        let height = (source.height / 2).max(1);
        let mut data = vec![0.0f32; width * height];
        for y in 0..height {
            for x in 0..width {
                let sum = at(source, (x * 2) as i64, (y * 2) as i64)
                    + at(source, (x * 2 + 1) as i64, (y * 2) as i64)
                    + at(source, (x * 2) as i64, (y * 2 + 1) as i64)
                    + at(source, (x * 2 + 1) as i64, (y * 2 + 1) as i64);
                data[y * width + x] = (sum / 4.0) as f32;
            }
        }
        Ok(ImageBuffer::from_f32(data, width, height))
    }

    /// `base + intensity * bloom`, clamped.
    pub fn composite(&self, base: &ImageBuffer, bloom: &[f32]) -> Result<Vec<f32>, String> {
        assert_image_buffer(base)?;
        if bloom.len() != base.data.len() {
            return Err("bloom and base must match".to_string());
        }
        Ok(base
            .data
            .iter()
            .zip(bloom.iter())
            .map(|(b, l)| clamp01(*b as f64 + *l as f64 * self.intensity) as f32)
            .collect())
    }

    /// Full chain: bright pass, blurred at each level, summed, composited.
    pub fn apply(&self, base: &ImageBuffer) -> Result<Vec<f32>, String> {
        assert_image_buffer(base)?;
        let mut bright = ImageBuffer::from_f32(
            self.bright_pass(base)?,
            base.width,
            base.height,
        );
        let mut glow = vec![0.0f32; base.data.len()];
        for level in 0..self.levels {
            let blurred = self.blur(&bright)?;
            let weight = 1.0 / (level as f64 + 1.0);
            if blurred.len() == glow.len() {
                for (i, value) in glow.iter_mut().enumerate() {
                    *value = (*value as f64 + blurred[i] as f64 * weight) as f32;
                }
            }
            if bright.width < 2 || bright.height < 2 {
                break;
            }
            bright = self.downscale(&bright)?;
            bright = ImageBuffer::from_f32(self.bright_pass(&bright)?, bright.width, bright.height);
        }
        self.composite(base, &glow)
    }
}

fn buffer(values: &[f64], width: usize, height: usize) -> ImageBuffer {
    ImageBuffer::new(values, width, height)
}

pub struct BloomFeature;

impl Feature for BloomFeature {
    fn key(&self) -> &'static str {
        "bloom"
    }
    fn name(&self) -> &'static str {
        "Bloom (bright pass, blur)"
    }
    fn id(&self) -> u32 {
        59
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Bloom.brightPass", "blur", "downscale", "composite", "apply"]
    }

    fn run(&self, c: &mut Checks) {
        let bloom = Bloom::new(BloomOptions {
            threshold: 0.8,
            knee: 0.2,
            intensity: 0.5,
            radius: 2,
            levels: 2,
        });
        let dark = buffer(&[0.2, 0.5, 0.7], 3, 1);
        let bright = bloom.bright_pass(&dark).unwrap();
        c.close("dark pixels do not bloom", bright[0] as f64, 0.0, 1e-12);
        c.close("mid pixels stay under the knee", bright[1] as f64, 0.0, 1e-12);
        c.close("just below the threshold is dark", bright[2] as f64, 0.0, 1e-12);

        let hot = bloom.bright_pass(&buffer(&[1.0, 2.0], 2, 1)).unwrap();
        c.ok("bright pixels bloom", hot[0] > 0.0);
        c.ok("brighter pixels bloom more", hot[1] > hot[0]);

        // A constant field stays constant through the blur.
        let flat = buffer(&[0.5; 9], 3, 3);
        for v in bloom.blur(&flat).unwrap() {
            c.close("blurring a constant changes nothing", v as f64, 0.5, 1e-6);
        }

        // A single hot texel spreads to its neighbours and dims at the centre.
        let delta_values: Vec<f64> = (0..81).map(|i| if i == 40 { 1.0 } else { 0.0 }).collect();
        let spread = bloom.blur(&buffer(&delta_values, 9, 9)).unwrap();
        c.ok(
            "blur spreads sideways",
            spread[39] > 0.0 && spread[31] > 0.0,
        );
        c.ok("blur dims the peak", spread[40] < 1.0);
        let total_after: f64 = spread.iter().map(|v| *v as f64).sum();
        c.close("blur conserves energy away from the border", total_after, 1.0, 1e-5);

        // Downscale halves the dimensions and averages.
        let quad = buffer(&[1.0, 3.0, 5.0, 7.0, 2.0, 4.0, 6.0, 8.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0, 9.0], 4, 4);
        let half = bloom.downscale(&quad).unwrap();
        c.close("downscale halves width", half.width as f64, 2.0, 1e-12);
        c.close("downscale halves height", half.height as f64, 2.0, 1e-12);
        c.close("downscale averages the first 2x2 block", half.data[0] as f64, 2.5, 1e-6);
        c.close("the last block averages too", half.data[3] as f64, 9.0, 1e-6);

        // Composite adds the glow and clamps.
        let base = buffer(&[0.1, 0.9], 2, 1);
        let composed = bloom.composite(&base, &[0.2, 0.4]).unwrap();
        c.close("composite adds scaled bloom", composed[0] as f64, 0.2, 1e-6);
        c.close("composite clamps to one", composed[1] as f64, 1.0, 1e-9);

        // Full chain leaves the image at least as bright and extends highlights.
        let image_values: Vec<f64> = (0..49).map(|i| if i == 24 { 1.0 } else { 0.0 }).collect();
        let image = buffer(&image_values, 7, 7);
        let applied = bloom.apply(&image).unwrap();
        c.ok("apply preserves the buffer shape", applied.len() == image.data.len());
        c.ok("the hot centre stays bright", applied[24] >= 1.0);
        c.ok("the glow reaches a neighbouring pixel", applied[23] > 0.0);
        c.close("pixels beyond the radius stay black", applied[0] as f64, 0.0, 1e-12);

        // Zero intensity disables the effect.
        let off = Bloom::new(BloomOptions { intensity: 0.0, ..BloomOptions::default() });
        c.close(
            "zero intensity adds nothing",
            off.apply(&image).unwrap()[23] as f64,
            0.0,
            1e-12,
        );

        c.ok(
            "mismatched buffer sizes are rejected",
            bloom
                .blur(&ImageBuffer { data: vec![0.0; 3], width: 2, height: 2 })
                .is_err(),
        );

        let kernel = gaussian_kernel(2.0);
        let total: f64 = kernel.iter().map(|v| *v as f64).sum();
        c.close("the kernel is normalised", total, 1.0, 1e-6);
        c.ok("the kernel peaks at the centre", kernel[2] > kernel[0]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::BloomFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
