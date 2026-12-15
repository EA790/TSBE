//! sheet — the five-angle character sheet: projection, layout and consistent scale.
//!
//! A character sheet is a turntable: front, three-quarter, side, back, side. The
//! hard requirement is that the same model is the same size in every cell, so a
//! modeller can compare silhouettes. That means one scale is chosen from the
//! largest bounds across all five projections and applied to each, rather than
//! fitting every view to its own cell.
//!
//! Projection is orthographic — a character sheet is a technical drawing, not a
//! render, and a perspective view would make the back view smaller than the
//! front for no reason. Views rotate about Y; `Left` and `Right` are the same
//! angle with opposite signs.
//!
//! Simplified: no shading, no wireframe, no labels drawn (the layout reserves a
//! label strip and returns it, but text rendering is the panel's job), and no
//! per-view camera pitch. The maths is exact for what it claims.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Front,
    ThreeQuarter,
    Left,
    Back,
    Right,
}

impl View {
    /// The five views in the order a sheet reads, left to right.
    pub fn all() -> [View; 5] {
        [View::Front, View::ThreeQuarter, View::Left, View::Back, View::Right]
    }

    pub fn label(self) -> &'static str {
        match self {
            View::Front => "Front",
            View::ThreeQuarter => "3/4",
            View::Left => "Left",
            View::Back => "Back",
            View::Right => "Right",
        }
    }

    /// Camera yaw in radians. Front faces the camera (0), `Left` is the model's
    /// left side turned toward it.
    pub fn yaw(self) -> f64 {
        match self {
            View::Front => 0.0,
            View::ThreeQuarter => std::f64::consts::FRAC_PI_4,
            View::Left => std::f64::consts::FRAC_PI_2,
            View::Back => std::f64::consts::PI,
            View::Right => -std::f64::consts::FRAC_PI_2,
        }
    }
}

/// Orthographic projection after rotating the model about Y. X is right, Y is
/// up, so the result is (x, y) with no depth division.
pub fn project(p: Vec3, yaw: f64) -> (f64, f64) {
    let (s, c) = yaw.sin_cos();
    let x = p.x * c + p.z * s;
    (x, p.y)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn overlaps(&self, other: &Rect) -> bool {
        self.x < other.right() && other.x < self.right() && self.y < other.bottom() && other.y < self.bottom()
    }

    pub fn centre(&self) -> (f64, f64) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

/// Grid layout: `columns` cells per row, `gap` between them, `label` pixels at
/// the bottom of each cell reserved for the view name.
pub fn layout(views: &[View], cell: (f64, f64), columns: usize, gap: f64, label: f64) -> Vec<(View, Rect)> {
    let columns = columns.max(1);
    let mut out = Vec::with_capacity(views.len());
    for (i, view) in views.iter().enumerate() {
        let col = i % columns;
        let row = i / columns;
        out.push((
            *view,
            Rect::new(
                col as f64 * (cell.0 + gap),
                row as f64 * (cell.1 + gap),
                cell.0,
                cell.1 - label,
            ),
        ));
    }
    out
}

/// Overall sheet size for a layout.
pub fn sheet_size(views: usize, cell: (f64, f64), columns: usize, gap: f64) -> (f64, f64) {
    let columns = columns.max(1);
    let rows = (views + columns - 1) / columns;
    let w = columns as f64 * cell.0 + (columns.saturating_sub(1)) as f64 * gap;
    let h = rows as f64 * cell.1 + (rows.saturating_sub(1)) as f64 * gap;
    (w, h)
}

/// Bounds of a projected silhouette as `(min_x, min_y, max_x, max_y)`.
pub fn bounds(points: &[(f64, f64)]) -> Option<(f64, f64, f64, f64)> {
    let first = points.first()?;
    let mut out = (first.0, first.1, first.0, first.1);
    for p in points {
        out.0 = out.0.min(p.0);
        out.1 = out.1.min(p.1);
        out.2 = out.2.max(p.0);
        out.3 = out.3.max(p.1);
    }
    Some(out)
}

/// One scale and offset applied to every view, so sizes are comparable across
/// the sheet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub scale: f64,
    pub dx: f64,
    pub dy: f64,
}

impl Fit {
    pub fn apply(&self, p: (f64, f64)) -> (f64, f64) {
        (p.0 * self.scale + self.dx, p.1 * self.scale + self.dy)
    }
}

/// Choose a shared fit for several silhouettes into one cell. The scale comes
/// from the largest combined extent, so no view is clipped and every view uses
/// the same scale.
pub fn fit_shared(views: &[Vec<(f64, f64)>], cell: Rect, margin: f64) -> Option<Fit> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    for view in views {
        if let Some(b) = bounds(view) {
            any = true;
            min_x = min_x.min(b.0);
            min_y = min_y.min(b.1);
            max_x = max_x.max(b.2);
            max_y = max_y.max(b.3);
        }
    }
    if !any {
        return None;
    }
    let w = (max_x - min_x).max(1e-9);
    let h = (max_y - min_y).max(1e-9);
    let inner_w = (cell.w - 2.0 * margin).max(1e-9);
    let inner_h = (cell.h - 2.0 * margin).max(1e-9);
    let scale = (inner_w / w).min(inner_h / h);
    // Centre the shared bounds in the cell.
    let cx = (min_x + max_x) * 0.5;
    let cy = (min_y + max_y) * 0.5;
    let (ccx, ccy) = cell.centre();
    Some(Fit { scale, dx: ccx - cx * scale, dy: ccy - cy * scale })
}

/// Convenience: the five views of a model projected and fitted into a sheet.
pub fn build_sheet(model: &[Vec3], cell: Rect, margin: f64) -> Vec<(View, Vec<(f64, f64)>, Option<Fit>)> {
    let projected: Vec<(View, Vec<(f64, f64)>)> = View::all()
        .iter()
        .map(|v| (*v, model.iter().map(|p| project(*p, v.yaw())).collect()))
        .collect();
    let fits = {
        let all: Vec<Vec<(f64, f64)>> = projected.iter().map(|(_, p)| p.clone()).collect();
        fit_shared(&all, cell, margin)
    };
    projected
        .into_iter()
        .map(|(view, points)| {
            let placed = match fits {
                Some(f) => points.iter().map(|p| f.apply(*p)).collect(),
                None => points,
            };
            (view, placed, fits)
        })
        .collect()
}

pub struct SheetFeature;

impl Feature for SheetFeature {
    fn key(&self) -> &'static str {
        "studio.p5.sheet"
    }
    fn name(&self) -> &'static str {
        "Five-angle character sheet"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["View::all", "project", "layout", "fit_shared", "build_sheet"]
    }
    fn run(&self, c: &mut Checks) {
        // Five views with five distinct angles.
        let views = View::all();
        c.eq_usize("five views", views.len(), 5);
        let mut yaws: Vec<f64> = views.iter().map(|v| v.yaw()).collect();
        yaws.sort_by(|a, b| a.partial_cmp(b).unwrap());
        yaws.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        c.eq_usize("views are distinct", yaws.len(), 5);
        c.close("front is zero yaw", View::Front.yaw(), 0.0, 1e-12);
        c.close("left is +90", View::Left.yaw(), std::f64::consts::FRAC_PI_2, 1e-12);
        c.close("right is -90", View::Right.yaw(), -std::f64::consts::FRAC_PI_2, 1e-12);
        c.close("back is 180", View::Back.yaw(), std::f64::consts::PI, 1e-12);

        // A point on the camera axis does not move with yaw.
        let centre = project(Vec3::new(0.0, 1.0, 0.0), View::Back.yaw());
        c.close("centre x stays", centre.0, 0.0, 1e-12);
        c.close("centre y stays", centre.1, 1.0, 1e-12);

        // Front keeps x; back mirrors it.
        let p = Vec3::new(1.0, 0.0, 0.0);
        c.close("front keeps x", project(p, View::Front.yaw()).0, 1.0, 1e-12);
        c.close("back mirrors x", project(p, View::Back.yaw()).0, -1.0, 1e-12);
        // Left and right are mirrors of each other.
        c.close(
            "left and right mirror",
            project(p, View::Left.yaw()).0,
            -project(p, View::Right.yaw()).0,
            1e-12,
        );

        // Height is unaffected by yaw: the same model is the same size in every
        // cell, which is the sheet's whole point.
        let model = vec![
            Vec3::new(-0.3, 0.0, 0.0),
            Vec3::new(0.3, 0.0, 0.0),
            Vec3::new(0.0, 1.8, 0.0),
            Vec3::new(-0.2, 1.6, 0.4),
            Vec3::new(0.2, 1.6, -0.4),
        ];
        let heights: Vec<f64> = views
            .iter()
            .map(|v| {
                let pts: Vec<(f64, f64)> = model.iter().map(|p| project(*p, v.yaw())).collect();
                let b = bounds(&pts).unwrap();
                b.3 - b.1
            })
            .collect();
        c.ok("height identical across views", heights.iter().all(|h| (h - 1.8).abs() < 1e-9));

        // Layout: five cells, three per row, no overlaps.
        let cells = layout(&views, (256.0, 384.0), 3, 8.0, 28.0);
        c.eq_usize("one rect per view", cells.len(), 5);
        c.ok(
            "cells do not overlap",
            !cells
                .iter()
                .enumerate()
                .any(|(i, (_, a))| cells.iter().skip(i + 1).any(|(_, b)| a.overlaps(b))),
        );
        c.close("label strip reserved", cells[0].1.h, 384.0 - 28.0, 1e-9);
        c.close("second column starts after a gap", cells[1].1.x, 264.0, 1e-9);
        c.close("second row starts after a gap", cells[3].1.y, 392.0, 1e-9);
        let (w, h) = sheet_size(5, (256.0, 384.0), 3, 8.0);
        c.close("sheet width three cells", w, 3.0 * 256.0 + 2.0 * 8.0, 1e-9);
        c.close("sheet height two rows", h, 2.0 * 384.0 + 8.0, 1e-9);

        // Shared fit keeps every view inside its cell and preserves aspect.
        let inner = Rect::new(0.0, 0.0, 256.0, 300.0);
        let sheet = build_sheet(&model, inner, 12.0);
        c.eq_usize("sheet has five views", sheet.len(), 5);
        c.ok(
            "every point lands inside the cell",
            sheet.iter().all(|(_, pts, _)| {
                pts.iter().all(|p| p.0 >= 0.0 && p.0 <= 256.0 && p.1 >= 0.0 && p.1 <= 300.0)
            }),
        );
        let scales: Vec<f64> = sheet.iter().filter_map(|(_, _, f)| f.map(|f| f.scale)).collect();
        c.ok("one shared scale", scales.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-12));
        c.ok("scale is positive", scales.first().map(|s| *s > 0.0).unwrap_or(false));

        // Fitting an empty model yields no fit rather than NaN geometry.
        c.ok("empty bounds is none", bounds(&[]).is_none());
        c.ok("empty fit is none", fit_shared(&[Vec::new()], inner, 12.0).is_none());
        c.ok("empty sheet still lists views", build_sheet(&[], inner, 12.0).len() == 5);

        // Labels are unique, so the panel can name each cell.
        let mut labels: Vec<&str> = views.iter().map(|v| v.label()).collect();
        labels.sort();
        labels.dedup();
        c.eq_usize("unique labels", labels.len(), 5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        SheetFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn rotating_a_full_turn_returns_the_front_view() {
        let p = Vec3::new(0.4, 0.7, -0.2);
        let a = project(p, 0.0);
        let b = project(p, std::f64::consts::TAU);
        assert!((a.0 - b.0).abs() < 1e-12);
        assert!((a.1 - b.1).abs() < 1e-12);
    }

    #[test]
    fn fit_shared_centres_the_bounds() {
        let cell = Rect::new(0.0, 0.0, 100.0, 100.0);
        let pts = vec![(-1.0, -1.0), (1.0, 1.0)];
        let fit = fit_shared(&[pts.clone()], cell, 10.0).unwrap();
        let (x, y) = fit.apply((0.0, 0.0));
        assert!((x - 50.0).abs() < 1e-9);
        assert!((y - 50.0).abs() < 1e-9);
    }

    #[test]
    fn layout_wraps_rows_and_is_stable() {
        let views = View::all();
        let a = layout(&views, (10.0, 10.0), 2, 1.0, 0.0);
        let b = layout(&views, (10.0, 10.0), 2, 1.0, 0.0);
        assert_eq!(a, b);
        assert_eq!(a[2].1.y, 11.0);
    }
}
