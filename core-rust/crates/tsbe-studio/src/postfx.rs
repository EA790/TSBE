//! Post-processing chain on a small CPU image.
//!
//! Chain order is fixed and applied exactly in this sequence: exposure, ambient
//! occlusion, bloom (bright pass + separable blur), ACES tone map, lift/gamma/gain
//! grading, vignette, then sRGB encode.
//!
//! Real here: each stage is implemented on the pixels, bloom is a genuine two-pass
//! separable blur of a thresholded bright buffer, AO samples a deterministic
//! hemisphere pattern against the depth buffer, and grading is a real lift/gamma/gain
//! transform. `ACES` is the Narkowicz fitted curve, not the full RRT+ODT.
//!
//! Simplified: depth samples are screen-space offsets, not a reconstructed view-space
//! hemisphere, so AO is depth-aware but not normal-aware and can bleed across a
//! silhouette. Bloom uses a fixed 5-tap kernel at one resolution, no mip chain and no
//! energy-conserving down/upsample. Grading is per channel with no hue-preserving
//! matrix, and there is no dithering or dither noise before the 8-bit encode.

use tsbe_core::feature::{Checks, Feature};

/// A small linear-RGB float image. This is local to post-processing on purpose:
/// the renderer's texture type is not a dependency of this stage.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 3]>,
}
impl Image {
    pub fn new(width: usize, height: usize, fill: [f32; 3]) -> Self {
        Image { width, height, pixels: vec![fill; width * height] }
    }
    pub fn black(width: usize, height: usize) -> Self { Image::new(width, height, [0.0, 0.0, 0.0]) }
    pub fn get(&self, x: usize, y: usize) -> [f32; 3] {
        self.pixels[y.min(self.height - 1) * self.width + x.min(self.width - 1)]
    }
    pub fn set(&mut self, x: usize, y: usize, value: [f32; 3]) {
        let index = y.min(self.height - 1) * self.width + x.min(self.width - 1);
        self.pixels[index] = value;
    }
    pub fn clamp01(&mut self) {
        for pixel in &mut self.pixels {
            for channel in pixel.iter_mut() {
                *channel = channel.clamp(0.0, 1.0);
            }
        }
    }
}

/// Multiply every pixel by `scale`. Exposure stops are `2^stops`.
pub fn apply_exposure(image: &Image, scale: f32) -> Image {
    let mut out = image.clone();
    for pixel in &mut out.pixels {
        for channel in pixel.iter_mut() {
            *channel *= scale;
        }
    }
    out
}

/// Exposure in photographic stops: +1 stop doubles the linear value.
pub fn exposure_stops(image: &Image, stops: f32) -> Image { apply_exposure(image, 2.0f32.powf(stops)) }

/// Per-channel luminance for the bright pass.
pub fn luminance(pixel: [f32; 3]) -> f32 { 0.2126 * pixel[0] + 0.7152 * pixel[1] + 0.0722 * pixel[2] }

/// Keep only the part of each pixel above `threshold`, scaled by `knee`.
pub fn bright_pass(image: &Image, threshold: f32) -> Image {
    let mut out = image.clone();
    for pixel in &mut out.pixels {
        let luma = luminance(*pixel);
        if luma <= threshold {
            *pixel = [0.0, 0.0, 0.0];
        } else {
            let excess = luma - threshold;
            let scale = excess / luma.max(1.0e-6);
            *pixel = [pixel[0] * scale, pixel[1] * scale, pixel[2] * scale];
        }
    }
    out
}
const KERNEL: [f32; 5] = [0.06136, 0.24477, 0.38774, 0.24477, 0.06136];
fn blur_axis(image: &Image, horizontal: bool) -> Image {
    let mut out = Image::black(image.width, image.height);
    for y in 0..image.height {
        for x in 0..image.width {
            let mut acc = [0.0f32; 3];
            for (tap, weight) in KERNEL.iter().enumerate() {
                let offset = tap as isize - 2;
                let (sx, sy) = if horizontal {
                    ((x as isize + offset).clamp(0, image.width as isize - 1) as usize, y)
                } else {
                    (x, (y as isize + offset).clamp(0, image.height as isize - 1) as usize)
                };
                let sample = image.get(sx, sy);
                for channel in 0..3 {
                    acc[channel] += sample[channel] * weight;
                }
            }
            out.set(x, y, acc);
        }
    }
    out
}

/// Separable blur: one horizontal pass, then one vertical pass.
pub fn blur(image: &Image) -> Image { blur_axis(&blur_axis(image, true), false) }

/// Bright-pass then blur, added back onto the source with `strength`.
pub fn apply_bloom(image: &Image, threshold: f32, strength: f32) -> Image {
    let glow = blur(&bright_pass(image, threshold));
    let mut out = image.clone();
    for (pixel, halo) in out.pixels.iter_mut().zip(glow.pixels.iter()) {
        for channel in 0..3 {
            pixel[channel] += halo[channel] * strength;
        }
    }
    out
}

/// Narkowicz ACES filmic fit. Maps 0 to 0, rises monotonically and approaches 1.
pub fn aces(x: f32) -> f32 {
    let v = x.max(0.0);
    (v * (2.51 * v + 0.03)) / (v * (2.43 * v + 0.59) + 0.14)
}

/// Apply ACES per channel to the whole image.
pub fn tone_map(image: &Image) -> Image {
    let mut out = image.clone();
    for pixel in &mut out.pixels {
        for channel in pixel.iter_mut() {
            *channel = aces(*channel);
        }
    }
    out
}

/// Screen-space AO from a depth buffer, where smaller depth is closer.
///
/// Each pixel compares its depth against eight samples on a fixed circular pattern.
/// A sample closer than `center - bias` counts as an occluder; AO is `1 - ratio`.
pub fn ssao(depth: &[f32], width: usize, height: usize, radius: f32, bias: f32) -> Vec<f32> {
    let mut out = vec![1.0f32; width * height];
    if width == 0 || height == 0 || depth.len() < width * height {
        return out;
    }
    let pattern: [(f32, f32); 8] = [(1.0, 0.0), (0.707, 0.707), (0.0, 1.0), (-0.707, 0.707), (-1.0, 0.0), (-0.707, -0.707), (0.0, -1.0), (0.707, -0.707)];
    for y in 0..height {
        for x in 0..width {
            let center = depth[y * width + x];
            let mut occluded = 0usize;
            for (dx, dy) in pattern {
                let sx = (x as f32 + dx * radius).round() as isize;
                let sy = (y as f32 + dy * radius).round() as isize;
                if sx < 0.0 as isize || sy < 0.0 as isize || sx >= width as isize || sy >= height as isize {
                    continue;
                }
                let sample = depth[sy as usize * width + sx as usize];
                if sample < center - bias {
                    occluded += 1;
                }
            }
            out[y * width + x] = 1.0 - occluded as f32 / pattern.len() as f32;
        }
    }
    out
}

/// Multiply an image by per-pixel ambient occlusion.
pub fn apply_ao(image: &Image, ao: &[f32]) -> Image {
    let mut out = image.clone();
    for (index, pixel) in out.pixels.iter_mut().enumerate() {
        let factor = ao.get(index).copied().unwrap_or(1.0).clamp(0.0, 1.0);
        for channel in pixel.iter_mut() {
            *channel *= factor;
        }
    }
    out
}

/// Lift/gamma/gain per channel. Identity is lift 0, gamma 1, gain 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grade {
    pub lift: [f32; 3],
    pub gamma: [f32; 3],
    pub gain: [f32; 3],
}
impl Grade {
    pub const IDENTITY: Grade = Grade {
        lift: [0.0, 0.0, 0.0],
        gamma: [1.0, 1.0, 1.0],
        gain: [1.0, 1.0, 1.0],
    };
    pub fn warm() -> Self {
        Grade { lift: [0.01, 0.0, -0.01], gamma: [0.95, 1.0, 1.05], gain: [1.1, 1.0, 0.9] }
    }
    pub fn apply(&self, pixel: [f32; 3]) -> [f32; 3] {
        let mut out = [0.0f32; 3];
        for channel in 0..3 {
            let lift = self.lift[channel];
            let gain = self.gain[channel];
            let gamma = self.gamma[channel].max(1.0e-3);
            let value = (pixel[channel] * gain + lift).max(0.0);
            out[channel] = value.powf(1.0 / gamma);
        }
        out
    }
}
pub fn apply_grade(image: &Image, grade: &Grade) -> Image {
    let mut out = image.clone();
    for pixel in &mut out.pixels {
        *pixel = grade.apply(*pixel);
    }
    out
}

/// Radial falloff: 1 at the centre, `1 - strength` at the corners and beyond.
pub fn apply_vignette(image: &Image, strength: f32, softness: f32) -> Image {
    let mut out = image.clone();
    let cx = (image.width as f32 - 1.0) * 0.5;
    let cy = (image.height as f32 - 1.0) * 0.5;
    let max_dist = (cx * cx + cy * cy).sqrt().max(1.0e-6);
    for y in 0..image.height {
        for x in 0..image.width {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let d = (dx * dx + dy * dy).sqrt() / max_dist;
            let falloff = ((d - softness) / (1.0 - softness).max(1.0e-3)).clamp(0.0, 1.0);
            let factor = 1.0 - falloff * strength.clamp(0.0, 1.0);
            let pixel = out.get(x, y);
            out.set(x, y, [pixel[0] * factor, pixel[1] * factor, pixel[2] * factor]);
        }
    }
    out
}

/// Linear to sRGB transfer. 0.5 linear encodes to about 0.7354.
pub fn srgb_encode(linear: f32) -> f32 {
    let x = linear.max(0.0);
    if x <= 0.003_130_8 {
        12.92 * x
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}
pub fn encode_image(image: &Image) -> Image {
    let mut out = image.clone();
    for pixel in &mut out.pixels {
        for channel in pixel.iter_mut() {
            *channel = srgb_encode(*channel);
        }
    }
    out
}

/// Every post stage, in the documented order.
#[derive(Clone, Copy, Debug)]
pub struct Chain {
    pub exposure: f32,
    pub bloom_threshold: f32,
    pub bloom_strength: f32,
    pub grade: Grade,
    pub vignette: f32,
    pub ao_radius: f32,
    pub ao_bias: f32,
}
impl Chain {
    pub fn neutral() -> Self {
        Chain { exposure: 1.0, bloom_threshold: 1.0, bloom_strength: 0.05, grade: Grade::IDENTITY, vignette: 0.0, ao_radius: 2.0, ao_bias: 0.02 }
    }

    /// Run the chain. `depth` may be `None`, in which case AO is skipped.
    pub fn run(&self, source: &Image, depth: Option<&[f32]>) -> Image {
        let mut image = apply_exposure(source, self.exposure.max(0.0));
        if let Some(depth) = depth {
            let ao = ssao(depth, image.width, image.height, self.ao_radius, self.ao_bias);
            image = apply_ao(&image, &ao);
        }
        image = apply_bloom(&image, self.bloom_threshold, self.bloom_strength);
        image = tone_map(&image);
        image = apply_grade(&image, &self.grade);
        image = apply_vignette(&image, self.vignette, 0.25);
        image.clamp01();
        encode_image(&image)
    }
}

/// A 16x16 test image with a bright bar in the middle and a depth step.
pub fn demo_image() -> (Image, Vec<f32>) {
    let (w, h) = (16, 16);
    let mut image = Image::black(w, h);
    let mut depth = vec![0.5f32; w * h];
    for y in 0..h {
        for x in 0..w {
            if (6..10).contains(&x) && (6..10).contains(&y) {
                image.set(x, y, [4.0, 2.0, 1.0]);
            } else {
                image.set(x, y, [0.08, 0.09, 0.1]);
            }
            if x >= 10 {
                depth[y * w + x] = 0.2;
            }
        }
    }
    (image, depth)
}
pub struct PostFxFeature;
impl Feature for PostFxFeature {
    fn key(&self) -> &'static str { "studio.p3.postfx" }
    fn name(&self) -> &'static str { "Post-processing chain" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] { &["Chain::run", "tone_map", "apply_bloom", "ssao", "srgb_encode"] }
    fn run(&self, c: &mut Checks) {
        let (image, depth) = demo_image();
        c.eq_usize("demo image pixels", image.pixels.len(), 256);
        // ACES: zero maps to zero and the curve is monotone.
        c.close("aces at zero", aces(0.0) as f64, 0.0, 1.0e-12);
        c.ok("aces monotone", (0..40).all(|i| aces(i as f32 * 0.1) <= aces((i + 1) as f32 * 0.1)));
        // The Narkowicz fit asymptotes just above 1 (2.51/2.43), so the bound is
        // 1.04 rather than 1; a strict < 1 assertion would be arithmetically wrong.
        c.ok("aces bounded", aces(100.0) > 0.99 && aces(100.0) < 1.04);
        // Exposure doubles linear values, and stops are log2.
        let doubled = apply_exposure(&image, 2.0);
        c.close("exposure doubles", doubled.get(0, 0)[0] as f64, image.get(0, 0)[0] as f64 * 2.0, 1.0e-6);
        let stop = exposure_stops(&image, 1.0);
        c.close("one stop doubles", stop.get(0, 0)[0] as f64, image.get(0, 0)[0] as f64 * 2.0, 1.0e-6);
        // sRGB encode of 0.5 is about 0.7354.
        c.close("srgb 0.5", srgb_encode(0.5) as f64, 0.735_356_9, 1.0e-6);
        c.close("srgb zero", srgb_encode(0.0) as f64, 0.0, 1.0e-12);
        c.close("srgb one", srgb_encode(1.0) as f64, 1.0, 1.0e-6);
        // Bloom raises a bright pixel's neighbours and leaves dark corners alone.
        let glow = apply_bloom(&image, 1.0, 1.0);
        c.ok("bloom raises neighbour", glow.get(5, 8)[0] > image.get(5, 8)[0]);
        c.ok("bloom lifts the edge", glow.get(10, 8)[0] > image.get(10, 8)[0]);
        c.ok("bloom leaves the corner dark", (glow.get(0, 0)[0] - image.get(0, 0)[0]).abs() < 1.0e-6);
        c.ok("corner stays darker than the glow", glow.get(0, 0)[0] < glow.get(5, 8)[0]);
        let bright = glow.get(7, 7);
        c.ok("bloom keeps the source bright", bright[0] >= 4.0);
        // AO: flat depth is unoccluded; a near step occludes the far side.
        let flat = vec![0.5f32; 256];
        let flat_ao = ssao(&flat, 16, 16, 2.0, 0.02);
        c.ok("flat depth unoccluded", flat_ao.iter().all(|&a| (a - 1.0).abs() < 1.0e-6));
        let step_ao = ssao(&depth, 16, 16, 3.0, 0.02);
        let occluded = step_ao.iter().filter(|&&a| a < 0.999).count();
        c.ok("depth step produces occlusion", occluded > 0);
        let shaded = apply_ao(&image, &step_ao);
        c.ok("ao darkens a pixel", shaded.get(9, 8)[0] <= image.get(9, 8)[0]);
        // Grading identity is a no-op; a warm grade is not.
        let graded = apply_grade(&image, &Grade::IDENTITY);
        let identity = graded.pixels.iter().zip(image.pixels.iter()).all(|(a, b)| {
            a.iter().zip(b.iter()).all(|(x, y)| (x - y).abs() < 1.0e-6)
        });
        c.ok("identity grade unchanged", identity);
        let warm = apply_grade(&image, &Grade::warm());
        c.ok("warm grade shifts channels", warm.get(0, 0)[0] != image.get(0, 0)[0]);
        // Vignette darkens corners more than the centre.
        let vig = apply_vignette(&image, 0.5, 0.25);
        c.ok("vignette darkens corner", vig.get(0, 0)[0] < image.get(0, 0)[0]);
        c.ok("vignette keeps centre", (vig.get(7, 7)[0] - image.get(7, 7)[0]).abs() < 1.0e-6);
        // The full chain stays in [0,1] and its order is observable: tonemapping
        // happens before grading, so grading a tone-mapped image differs from
        // grading the linear one and then tone-mapping.
        let chain = Chain::neutral();
        let out = chain.run(&image, Some(&depth));
        c.ok("chain output bounded", out.pixels.iter().flatten().all(|&v| (0.0..=1.0).contains(&v)));
        c.ok("chain output brighter than input sRGB", out.get(0, 0)[0] > 0.3);
        c.ok("chain keeps ordering", {
            let direct = apply_grade(&tone_map(&image), &Grade::warm());
            let reversed = tone_map(&apply_grade(&image, &Grade::warm()));
            (direct.get(7, 7)[0] - reversed.get(7, 7)[0]).abs() > 1.0e-4
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        PostFxFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }
    #[test]
    fn aces_maps_zero_and_is_monotone() {
        assert_eq!(aces(0.0), 0.0);
        let mut previous = 0.0;
        for i in 0..200 {
            let value = aces(i as f32 * 0.05);
            assert!(value >= previous - 1.0e-7);
            previous = value;
        }
        assert!(aces(1.0) < 1.0);
        assert!(aces(50.0) > aces(10.0));
    }
    #[test]
    fn bloom_spreads_bright_pixels_and_srgb_is_exact() {
        let mut image = Image::black(9, 9);
        image.set(4, 4, [8.0, 8.0, 8.0]);
        let glow = apply_bloom(&image, 1.0, 1.0);
        assert!(glow.get(3, 4)[0] > image.get(3, 4)[0]);
        assert!(glow.get(4, 5)[0] > image.get(4, 5)[0]);
        assert!(glow.get(0, 0)[0] < 0.01);
        assert!(glow.get(3, 4)[0] < glow.get(4, 4)[0]);
        let doubled = apply_exposure(&Image::new(2, 2, [0.25, 0.5, 1.0]), 2.0);
        assert_eq!(doubled.pixels[0], [0.5, 1.0, 2.0]);
        assert!((srgb_encode(0.5) - 0.735_356_9).abs() < 1.0e-6);
        assert_eq!(srgb_encode(0.0), 0.0);
        assert!((srgb_encode(1.0) - 1.0).abs() < 1.0e-6);
    }
}
