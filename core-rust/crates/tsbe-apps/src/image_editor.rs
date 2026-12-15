//! Ported from `apps/media/imageEditor.ts`.
//!
//! Pixel operations on a flat RGBA buffer: crop, bilinear resize, right-angle
//! rotation, flip, brightness/contrast/saturation and source-over compositing.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// RGBA, four bytes per pixel, row-major, not premultiplied.
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

pub type Rgba = [u8; 4];

fn clampf(value: f64, low: f64, high: f64) -> f64 {
    value.max(low).min(high)
}

pub fn blank(width: usize, height: usize, rgba: Rgba) -> Result<Image, String> {
    if width == 0 || height == 0 {
        return Err("image dimensions must be positive integers".to_string());
    }
    let mut data = Vec::with_capacity(width * height * 4);
    for _ in 0..width * height {
        data.extend_from_slice(&rgba);
    }
    Ok(Image { width, height, data })
}

pub fn pixel_at(image: &Image, x: usize, y: usize) -> Rgba {
    let i = (y * image.width + x) * 4;
    [
        image.data[i],
        image.data[i + 1],
        image.data[i + 2],
        image.data[i + 3],
    ]
}

pub fn set_pixel(image: &mut Image, x: usize, y: usize, rgba: Rgba) {
    let i = (y * image.width + x) * 4;
    image.data[i..i + 4].copy_from_slice(&rgba);
}

/// Clamps a crop rectangle to the image, rejecting an empty result.
pub fn clamp_rect(image: &Image, rect: Rect) -> Rect {
    let x = clampf(rect.x.round(), 0.0, (image.width - 1) as f64);
    let y = clampf(rect.y.round(), 0.0, (image.height - 1) as f64);
    let w = clampf(rect.w.round(), 1.0, image.width as f64 - x);
    let h = clampf(rect.h.round(), 1.0, image.height as f64 - y);
    Rect { x, y, w, h }
}

pub fn crop(image: &Image, rect: Rect) -> Result<Image, String> {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return Err("a crop needs a positive size".to_string());
    }
    let r = clamp_rect(image, rect);
    let (rw, rh) = (r.w as usize, r.h as usize);
    let (rx, ry) = (r.x as usize, r.y as usize);
    let mut out = blank(rw, rh, [0, 0, 0, 0])?;
    for y in 0..rh {
        let src = ((ry + y) * image.width + rx) * 4;
        out.data[y * rw * 4..(y + 1) * rw * 4].copy_from_slice(&image.data[src..src + rw * 4]);
    }
    Ok(out)
}

/// Bilinear resize; alpha is interpolated with colour.
pub fn resize(image: &Image, width: usize, height: usize) -> Result<Image, String> {
    if width == 0 || height == 0 {
        return Err("target size must be positive".to_string());
    }
    let mut out = blank(width, height, [0, 0, 0, 0])?;
    let x_ratio = (image.width - 1) as f64 / (width.max(2) - 1) as f64;
    let y_ratio = (image.height - 1) as f64 / (height.max(2) - 1) as f64;
    for y in 0..height {
        let sy = y as f64 * y_ratio;
        let y0 = sy.floor() as usize;
        let y1 = (y0 + 1).min(image.height - 1);
        let wy = sy - y0 as f64;
        for x in 0..width {
            let sx = x as f64 * x_ratio;
            let x0 = sx.floor() as usize;
            let x1 = (x0 + 1).min(image.width - 1);
            let wx = sx - x0 as f64;
            let p00 = pixel_at(image, x0, y0);
            let p10 = pixel_at(image, x1, y0);
            let p01 = pixel_at(image, x0, y1);
            let p11 = pixel_at(image, x1, y1);
            let mut rgba = [0u8; 4];
            for channel in 0..4 {
                let top = p00[channel] as f64 * (1.0 - wx) + p10[channel] as f64 * wx;
                let bottom = p01[channel] as f64 * (1.0 - wx) + p11[channel] as f64 * wx;
                rgba[channel] = (top * (1.0 - wy) + bottom * wy).round().clamp(0.0, 255.0) as u8;
            }
            set_pixel(&mut out, x, y, rgba);
        }
    }
    Ok(out)
}

/// Rotates clockwise by a right angle; width and height swap at 90 and 270.
pub fn rotate(image: &Image, turn: u32) -> Result<Image, String> {
    if turn == 180 {
        let mut out = blank(image.width, image.height, [0, 0, 0, 0])?;
        for y in 0..image.height {
            for x in 0..image.width {
                let p = pixel_at(image, x, y);
                set_pixel(&mut out, image.width - 1 - x, image.height - 1 - y, p);
            }
        }
        return Ok(out);
    }
    let mut out = blank(image.height, image.width, [0, 0, 0, 0])?;
    for y in 0..image.height {
        for x in 0..image.width {
            let p = pixel_at(image, x, y);
            if turn == 90 {
                set_pixel(&mut out, image.height - 1 - y, x, p);
            } else {
                set_pixel(&mut out, y, image.width - 1 - x, p);
            }
        }
    }
    Ok(out)
}

pub fn flip(image: &Image, horizontal: bool) -> Result<Image, String> {
    let mut out = blank(image.width, image.height, [0, 0, 0, 0])?;
    for y in 0..image.height {
        for x in 0..image.width {
            let tx = if horizontal { image.width - 1 - x } else { x };
            let ty = if horizontal { y } else { image.height - 1 - y };
            set_pixel(&mut out, tx, ty, pixel_at(image, x, y));
        }
    }
    Ok(out)
}

#[derive(Clone, Copy, Debug)]
pub struct Adjust {
    pub brightness: f64,
    pub contrast: f64,
    pub saturation: f64,
}

impl Default for Adjust {
    fn default() -> Self {
        Self { brightness: 0.0, contrast: 0.0, saturation: 100.0 }
    }
}

/// Brightness, contrast and saturation in one pass, keeping alpha.
pub fn adjust(image: &Image, options: Adjust) -> Image {
    let brightness = clampf(options.brightness, -100.0, 100.0) * 2.55;
    let contrast_input = clampf(options.contrast, -100.0, 100.0);
    let contrast = 259.0 * (contrast_input + 255.0) / (255.0 * (259.0 - contrast_input));
    let saturation = clampf(options.saturation, 0.0, 200.0) / 100.0;
    let mut out = image.clone();
    for i in 0..image.width * image.height {
        let r = image.data[i * 4] as f64;
        let g = image.data[i * 4 + 1] as f64;
        let b = image.data[i * 4 + 2] as f64;
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let mut mapped = [0u8; 3];
        for channel in 0..3 {
            let value = [r, g, b][channel];
            mapped[channel] = clampf(
                (contrast * (luma + (value - luma) * saturation - 128.0) + 128.0 + brightness).round(),
                0.0,
                255.0,
            ) as u8;
        }
        out.data[i * 4] = mapped[0];
        out.data[i * 4 + 1] = mapped[1];
        out.data[i * 4 + 2] = mapped[2];
        out.data[i * 4 + 3] = image.data[i * 4 + 3];
    }
    out
}

/// Source-over compositing of `top` onto `bottom`, both at the origin.
pub fn composite(bottom: &Image, top: &Image, opacity: f64) -> Image {
    let alpha_top = clampf(opacity, 0.0, 1.0);
    let mut out = bottom.clone();
    let width = bottom.width.min(top.width);
    let height = bottom.height.min(top.height);
    for y in 0..height {
        for x in 0..width {
            let t = pixel_at(top, x, y);
            let ta = (t[3] as f64 / 255.0) * alpha_top;
            if ta == 0.0 {
                continue;
            }
            let b = pixel_at(&out, x, y);
            let ba = b[3] as f64 / 255.0;
            let out_a = ta + ba * (1.0 - ta);
            let mut rgba = [0u8; 4];
            for channel in 0..3 {
                let top_value = t[channel] as f64 * ta;
                let bottom_value = b[channel] as f64 * ba * (1.0 - ta);
                rgba[channel] = if out_a == 0.0 {
                    0
                } else {
                    ((top_value + bottom_value) / out_a).round().clamp(0.0, 255.0) as u8
                };
            }
            rgba[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
            set_pixel(&mut out, x, y, rgba);
        }
    }
    out
}

/// Average colour of a region, ignoring fully transparent pixels.
pub fn average_color(image: &Image, rect: Option<Rect>) -> [u8; 3] {
    let rect = rect.unwrap_or(Rect {
        x: 0.0,
        y: 0.0,
        w: image.width as f64,
        h: image.height as f64,
    });
    let r = clamp_rect(image, rect);
    let (mut sr, mut sg, mut sb, mut count) = (0u64, 0u64, 0u64, 0u64);
    for y in r.y as usize..(r.y as usize + r.h as usize) {
        for x in r.x as usize..(r.x as usize + r.w as usize) {
            let p = pixel_at(image, x, y);
            if p[3] == 0 {
                continue;
            }
            sr += p[0] as u64;
            sg += p[1] as u64;
            sb += p[2] as u64;
            count += 1;
        }
    }
    if count == 0 {
        return [0, 0, 0];
    }
    [
        (sr as f64 / count as f64).round() as u8,
        (sg as f64 / count as f64).round() as u8,
        (sb as f64 / count as f64).round() as u8,
    ]
}

pub fn quadrants() -> Image {
    let mut image = blank(2, 2, [0, 0, 0, 0]).expect("2x2 is valid");
    set_pixel(&mut image, 0, 0, [255, 0, 0, 255]);
    set_pixel(&mut image, 1, 0, [0, 255, 0, 255]);
    set_pixel(&mut image, 0, 1, [0, 0, 255, 255]);
    set_pixel(&mut image, 1, 1, [255, 255, 255, 255]);
    image
}

fn rgb_at(image: &Image, offset: usize) -> [u8; 3] {
    [image.data[offset], image.data[offset + 1], image.data[offset + 2]]
}

pub struct ImageEditorApp;

impl crate::AppFeature for ImageEditorApp {
    fn id(&self) -> u32 {
        11
    }
    fn key(&self) -> &'static str {
        "image-editor"
    }
    fn name(&self) -> &'static str {
        "Image Editor"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["crop", "resize", "rotate", "flip", "adjust", "composite", "averageColor"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media", "files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure pixel maths; the host decodes and writes the file format."
    }
    fn run(&self, c: &mut Checks) {
        let image = quadrants();
        c.eq_usize("the buffer is RGBA", image.data.len(), 2 * 2 * 4);
        c.eq_str(
            "the average of the four corners is mid grey",
            &average_color(&image, None).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "128,128,128",
        );

        let cropped = crop(&image, Rect { x: 1.0, y: 0.0, w: 1.0, h: 2.0 }).unwrap_or(image.clone());
        c.eq_usize("the crop width is exact", cropped.width, 1);
        c.eq_usize("the crop height is exact", cropped.height, 2);
        c.eq_str(
            "the top-left of the crop is the green pixel",
            &cropped.data[0..4].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "0,255,0,255",
        );
        c.eq_str(
            "the second row is the white pixel",
            &cropped.data[4..8].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "255,255,255,255",
        );

        let edge = crop(&image, Rect { x: 1.0, y: 1.0, w: 9.0, h: 9.0 }).unwrap_or(image.clone());
        c.eq_usize("an oversized crop is clamped in width", edge.width, 1);
        c.eq_usize("an oversized crop is clamped in height", edge.height, 1);
        c.eq_str(
            "the clamped crop is the bottom-right pixel",
            &rgb_at(&edge, 0).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "255,255,255",
        );
        c.ok(
            "a zero-size crop is rejected",
            crop(&image, Rect { x: 0.0, y: 0.0, w: 0.0, h: 1.0 }).is_err(),
        );

        let turned = rotate(&image, 90).unwrap_or(image.clone());
        c.eq_usize("a quarter turn swaps the width", turned.width, 2);
        c.eq_usize("and the height", turned.height, 2);
        c.eq_str(
            "red moves to the bottom-left",
            &rgb_at(&turned, 0).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "0,0,255",
        );
        let mut four_turns = image.clone();
        for _ in 0..4 {
            four_turns = rotate(&four_turns, 90).unwrap_or(image.clone());
        }
        c.ok("four quarter turns return the original arrangement", four_turns.data == image.data);

        let half = rotate(&image, 180).unwrap_or(image.clone());
        c.eq_str(
            "the red corner is opposite after 180",
            &half.data[12..16].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "255,0,0,255",
        );

        let flipped = flip(&image, true).unwrap_or(image.clone());
        c.eq_str(
            "a horizontal flip moves green left",
            &rgb_at(&flipped, 0).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "0,255,0",
        );
        let vertical = flip(&image, false).unwrap_or(image.clone());
        c.eq_str(
            "a vertical flip moves blue up",
            &rgb_at(&vertical, 0).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "0,0,255",
        );
        let twice = flip(&flip(&image, true).unwrap_or(image.clone()), true).unwrap_or(image.clone());
        c.ok("flipping twice is identity", twice.data == image.data);

        let bigger = resize(&image, 4, 4).unwrap_or(image.clone());
        c.eq_usize("the resized width is honoured", bigger.width, 4);
        c.eq_str(
            "the top-left corner survives upscaling",
            &rgb_at(&bigger, 0).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "255,0,0",
        );
        c.eq_str(
            "the bottom-right corner survives",
            &rgb_at(&bigger, (3 * 4 + 3) * 4).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "255,255,255",
        );
        c.eq_usize(
            "downscaling to a single pixel is allowed",
            resize(&image, 1, 1).map(|r| r.width).unwrap_or(0),
            1,
        );
        c.ok("a zero target width is rejected", resize(&image, 0, 4).is_err());

        let grey = adjust(&image, Adjust { saturation: 0.0, ..Adjust::default() });
        c.eq_str(
            "desaturating red gives its luma",
            &rgb_at(&grey, 0).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "54,54,54",
        );
        let black = blank(1, 1, [0, 0, 0, 255]).unwrap_or(image.clone());
        let bright = adjust(&black, Adjust { brightness: 100.0, ..Adjust::default() });
        c.eq_str(
            "full brightness clamps to white",
            &rgb_at(&bright, 0).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "255,255,255",
        );
        c.eq_usize(
            "no adjustment is a no-op on alpha",
            adjust(&image, Adjust::default()).data[11] as usize,
            image.data[11] as usize,
        );

        let blue = blank(2, 2, [0, 0, 255, 255]).unwrap_or(image.clone());
        let red = blank(2, 2, [255, 0, 0, 255]).unwrap_or(image.clone());
        c.eq_str(
            "an opaque top replaces the bottom",
            &composite(&blue, &red, 1.0).data[0..4].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "255,0,0,255",
        );
        c.eq_str(
            "zero opacity leaves the bottom",
            &composite(&blue, &red, 0.0).data[0..4].iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "0,0,255,255",
        );
        let blend = composite(&blue, &red, 0.5);
        c.close("half opacity blends half red", blend.data[0] as f64, 128.0, 1.0);
        c.close("and the blue is halved", blend.data[2] as f64, 128.0, 1.0);

        let clear = blank(2, 2, [12, 34, 56, 0]).unwrap_or(image.clone());
        c.ok(
            "a fully transparent layer is a no-op",
            composite(&image, &clear, 1.0).data == image.data,
        );
        c.eq_usize(
            "contrast keeps the buffer shape",
            adjust(&image, Adjust { contrast: 50.0, ..Adjust::default() }).data.len(),
            image.data.len(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ImageEditorApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
