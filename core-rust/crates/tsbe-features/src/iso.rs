//! Isometric grid, ported from `games/world/iso.ts`.
//!
//! Diamond tiles on a 2:1 grid with an elevation offset. Screen↔tile conversion
//! is exact for tile centres, and draw order is a painter's sort by (x + y), the
//! depth that keeps a taller tile in front of the one behind it.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug)]
pub struct IsoConfig {
    pub half_w: f64,
    pub half_h: f64,
    pub elevation_step: f64,
}

impl Default for IsoConfig {
    fn default() -> Self {
        IsoConfig {
            half_w: 64.0,
            half_h: 32.0,
            elevation_step: 18.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct IsoPoint {
    pub x: f64,
    pub y: f64,
}

pub fn iso_to_screen(tx: f64, ty: f64, elevation: f64, cfg: IsoConfig) -> IsoPoint {
    IsoPoint {
        x: (tx - ty) * cfg.half_w,
        y: (tx + ty) * cfg.half_h - elevation * cfg.elevation_step,
    }
}

pub fn screen_to_iso(x: f64, y: f64, cfg: IsoConfig) -> IsoPoint {
    IsoPoint {
        x: (x / cfg.half_w + y / cfg.half_h) / 2.0,
        y: (y / cfg.half_h - x / cfg.half_w) / 2.0,
    }
}

/// Rounds a screen point to the tile containing it.
pub fn pick_tile(x: f64, y: f64, cfg: IsoConfig) -> (i32, i32) {
    let p = screen_to_iso(x, y, cfg);
    ((p.x + 0.5).floor() as i32, (p.y + 0.5).floor() as i32)
}

/// Painter's depth: back-to-front for a diamond grid.
pub fn iso_depth(tx: i32, ty: i32) -> i32 {
    tx + ty
}

#[derive(Clone, Copy, Debug)]
pub struct IsoDrawable {
    pub tx: i32,
    pub ty: i32,
    pub elevation: f64,
}

impl IsoDrawable {
    pub fn new(tx: i32, ty: i32) -> Self {
        IsoDrawable {
            tx,
            ty,
            elevation: 0.0,
        }
    }
}

/// Sorts in place by depth, ties broken by x so the order is stable.
pub fn sort_for_draw(items: &mut [IsoDrawable]) {
    items.sort_by_key(|item| (iso_depth(item.tx, item.ty), item.tx));
}

/// The four screen corners of a tile, for hit testing and outlines.
pub fn tile_corners(tx: f64, ty: f64, elevation: f64, cfg: IsoConfig) -> [IsoPoint; 4] {
    [
        iso_to_screen(tx - 0.5, ty - 0.5, elevation, cfg),
        iso_to_screen(tx + 0.5, ty - 0.5, elevation, cfg),
        iso_to_screen(tx + 0.5, ty + 0.5, elevation, cfg),
        iso_to_screen(tx - 0.5, ty + 0.5, elevation, cfg),
    ]
}

pub struct IsoFeature;

impl Feature for IsoFeature {
    fn key(&self) -> &'static str {
        "iso"
    }

    fn name(&self) -> &'static str {
        "Isometric grid"
    }

    fn id(&self) -> u32 {
        25
    }

    fn group(&self) -> &'static str {
        "world"
    }

    fn api(&self) -> &'static [&'static str] {
        &["isoToScreen", "screenToIso", "pickTile", "sortForDraw", "tileCorners"]
    }

    fn run(&self, c: &mut Checks) {
        let cfg = IsoConfig::default();
        let origin = iso_to_screen(0.0, 0.0, 0.0, cfg);
        c.close("origin maps to origin", origin.x, 0.0, 1e-9);
        c.close("origin y maps to origin", origin.y, 0.0, 1e-9);
        let east = iso_to_screen(1.0, 0.0, 0.0, cfg);
        c.close("east steps right", east.x, 64.0, 1e-9);
        c.close("east steps down", east.y, 32.0, 1e-9);
        let south = iso_to_screen(0.0, 1.0, 0.0, cfg);
        c.close("south steps left", south.x, -64.0, 1e-9);
        c.close("south steps down", south.y, 32.0, 1e-9);

        let raised = iso_to_screen(0.0, 0.0, 2.0, cfg);
        c.close("elevation lifts the tile", raised.y, -36.0, 1e-9);
        c.close("elevation does not shift x", raised.x, 0.0, 1e-9);

        let screen = iso_to_screen(3.0, 1.0, 0.0, cfg);
        let back = screen_to_iso(screen.x, screen.y, cfg);
        c.close("screen to tile x", back.x, 3.0, 1e-9);
        c.close("screen to tile y", back.y, 1.0, 1e-9);

        c.ok("centre picks the origin tile", pick_tile(0.0, 0.0, cfg) == (0, 0));
        c.ok(
            "inside a tile picks that tile",
            pick_tile(64.0, 32.0, cfg) == (1, 0),
        );

        let mut sorted = vec![
            IsoDrawable::new(2, 0),
            IsoDrawable::new(0, 0),
            IsoDrawable::new(1, 1),
        ];
        sort_for_draw(&mut sorted);
        let order: Vec<(i32, i32)> = sorted.iter().map(|p| (p.tx, p.ty)).collect();
        c.eq_str(
            "painter order is back to front",
            &format!("{order:?}"),
            "[(0, 0), (1, 1), (2, 0)]",
        );

        let corners = tile_corners(0.0, 0.0, 0.0, cfg);
        c.eq_usize("tile has four corners", corners.len(), 4);
        c.close("left corner x", corners[3].x, -64.0, 1e-9);
        c.close("bottom corner y", corners[2].y, 32.0, 1e-9);
        c.ok(
            "further tiles draw later",
            iso_depth(1, 1) > iso_depth(1, 0),
        );
    }
}
