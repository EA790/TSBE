//! Camera controller, ported from `games/core/camera2d.ts`.
//!
//! World coordinates are the game's logical pixels; the camera maps them to a
//! viewport. Zoom is anchored: the world point under the cursor stays under the
//! cursor. Shake is trauma-squared noise on a damped clock.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug)]
pub struct Viewport {
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct CameraBounds {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

pub struct Camera2D {
    pub x: f64,
    pub y: f64,
    pub zoom: f64,
    pub min_zoom: f64,
    pub max_zoom: f64,
    pub bounds: Option<CameraBounds>,
    trauma: f64,
    clock: f64,
    view: Viewport,
}

impl Camera2D {
    pub fn new(view: Viewport) -> Self {
        Camera2D {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            min_zoom: 0.5,
            max_zoom: 3.0,
            bounds: None,
            trauma: 0.0,
            clock: 0.0,
            view,
        }
    }

    pub fn world_to_screen(&self, wx: f64, wy: f64) -> Point {
        Point {
            x: (wx - self.x) * self.zoom + self.view.w / 2.0,
            y: (wy - self.y) * self.zoom + self.view.h / 2.0,
        }
    }

    pub fn screen_to_world(&self, sx: f64, sy: f64) -> Point {
        Point {
            x: (sx - self.view.w / 2.0) / self.zoom + self.x,
            y: (sy - self.view.h / 2.0) / self.zoom + self.y,
        }
    }

    /// Drags the scene by a screen-space delta.
    pub fn pan(&mut self, screen_dx: f64, screen_dy: f64) {
        self.x -= screen_dx / self.zoom;
        self.y -= screen_dy / self.zoom;
        self.clamp_to_bounds();
    }

    /// Zooms by `factor`, keeping `(sx, sy)` pinned.
    pub fn zoom_at(&mut self, factor: f64, sx: Option<f64>, sy: Option<f64>) {
        let sx = sx.unwrap_or(self.view.w / 2.0);
        let sy = sy.unwrap_or(self.view.h / 2.0);
        let before = self.screen_to_world(sx, sy);
        self.zoom = clamp(self.zoom * factor, self.min_zoom, self.max_zoom);
        let after = self.screen_to_world(sx, sy);
        self.x += before.x - after.x;
        self.y += before.y - after.y;
        self.clamp_to_bounds();
    }

    /// Adds trauma in `[0, 1]`; callers usually add 0.2..0.5.
    pub fn shake(&mut self, amount: f64) {
        self.trauma = clamp(self.trauma + amount, 0.0, 1.0);
    }

    /// Current shake offset in screen pixels.
    pub fn offset(&self) -> Point {
        let power = self.trauma * self.trauma;
        if power <= 0.0 {
            return Point { x: 0.0, y: 0.0 };
        }
        Point {
            x: (self.clock * 47.3).sin() * 14.0 * power,
            y: (self.clock * 39.1).cos() * 14.0 * power,
        }
    }

    pub fn update(&mut self, dt: f64) {
        self.clock += dt;
        self.trauma = (self.trauma - dt * 1.6).max(0.0);
    }

    fn clamp_to_bounds(&mut self) {
        let Some(b) = self.bounds else { return };
        let half_w = self.view.w / (2.0 * self.zoom);
        let half_h = self.view.h / (2.0 * self.zoom);
        self.x = if b.w <= half_w * 2.0 {
            b.x + b.w / 2.0
        } else {
            clamp(self.x, b.x + half_w, b.x + b.w - half_w)
        };
        self.y = if b.h <= half_h * 2.0 {
            b.y + b.h / 2.0
        } else {
            clamp(self.y, b.y + half_h, b.y + b.h - half_h)
        };
    }
}

pub struct Camera2dFeature;

impl Feature for Camera2dFeature {
    fn key(&self) -> &'static str {
        "camera2d"
    }

    fn name(&self) -> &'static str {
        "Camera controller (pan, zoom, shake)"
    }

    fn id(&self) -> u32 {
        3
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Camera2D.worldToScreen",
            "screenToWorld",
            "pan",
            "zoomAt",
            "shake",
            "offset",
            "update",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut cam = Camera2D::new(Viewport { w: 800.0, h: 600.0 });
        cam.x = 100.0;
        cam.y = 50.0;
        let s = cam.world_to_screen(100.0, 50.0);
        c.close("centre maps to viewport centre", s.x, 400.0, 1e-9);
        c.close("centre maps vertically", s.y, 300.0, 1e-9);

        let back = cam.screen_to_world(123.0, 456.0);
        c.close("screen to world x", back.x, 100.0 + (123.0 - 400.0), 1e-6);
        c.close("screen to world y", back.y, 50.0 + (456.0 - 300.0), 1e-6);

        let anchor = cam.screen_to_world(170.0, 210.0);
        cam.zoom_at(2.0, Some(170.0), Some(210.0));
        let again = cam.screen_to_world(170.0, 210.0);
        c.close("zoom anchor x", again.x, anchor.x, 1e-6);
        c.close("zoom anchor y", again.y, anchor.y, 1e-6);
        c.close("zoom applied", cam.zoom, 2.0, 1e-9);

        cam.zoom_at(100.0, Some(0.0), Some(0.0));
        c.close("zoom clamps at max", cam.zoom, cam.max_zoom, 1e-9);
        cam.zoom_at(0.0001, Some(0.0), Some(0.0));
        c.close("zoom clamps at min", cam.zoom, cam.min_zoom, 1e-9);

        cam.shake(0.5);
        let shaken = cam.offset();
        c.ok("shake offsets", shaken.x.abs() + shaken.y.abs() > 0.0);
        for _ in 0..120 {
            cam.update(1.0 / 60.0);
        }
        let rest = cam.offset();
        c.close("shake decays to rest x", rest.x, 0.0, 1e-12);
        c.close("shake decays to rest y", rest.y, 0.0, 1e-12);

        let mut bounded = Camera2D::new(Viewport { w: 800.0, h: 600.0 });
        bounded.bounds = Some(CameraBounds {
            x: 0.0,
            y: 0.0,
            w: 2000.0,
            h: 2000.0,
        });
        bounded.pan(-100000.0, -100000.0);
        c.ok("pan stops at the right edge", bounded.x <= 2000.0 - 400.0 + 0.001);
        c.ok("pan stops at the bottom edge", bounded.y <= 2000.0 - 300.0 + 0.001);
    }
}
