//! Mini-map, ported from `games/ui/minimap.ts`.
//!
//! Maps a world rectangle into a screen rectangle with uniform scale (letterbox,
//! never stretch), and back. The viewport box, unit markers and click-to-world
//! all come from the same projection, so they cannot disagree.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub x: f64,
    pub y: f64,
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlacedMarker {
    pub x: f64,
    pub y: f64,
    pub kind: String,
    pub pinned: bool,
}

pub struct Minimap {
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
    world: Rect,
    screen: Rect,
}

impl Minimap {
    pub fn new(world: Rect, screen: Rect, padding: f64) -> Result<Self, String> {
        if world.w <= 0.0 || world.h <= 0.0 {
            return Err("world rect must have area".to_string());
        }
        if screen.w <= 0.0 || screen.h <= 0.0 {
            return Err("screen rect must have area".to_string());
        }
        let pad = padding.max(0.0);
        let avail_w = screen.w - pad * 2.0;
        let avail_h = screen.h - pad * 2.0;
        let scale = (avail_w / world.w).min(avail_h / world.h);
        let drawn_w = world.w * scale;
        let drawn_h = world.h * scale;
        Ok(Minimap {
            scale,
            offset_x: screen.x + (screen.w - drawn_w) / 2.0,
            offset_y: screen.y + (screen.h - drawn_h) / 2.0,
            world,
            screen,
        })
    }

    pub fn to_screen(&self, wx: f64, wy: f64) -> (f64, f64) {
        (
            self.offset_x + (wx - self.world.x) * self.scale,
            self.offset_y + (wy - self.world.y) * self.scale,
        )
    }

    pub fn to_world(&self, sx: f64, sy: f64) -> (f64, f64) {
        (
            self.world.x + (sx - self.offset_x) / self.scale,
            self.world.y + (sy - self.offset_y) / self.scale,
        )
    }

    /// Clamps a world point into the drawn area, for edge-pinned markers.
    pub fn clamp(&self, wx: f64, wy: f64) -> (f64, f64) {
        (
            wx.max(self.world.x)
                .min(self.world.x + self.world.w),
            wy.max(self.world.y)
                .min(self.world.y + self.world.h),
        )
    }

    /// Marker positions, edge-pinned, with the kind preserved.
    pub fn markers(&self, list: Vec<Marker>) -> Vec<PlacedMarker> {
        list.into_iter()
            .map(|marker| {
                let (cx, cy) = self.clamp(marker.x, marker.y);
                let (x, y) = self.to_screen(cx, cy);
                PlacedMarker {
                    x,
                    y,
                    kind: marker.kind,
                    pinned: cx != marker.x || cy != marker.y,
                }
            })
            .collect()
    }

    /// Screen-space rectangle representing the camera's world view.
    pub fn viewport(&self, view: Rect) -> Rect {
        let (x, y) = self.to_screen(view.x, view.y);
        Rect {
            x,
            y,
            w: (view.w * self.scale).min(self.world.w * self.scale),
            h: (view.h * self.scale).min(self.world.h * self.scale),
        }
    }

    /// Click on the mini-map; returns `None` when outside the drawn map.
    pub fn pick(&self, sx: f64, sy: f64) -> Option<(f64, f64)> {
        let w = self.world.w * self.scale;
        let h = self.world.h * self.scale;
        if sx < self.offset_x
            || sy < self.offset_y
            || sx > self.offset_x + w
            || sy > self.offset_y + h
        {
            return None;
        }
        Some(self.to_world(sx, sy))
    }

    pub fn screen(&self) -> Rect {
        self.screen
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    Rect { x, y, w, h }
}

pub struct MinimapFeature;

impl Feature for MinimapFeature {
    fn key(&self) -> &'static str {
        "minimap"
    }

    fn name(&self) -> &'static str {
        "Mini-map"
    }

    fn id(&self) -> u32 {
        29
    }

    fn group(&self) -> &'static str {
        "ui"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Minimap.toScreen", "toWorld", "pick", "markers", "viewport"]
    }

    fn run(&self, c: &mut Checks) {
        let map = Minimap::new(
            rect(0.0, 0.0, 2000.0, 1000.0),
            rect(100.0, 50.0, 200.0, 200.0),
            0.0,
        )
        .unwrap();
        // Uniform scale: min(200/2000, 200/1000) = 0.1, letterboxed vertically.
        c.close("uniform scale", map.scale, 0.1, 1e-9);
        let origin = map.to_screen(0.0, 0.0);
        c.close("world origin maps inside the frame", origin.0, 100.0, 1e-9);
        c.close("letterbox offset is applied", origin.1, 100.0, 1e-9);

        let mid = map.to_screen(1000.0, 500.0);
        c.close("midpoint x", mid.0, 200.0, 1e-9);
        c.close("midpoint y", mid.1, 150.0, 1e-9);
        let back = map.to_world(mid.0, mid.1);
        c.close("round trip x", back.0, 1000.0, 1e-9);
        c.close("round trip y", back.1, 500.0, 1e-9);

        let picked = map.pick(200.0, 150.0).unwrap_or((-1.0, -1.0));
        c.close("click picks the right world x", picked.0, 1000.0, 1e-9);
        c.ok("clicks outside the frame are ignored", map.pick(0.0, 0.0).is_none());

        let crowd = map.markers(vec![
            Marker {
                x: 500.0,
                y: 250.0,
                kind: "army".to_string(),
            },
            Marker {
                x: 5000.0,
                y: 250.0,
                kind: "fleet".to_string(),
            },
        ]);
        c.ok("inside marker is not pinned", !crowd[0].pinned);
        c.ok("outside marker is pinned to the edge", crowd[1].pinned);
        c.ok("pinned marker stays inside the frame", crowd[1].x <= 300.0);

        let vp = map.viewport(rect(800.0, 400.0, 400.0, 200.0));
        c.close("viewport width scales", vp.w, 40.0, 1e-9);
        c.close("viewport height scales", vp.h, 20.0, 1e-9);
        c.ok(
            "zero-area world is rejected",
            Minimap::new(
                rect(0.0, 0.0, 0.0, 10.0),
                rect(0.0, 0.0, 10.0, 10.0),
                0.0
            )
            .is_err(),
        );
    }
}
