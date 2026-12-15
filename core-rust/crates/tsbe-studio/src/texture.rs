//! texture — CPU images, sampling, colour space, blur and painting.
//!
//! The image is straight-alpha RGBA8. Sampling is bilinear with texel centres at
//! `(i+0.5)/size`; wrap modes are repeat, clamp and mirror. Colour conversion is
//! the exact sRGB piecewise curve, not a `pow(2.2)` shortcut. Blur is a
//! separable box or three box passes approximating a Gaussian. Painting
//! accumulates coverage per pixel: a round brush with a hardness core and a
//! linear falloff, blended by flow.
//!
//! Simplified: no mipmaps, no anisotropic filtering, no tiling textures, no
//! colour management beyond sRGB; strokes are straight segments, not splines.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[u8; 4]>,
}

impl Image {
    pub fn new(width: usize, height: usize) -> Self {
        Image { width, height, pixels: vec![[0, 0, 0, 0]; width * height] }
    }
    pub fn filled(width: usize, height: usize, rgba: [u8; 4]) -> Self {
        Image { width, height, pixels: vec![rgba; width * height] }
    }
    pub fn in_bounds(&self, x: usize, y: usize) -> bool { x < self.width && y < self.height }

    /// Edge-clamped fetch; out-of-range coordinates return transparent black.
    pub fn get(&self, x: usize, y: usize) -> [u8; 4] {
        if self.in_bounds(x, y) { self.pixels[y * self.width + x] } else { [0, 0, 0, 0] }
    }

    pub fn set(&mut self, x: usize, y: usize, rgba: [u8; 4]) {
        if self.in_bounds(x, y) { self.pixels[y * self.width + x] = rgba; }
    }

    /// Straight overwrite blit. Returns how many pixels were written.
    pub fn blit(&mut self, src: &Image, dx: usize, dy: usize) -> usize {
        let mut written = 0;
        for y in 0..src.height {
            for x in 0..src.width {
                let (tx, ty) = (dx + x, dy + y);
                if self.in_bounds(tx, ty) {
                    self.set(tx, ty, src.get(x, y));
                    written += 1;
                }
            }
        }
        written
    }

    pub fn sample(&self, u: f32, v: f32, wrap: WrapMode) -> [f32; 4] {
        if self.width == 0 || self.height == 0 {
            return [0.0; 4];
        }
        let fx = u * self.width as f32 - 0.5;
        let fy = v * self.height as f32 - 0.5;
        let x0 = fx.floor() as i32;
        let y0 = fy.floor() as i32;
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let w = self.width as i32;
        let h = self.height as i32;
        let a = self.texel_wrapped(x0, y0, w, h, wrap);
        let b = self.texel_wrapped(x0 + 1, y0, w, h, wrap);
        let c = self.texel_wrapped(x0, y0 + 1, w, h, wrap);
        let d = self.texel_wrapped(x0 + 1, y0 + 1, w, h, wrap);
        let mut out = [0.0; 4];
        for ch in 0..4 {
            let top = a[ch] * (1.0 - tx) + b[ch] * tx;
            let bottom = c[ch] * (1.0 - tx) + d[ch] * tx;
            out[ch] = top * (1.0 - ty) + bottom * ty;
        }
        out
    }

    fn texel_wrapped(&self, x: i32, y: i32, w: i32, h: i32, wrap: WrapMode) -> [f32; 4] {
        let xi = wrap_index(x, w, wrap) as usize;
        let yi = wrap_index(y, h, wrap) as usize;
        let p = self.pixels[yi * self.width + xi];
        [
            p[0] as f32 / 255.0,
            p[1] as f32 / 255.0,
            p[2] as f32 / 255.0,
            p[3] as f32 / 255.0,
        ]
    }

    /// Separable box blur over all four channels.
    pub fn box_blur(&mut self, radius: usize) {
        if radius == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let n = (radius * 2 + 1) as f32;
        let kernel = vec![1.0 / n; radius * 2 + 1];
        self.separable(&kernel);
    }

    /// Three box passes approximate a Gaussian (central limit theorem).
    pub fn gaussian_blur(&mut self, sigma: f32) {
        let radius = (sigma * 1.5).round().max(1.0) as usize;
        for _ in 0..3 {
            self.box_blur(radius);
        }
    }

    fn separable(&mut self, kernel: &[f32]) {
        let r = (kernel.len() / 2) as i32;
        let w = self.width as i32;
        let h = self.height as i32;
        let mut tmp = vec![[0.0f32; 4]; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0; 4];
                for (k, weight) in kernel.iter().enumerate() {
                    let sx = wrap_index(x + k as i32 - r, w, WrapMode::Clamp) as usize;
                    let p = self.pixels[(y as usize) * self.width + sx];
                    for ch in 0..4 {
                        acc[ch] += p[ch] as f32 * weight;
                    }
                }
                tmp[(y * w + x) as usize] = acc;
            }
        }
        for y in 0..h {
            for x in 0..w {
                let mut acc = [0.0; 4];
                for (k, weight) in kernel.iter().enumerate() {
                    let sy = wrap_index(y + k as i32 - r, h, WrapMode::Clamp) as usize;
                    let p = tmp[sy * self.width + x as usize];
                    for ch in 0..4 {
                        acc[ch] += p[ch] * weight;
                    }
                }
                let out = &mut self.pixels[(y * w + x) as usize];
                for ch in 0..4 {
                    out[ch] = acc[ch].round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// Apply straight source-over compositing for one stroke.
    pub fn paint(&mut self, stroke: &Stroke) -> usize {
        if self.width == 0 || self.height == 0 || stroke.brush.radius <= 0.0 {
            return 0;
        }
        let (ax, ay) = if stroke.stamp { (stroke.to[0], stroke.to[1]) } else { (stroke.from[0], stroke.from[1]) };
        let (bx, by) = (stroke.to[0], stroke.to[1]);
        let rad = stroke.brush.radius;
        let min_x = (ax.min(bx) - rad).floor().max(0.0) as usize;
        let max_x = (ax.max(bx) + rad).ceil().min(self.width as f32) as usize;
        let min_y = (ay.min(by) - rad).floor().max(0.0) as usize;
        let max_y = (ay.max(by) + rad).ceil().min(self.height as f32) as usize;
        let mut touched = 0;
        for y in min_y..max_y {
            for x in min_x..max_x {
                let px = x as f32 + 0.5;
                let py = y as f32 + 0.5;
                let d = if stroke.stamp {
                    ((px - bx).powi(2) + (py - by).powi(2)).sqrt()
                } else {
                    distance_to_segment(px, py, ax, ay, bx, by)
                };
                let coverage = stroke.brush.coverage(d);
                if coverage <= 0.0 {
                    continue;
                }
                touched += 1;
                let p = &mut self.pixels[y * self.width + x];
                let effect = coverage * stroke.brush.flow.clamp(0.0, 1.0);
                let old_a = p[3] as f32 / 255.0;
                let new_a = old_a + (1.0 - old_a) * effect;
                for ch in 0..3 {
                    let old = p[ch] as f32;
                    p[ch] = (old * (1.0 - effect) + stroke.color[ch] as f32 * effect)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
                p[3] = (new_a * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
        touched
    }
}

fn distance_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= 1e-9 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (ax + dx * t, ay + dy * t);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrapMode { Repeat, Clamp, Mirror }

pub fn wrap_index(i: i32, size: i32, mode: WrapMode) -> i32 {
    if size <= 0 { return 0; }
    match mode {
        WrapMode::Repeat => i.rem_euclid(size),
        WrapMode::Clamp => i.clamp(0, size - 1),
        WrapMode::Mirror => {
            let m = i.rem_euclid(2 * size);
            if m < size { m } else { 2 * size - 1 - m }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub radius: f32,
    /// 0 = fully soft, 1 = hard edge.
    pub hardness: f32,
    /// 0..1 per application.
    pub flow: f32,
}

impl Brush {
    pub fn new(radius: f32, hardness: f32, flow: f32) -> Self { Brush { radius, hardness, flow } }

    /// 1 inside the hard core, linear to 0 at the radius, 0 outside.
    pub fn coverage(&self, distance: f32) -> f32 {
        if distance >= self.radius || self.radius <= 0.0 { return 0.0; }
        let inner = self.radius * self.hardness.clamp(0.0, 1.0);
        if distance <= inner {
            1.0
        } else {
            ((self.radius - distance) / (self.radius - inner).max(1e-6)).clamp(0.0, 1.0)
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub color: [u8; 3],
    pub brush: Brush,
    /// Stamp applies the brush once at `to` instead of sweeping a segment.
    pub stamp: bool,
}

impl Stroke {
    pub fn dab(at: [f32; 2], color: [u8; 3], brush: Brush) -> Self {
        Stroke { from: at, to: at, color, brush, stamp: true }
    }
}

/// Straight-alpha source-over: `a = as + ad(1-as)`, colour weighted by alpha.
pub fn over(dst: [f32; 4], src: [f32; 4]) -> [f32; 4] {
    let sa = src[3].clamp(0.0, 1.0);
    let da = dst[3].clamp(0.0, 1.0);
    let oa = sa + da * (1.0 - sa);
    let mut out = [0.0; 4];
    if oa > 1e-6 {
        for ch in 0..3 {
            out[ch] = (src[ch] * sa + dst[ch] * da * (1.0 - sa)) / oa;
        }
    }
    out[3] = oa;
    out
}

pub fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

pub fn linear_to_srgb(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.0031308 { 12.92 * c } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 }
}

pub struct TextureFeature;

impl Feature for TextureFeature {
    fn key(&self) -> &'static str { "studio.p1.texture" }
    fn name(&self) -> &'static str { "Textures" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["Image::get", "Image::set", "Image::blit", "Image::sample", "Image::paint", "over", "srgb_to_linear"]
    }
    fn run(&self, c: &mut Checks) {
        let mut img = Image::new(4, 4);
        img.set(1, 2, [10, 20, 30, 255]);
        c.ok("set/get round-trips a pixel", img.get(1, 2) == [10, 20, 30, 255]);
        let patch = Image::filled(2, 2, [200, 100, 50, 255]);
        c.eq_usize("blit reports written pixels", img.blit(&patch, 3, 3), 1);
        c.ok("a clipped blit lands only in bounds", img.get(3, 3) == [200, 100, 50, 255]);

        let mut quad = Image::new(2, 2);
        quad.set(0, 0, [0, 0, 0, 255]);
        quad.set(1, 0, [100, 0, 0, 255]);
        quad.set(0, 1, [0, 200, 0, 255]);
        quad.set(1, 1, [0, 0, 100, 255]);
        let mid = quad.sample(0.5, 0.5, WrapMode::Repeat);
        c.close("bilinear midpoint averages four texels", (mid[0] * 255.0).into(), 25.0, 1e-4);
        c.close("bilinear green channel averages too", (mid[1] * 255.0).into(), 50.0, 1e-4);

        c.close("sRGB 0.5 round-trips", linear_to_srgb(srgb_to_linear(0.5)).into(), 0.5, 1e-5);
        c.ok("linear 0.5 is darker than encoded 0.5", srgb_to_linear(0.5) < 0.5);

        let out = over([1.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.5]);
        c.close("source-over alpha is as + ad(1-as)", out[3].into(), 1.0, 1e-6);
        c.close("source-over mixes colour by alpha", out[0].into(), 0.5, 1e-6);
        c.close("source-over keeps the source hue", out[2].into(), 0.5, 1e-6);

        let mut blurred = Image::new(5, 1);
        blurred.set(2, 0, [255, 255, 255, 255]);
        blurred.box_blur(1);
        c.ok("box blur spreads a point to its neighbour", blurred.get(1, 0)[0] > 0);
        c.ok("box blur dims the centre", blurred.get(2, 0)[0] < 255);
        let mut gauss = Image::new(7, 1);
        gauss.set(3, 0, [255, 255, 255, 255]);
        gauss.gaussian_blur(1.0);
        c.ok("gaussian blur spreads a point", gauss.get(2, 0)[0] > 0);
        c.ok("gaussian keeps the centre brightest", gauss.get(3, 0)[0] > gauss.get(4, 0)[0]);

        let mut canvas = Image::new(16, 16);
        let brush = Brush::new(4.0, 0.5, 0.5);
        let touched = canvas.paint(&Stroke::dab([8.0, 8.0], [255, 0, 0], brush));
        c.ok("painting touches pixels inside the radius", touched > 0);
        c.ok("the brush centre is painted", canvas.get(8, 8)[3] > 0);
        let before = canvas.get(8, 8)[3];
        canvas.paint(&Stroke::dab([8.0, 8.0], [255, 0, 0], brush));
        c.ok("flow accumulates on a second dab", canvas.get(8, 8)[3] > before);
        let stamp = canvas.paint(&Stroke::dab([2.0, 2.0], [0, 255, 0], Brush::new(2.0, 1.0, 1.0)));
        c.eq_usize("a stamp paints one dab", stamp, 12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&TextureFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 10);
    }

    #[test]
    fn bilinear_at_the_midpoint_is_the_mean_of_four() {
        let mut im = Image::new(2, 2);
        im.set(0, 0, [0, 0, 0, 255]);
        im.set(1, 0, [255, 0, 0, 255]);
        im.set(0, 1, [0, 255, 0, 255]);
        im.set(1, 1, [0, 0, 255, 255]);
        let s = im.sample(0.5, 0.5, WrapMode::Repeat);
        for &v in &s[0..3] { assert!((v - 0.25).abs() < 1e-5); }
        // Wrap modes index distinct texels at the left edge.
        assert_eq!(wrap_index(-1, 4, WrapMode::Repeat), 3);
        assert_eq!(wrap_index(-1, 4, WrapMode::Clamp), 0);
        assert_eq!(wrap_index(-1, 4, WrapMode::Mirror), 0);
    }

    #[test]
    fn srgb_curve_round_trips_and_is_not_gamma_2_2() {
        for v in [0.0, 0.02, 0.2, 0.5, 0.9, 1.0] { assert!((linear_to_srgb(srgb_to_linear(v)) - v).abs() < 1e-5); }
        assert!((srgb_to_linear(0.5) - 0.214).abs() < 0.001);
    }

    #[test]
    fn source_over_follows_the_straight_alpha_formula() {
        let out = over([0.2, 0.4, 0.6, 0.8], [1.0, 0.0, 0.0, 0.5]);
        assert!((out[3] - 0.9).abs() < 1e-6);
        assert!((out[0] - (1.0 * 0.5 + 0.2 * 0.8 * 0.5) / 0.9).abs() < 1e-6);
        let clear = over([0.0; 4], [1.0, 1.0, 1.0, 0.0]);
        assert_eq!(clear, [0.0; 4]);
    }

    #[test]
    fn paint_stays_inside_the_radius_and_accumulates() {
        let mut im = Image::new(20, 20);
        let brush = Brush::new(5.0, 0.5, 0.5);
        let n = im.paint(&Stroke::dab([10.0, 10.0], [255, 0, 0], brush));
        assert!(n > 0);
        for y in 0..20 {
            for x in 0..20 {
                let a = im.get(x, y)[3];
                if a > 0 {
                    let d = (((x as f32 + 0.5) - 10.0).powi(2) + ((y as f32 + 0.5) - 10.0).powi(2)).sqrt();
                    assert!(d <= 5.0, "painted outside radius at {x},{y}");
                }
            }
        }
        let before = im.get(10, 10)[3];
        im.paint(&Stroke::dab([10.0, 10.0], [255, 0, 0], brush));
        assert!(im.get(10, 10)[3] > before);
    }
}
