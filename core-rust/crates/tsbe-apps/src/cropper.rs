//! Ported from `apps/media/cropper.ts`.
//!
//! Crop-handle geometry: aspect locks, anchored corner drags, bounds clamping,
//! output sizing, thirds guides, preview mapping and rotation-aware crops.

use tsbe_core::feature::Checks;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    Nw,
    Ne,
    Sw,
    Se,
    N,
    S,
    E,
    W,
}

impl Handle {
    pub fn parse(text: &str) -> Option<Handle> {
        match text {
            "nw" => Some(Handle::Nw),
            "ne" => Some(Handle::Ne),
            "sw" => Some(Handle::Sw),
            "se" => Some(Handle::Se),
            "n" => Some(Handle::N),
            "s" => Some(Handle::S),
            "e" => Some(Handle::E),
            "w" => Some(Handle::W),
            _ => None,
        }
    }

    fn west(self) -> bool {
        matches!(self, Handle::Nw | Handle::Sw | Handle::W)
    }

    fn east(self) -> bool {
        matches!(self, Handle::Ne | Handle::Se | Handle::E)
    }

    fn north(self) -> bool {
        matches!(self, Handle::Nw | Handle::Ne | Handle::N)
    }

    fn south(self) -> bool {
        matches!(self, Handle::Sw | Handle::Se | Handle::S)
    }
}

fn clamp(value: f64, low: f64, high: f64) -> f64 {
    value.max(low).min(high)
}

/// The largest rectangle of the given ratio that fits inside the image, centred.
pub fn fit_aspect(width: f64, height: f64, ratio: Option<f64>, inset: f64) -> Result<Rect, String> {
    if width <= 0.0 || height <= 0.0 {
        return Err("image dimensions must be positive".to_string());
    }
    let max_w = (width - inset * 2.0).max(1.0);
    let max_h = (height - inset * 2.0).max(1.0);
    let ratio = match ratio {
        None => {
            return Ok(Rect {
                x: inset,
                y: inset,
                w: max_w,
                h: max_h,
            })
        }
        Some(ratio) => ratio,
    };
    if !(ratio > 0.0) {
        return Err("an aspect ratio must be positive".to_string());
    }
    let mut w = max_w;
    let mut h = (w / ratio).round();
    if h > max_h {
        h = max_h;
        w = (h * ratio).round();
    }
    w = w.max(1.0).min(max_w);
    h = h.max(1.0).min(max_h);
    Ok(Rect {
        x: (inset + (max_w - w) / 2.0).round(),
        y: (inset + (max_h - h) / 2.0).round(),
        w,
        h,
    })
}

/// Clamps a rectangle into the image without changing its size where possible.
pub fn clamp_to_image(rect: Rect, width: f64, height: f64) -> Rect {
    let w = clamp(rect.w.round(), 1.0, width);
    let h = clamp(rect.h.round(), 1.0, height);
    let x = clamp(rect.x.round(), 0.0, width - w);
    let y = clamp(rect.y.round(), 0.0, height - h);
    Rect { x, y, w, h }
}

/// Applies a drag on one handle; the opposite corner stays pinned.
pub fn drag_handle(
    rect: Rect,
    handle: Handle,
    dx: f64,
    dy: f64,
    width: f64,
    height: f64,
    ratio: Option<f64>,
) -> Rect {
    let mut x = rect.x;
    let mut y = rect.y;
    let mut w = rect.w;
    let mut h = rect.h;
    let right = rect.x + rect.w;
    let bottom = rect.y + rect.h;
    let min_size = 16.0;

    let moves_x = handle.west() || handle.east();
    let moves_y = handle.north() || handle.south();

    if handle.west() {
        x = clamp(x + dx, 0.0, right - min_size);
    }
    if handle.north() {
        y = clamp(y + dy, 0.0, bottom - min_size);
    }
    if handle.west() {
        w = right - x;
    } else if handle.east() {
        w = clamp(w + dx, min_size, width - x);
    }
    if handle.north() {
        h = bottom - y;
    } else if handle.south() {
        h = clamp(h + dy, min_size, height - y);
    }

    // A side handle changes only one dimension; the other is untouched.
    if moves_x && !moves_y {
        h = rect.h;
    }
    if moves_y && !moves_x {
        w = rect.w;
    }

    if let Some(ratio) = ratio {
        if moves_x && moves_y || moves_x {
            h = (w / ratio).round();
        } else {
            w = (h * ratio).round();
        }
        if x + w > width {
            w = width - x;
            h = (w / ratio).round();
        }
        if y + h > height {
            h = height - y;
            w = (h * ratio).round();
        }
        w = w.max(min_size);
        h = h.max(min_size);
    }

    clamp_to_image(Rect { x, y, w, h }, width, height)
}

/// The output size for a crop at a chosen long-edge resolution.
pub fn output_size(rect: Rect, long_edge: f64) -> Result<(f64, f64), String> {
    if long_edge <= 0.0 {
        return Err("the output long edge must be positive".to_string());
    }
    let long = rect.w.max(rect.h);
    let scale = long_edge / long;
    Ok((
        (rect.w * scale).round().max(1.0),
        (rect.h * scale).round().max(1.0),
    ))
}

/// Rule-of-thirds guide positions, as fractions of the crop.
pub fn thirds(rect: Rect) -> ([f64; 2], [f64; 2]) {
    (
        [rect.x + rect.w / 3.0, rect.x + rect.w * 2.0 / 3.0],
        [rect.y + rect.h / 3.0, rect.y + rect.h * 2.0 / 3.0],
    )
}

/// Maps a point in the preview back to source pixels, accounting for letterboxing.
pub fn preview_to_source(
    point: (f64, f64),
    preview: Rect,
    source_width: f64,
    source_height: f64,
) -> Result<(f64, f64), String> {
    if preview.w <= 0.0 || preview.h <= 0.0 {
        return Err("the preview must have a size".to_string());
    }
    let scale = (preview.w / source_width).min(preview.h / source_height);
    let drawn_width = source_width * scale;
    let drawn_height = source_height * scale;
    let offset_x = preview.x + (preview.w - drawn_width) / 2.0;
    let offset_y = preview.y + (preview.h - drawn_height) / 2.0;
    Ok((
        clamp(((point.0 - offset_x) / scale).round(), 0.0, source_width - 1.0),
        clamp(((point.1 - offset_y) / scale).round(), 0.0, source_height - 1.0),
    ))
}

/// A rotation-safe crop: rotates the rect into the upright source coordinates.
pub fn unrotate_rect(rect: Rect, source_width: f64, source_height: f64, turn: u32) -> Rect {
    match turn {
        0 => clamp_to_image(rect, source_width, source_height),
        180 => clamp_to_image(
            Rect {
                x: source_width - rect.x - rect.w,
                y: source_height - rect.y - rect.h,
                w: rect.w,
                h: rect.h,
            },
            source_width,
            source_height,
        ),
        90 => clamp_to_image(
            Rect {
                x: rect.y,
                y: source_width - rect.x - rect.w,
                w: rect.h,
                h: rect.w,
            },
            source_width,
            source_height,
        ),
        _ => clamp_to_image(
            Rect {
                x: source_height - rect.y - rect.h,
                y: rect.x,
                w: rect.h,
                h: rect.w,
            },
            source_width,
            source_height,
        ),
    }
}

fn fmt_rect(rect: Rect) -> String {
    format!("{},{},{},{}", rect.x, rect.y, rect.w, rect.h)
}

pub struct CropperApp;

impl crate::AppFeature for CropperApp {
    fn id(&self) -> u32 {
        25
    }
    fn key(&self) -> &'static str {
        "cropper"
    }
    fn name(&self) -> &'static str {
        "Cropper"
    }
    fn group(&self) -> &'static str {
        "media"
    }
    fn api(&self) -> &'static [&'static str] {
        &["fitAspect", "dragHandle", "clampToImage", "outputSize", "previewToSource", "unrotateRect"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["media", "ui"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Geometry is pure; the host draws handles and performs the pixel crop."
    }
    fn run(&self, c: &mut Checks) {
        let wide = fit_aspect(4000.0, 3000.0, Some(16.0 / 9.0), 0.0).expect("valid image");
        c.close("the 16:9 crop uses the full width", wide.w, 4000.0, 1e-9);
        c.close("and the matching height", wide.h, 2250.0, 1e-9);
        c.close("it is vertically centred", wide.y, 375.0, 1e-9);
        let square = fit_aspect(4000.0, 3000.0, Some(1.0), 0.0).expect("valid image");
        c.close("a square crop is limited by the short side", square.w, 3000.0, 1e-9);
        c.close("and is square", square.h, 3000.0, 1e-9);
        c.close("it is horizontally centred", square.x, 500.0, 1e-9);
        c.close(
            "a freeform fit is the whole image",
            fit_aspect(100.0, 50.0, None, 0.0).map(|r| r.w).unwrap_or(0.0),
            100.0,
            1e-9,
        );
        c.eq_str(
            "an inset shrinks the freeform fit",
            &fit_aspect(100.0, 50.0, None, 10.0).map(fmt_rect).unwrap_or_default(),
            "10,10,80,30",
        );
        c.ok("a zero image is rejected", fit_aspect(0.0, 10.0, Some(1.0), 0.0).is_err());
        c.ok("a zero ratio is rejected", fit_aspect(10.0, 10.0, Some(0.0), 0.0).is_err());

        let base = Rect { x: 100.0, y: 100.0, w: 200.0, h: 100.0 };
        let se = drag_handle(base, Handle::Se, 20.0, 10.0, 1000.0, 1000.0, None);
        c.close("the top-left corner is pinned when dragging the bottom-right", se.x, 100.0, 1e-9);
        c.close("the width grows with the drag", se.w, 220.0, 1e-9);
        c.close("the height grows too", se.h, 110.0, 1e-9);
        let nw = drag_handle(base, Handle::Nw, 10.0, 10.0, 1000.0, 1000.0, None);
        c.close("dragging the top-left moves the origin", nw.x, 110.0, 1e-9);
        c.close("and the width shrinks", nw.w, 190.0, 1e-9);
        c.close("the bottom-right stays put", nw.x + nw.w, 300.0, 1e-9);

        let east = drag_handle(base, Handle::E, 30.0, 99.0, 1000.0, 1000.0, None);
        c.close("an east drag does not change the height", east.h, 100.0, 1e-9);
        c.close("an east drag changes the width", east.w, 230.0, 1e-9);

        let overshoot = drag_handle(base, Handle::Nw, -500.0, -500.0, 1000.0, 1000.0, None);
        c.close("the origin is clamped to the image", overshoot.x, 0.0, 1e-9);
        c.close("and the other axis too", overshoot.y, 0.0, 1e-9);
        c.close("the pinned corner survives the clamp", overshoot.x + overshoot.w, 300.0, 1e-9);
        let shrink = drag_handle(base, Handle::Se, -900.0, -900.0, 1000.0, 1000.0, None);
        c.ok("a crop cannot collapse to nothing", shrink.w >= 16.0 && shrink.h >= 16.0);

        let locked = drag_handle(base, Handle::Se, 100.0, 0.0, 1000.0, 1000.0, Some(1.0));
        c.close("a 1:1 lock is preserved", locked.w / locked.h, 1.0, 0.02);
        let inside = drag_handle(base, Handle::Se, 5000.0, 5000.0, 1000.0, 1000.0, Some(1.0));
        c.ok(
            "the locked crop stays inside the image",
            inside.x + inside.w <= 1000.0 && inside.y + inside.h <= 1000.0,
        );

        c.eq_str(
            "the long edge sets the scale",
            &output_size(Rect { x: 0.0, y: 0.0, w: 400.0, h: 300.0 }, 1600.0)
                .map(|(w, h)| format!("{}x{}", w, h))
                .unwrap_or_default(),
            "1600x1200",
        );
        c.eq_str(
            "a portrait crop scales by its height",
            &output_size(Rect { x: 0.0, y: 0.0, w: 100.0, h: 400.0 }, 800.0)
                .map(|(w, h)| format!("{}x{}", w, h))
                .unwrap_or_default(),
            "200x800",
        );
        c.ok(
            "a zero output size is rejected",
            output_size(Rect { x: 0.0, y: 0.0, w: 10.0, h: 10.0 }, 0.0).is_err(),
        );

        let (vertical, horizontal) = thirds(Rect { x: 0.0, y: 0.0, w: 300.0, h: 90.0 });
        c.eq_str(
            "vertical guides split the width in three",
            &vertical.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "100,200",
        );
        c.eq_str(
            "horizontal guides split the height in three",
            &horizontal.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "30,60",
        );

        let preview = Rect { x: 0.0, y: 0.0, w: 400.0, h: 400.0 };
        let source = preview_to_source((50.0, 25.0), preview, 400.0, 200.0).expect("valid preview");
        c.close("the x coordinate maps through the scale", source.0, 50.0, 1e-9);
        c.close("a letterboxed preview clamps to the top edge", source.1, 0.0, 1e-9);
        let centred = preview_to_source((200.0, 200.0), preview, 400.0, 200.0).expect("valid preview");
        c.close("the centre maps to the source centre", centred.1, 100.0, 1e-9);

        let rect = Rect { x: 10.0, y: 20.0, w: 30.0, h: 40.0 };
        c.eq_str("a zero turn is identity", &fmt_rect(unrotate_rect(rect, 100.0, 200.0, 0)), "10,20,30,40");
        c.eq_str("a half turn mirrors both axes", &fmt_rect(unrotate_rect(rect, 100.0, 200.0, 180)), "60,140,30,40");
        let quarter = unrotate_rect(rect, 100.0, 200.0, 90);
        c.close("a quarter turn swaps the crop width", quarter.w, 40.0, 1e-9);
        c.close("and its height", quarter.h, 30.0, 1e-9);
        c.ok("the turned crop stays inside the image", quarter.x >= 0.0 && quarter.y >= 0.0);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CropperApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
