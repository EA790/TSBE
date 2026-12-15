//! HUD manager, ported from `games/ui/hud.ts`.
//!
//! Anchored layout with safe-area insets. Items declare an anchor and an offset;
//! layout resolves them to rectangles once, and hit testing walks the topmost
//! visible item. Resizing the window or rotating the device only re-runs layout.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeInsets {
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub left: f64,
}

#[derive(Clone, Debug)]
pub struct HudItem {
    pub id: String,
    /// Anchor such as `tl`, `tc`, `mc`, `br`.
    pub anchor: String,
    /// Offset from the anchored corner, inward positive.
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub z: f64,
    pub visible: bool,
    /// When set, the item ignores pointer events (decorative).
    pub inert: bool,
}

impl HudItem {
    pub fn new(id: &str, anchor: &str, x: f64, y: f64, w: f64, h: f64) -> Self {
        HudItem {
            id: id.to_string(),
            anchor: anchor.to_string(),
            x,
            y,
            w,
            h,
            z: 0.0,
            visible: true,
            inert: false,
        }
    }

    pub fn z(mut self, z: f64) -> Self {
        self.z = z;
        self
    }

    pub fn inert(mut self) -> Self {
        self.inert = true;
        self
    }
}

pub struct HudManager {
    items: Vec<HudItem>,
    rects: Vec<(String, Rect)>,
    screen_w: f64,
    screen_h: f64,
    safe: SafeInsets,
}

impl HudManager {
    pub fn new(screen_w: f64, screen_h: f64, safe: SafeInsets) -> Self {
        HudManager {
            items: Vec::new(),
            rects: Vec::new(),
            screen_w,
            screen_h,
            safe,
        }
    }

    pub fn add(&mut self, item: HudItem) -> Result<(), String> {
        if self.items.iter().any(|seen| seen.id == item.id) {
            return Err(format!("duplicate HUD item {}", item.id));
        }
        self.items.push(item);
        self.layout();
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&HudItem> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn rect(&self, id: &str) -> Option<Rect> {
        self.rects
            .iter()
            .find(|(seen, _)| seen == id)
            .map(|(_, rect)| *rect)
    }

    pub fn set_visible(&mut self, id: &str, visible: bool) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.visible = visible;
        }
    }

    pub fn resize(&mut self, w: f64, h: f64, safe: Option<SafeInsets>) {
        self.screen_w = w;
        self.screen_h = h;
        if let Some(safe) = safe {
            self.safe = safe;
        }
        self.layout();
    }

    pub fn layout(&mut self) {
        let width = self.screen_w;
        let height = self.screen_h;
        let safe = self.safe;
        self.rects.clear();
        for item in &self.items {
            let left = safe.left + item.x;
            let right = width - safe.right - item.x;
            let top = safe.top + item.y;
            let bottom = height - safe.bottom - item.y;
            let mut x = left;
            let mut y = top;
            if item.anchor.ends_with('c') {
                x = (width - item.w) / 2.0 + item.x;
            }
            if item.anchor.ends_with('r') {
                x = right - item.w;
            }
            if item.anchor.starts_with('m') {
                y = (height - item.h) / 2.0 + item.y;
            }
            if item.anchor.starts_with('b') {
                y = bottom - item.h;
            }
            self.rects.push((
                item.id.clone(),
                Rect {
                    x,
                    y,
                    w: item.w,
                    h: item.h,
                },
            ));
        }
    }

    /// Topmost interactive item at a point.
    pub fn hit(&self, px: f64, py: f64) -> Option<String> {
        let mut candidates: Vec<&HudItem> = self
            .items
            .iter()
            .filter(|item| item.visible && !item.inert)
            .collect();
        candidates.sort_by(|a, b| {
            b.z.partial_cmp(&a.z)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for item in candidates {
            if let Some(rect) = self.rect(&item.id) {
                if px >= rect.x && px <= rect.x + rect.w && py >= rect.y && py <= rect.y + rect.h {
                    return Some(item.id.clone());
                }
            }
        }
        None
    }

    pub fn visible_ids(&self) -> Vec<String> {
        self.items
            .iter()
            .filter(|item| item.visible)
            .map(|item| item.id.clone())
            .collect()
    }

    /// Rectangles for a renderer, already resolved.
    pub fn snapshot(&self) -> Vec<(HudItem, Rect)> {
        let mut out: Vec<(HudItem, Rect)> = self
            .items
            .iter()
            .filter(|item| item.visible)
            .filter_map(|item| self.rect(&item.id).map(|rect| (item.clone(), rect)))
            .collect();
        out.sort_by(|a, b| a.0.z.partial_cmp(&b.0.z).unwrap_or(std::cmp::Ordering::Equal));
        out
    }
}

fn safe(top: f64, right: f64, bottom: f64, left: f64) -> SafeInsets {
    SafeInsets {
        top,
        right,
        bottom,
        left,
    }
}

pub struct HudFeature;

impl Feature for HudFeature {
    fn key(&self) -> &'static str {
        "hud"
    }

    fn name(&self) -> &'static str {
        "HUD manager"
    }

    fn id(&self) -> u32 {
        28
    }

    fn group(&self) -> &'static str {
        "ui"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "HudManager.add",
            "layout",
            "hit",
            "resize",
            "snapshot",
            "setVisible",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut hud = HudManager::new(800.0, 600.0, safe(20.0, 5.0, 10.0, 5.0));
        hud.add(HudItem::new("back", "tl", 10.0, 10.0, 60.0, 40.0))
            .unwrap();
        hud.add(HudItem::new("title", "tc", 0.0, 12.0, 200.0, 40.0))
            .unwrap();
        hud.add(HudItem::new("confirm", "br", 10.0, 10.0, 100.0, 50.0).z(2.0))
            .unwrap();
        hud.add(HudItem::new("frame", "mc", 0.0, 0.0, 20.0, 20.0).inert())
            .unwrap();

        let back = hud.rect("back").unwrap();
        c.close("top-left honours the safe inset x", back.x, 15.0, 1e-9);
        c.close("top-left honours the safe inset y", back.y, 30.0, 1e-9);
        c.close("top-left keeps its size", back.w, 60.0, 1e-9);
        let title = hud.rect("title").unwrap();
        c.close("top-centre is centred", title.x + 100.0, 400.0, 1e-9);
        let confirm = hud.rect("confirm").unwrap();
        c.close("bottom-right is inset", confirm.x + 100.0, 785.0, 1e-9);
        c.close("bottom row is inset", confirm.y + 50.0, 580.0, 1e-9);
        c.close("centre anchor", hud.rect("frame").unwrap().x, 390.0, 1e-9);

        c.eq_str(
            "hits the back button",
            hud.hit(20.0, 40.0).as_deref().unwrap_or(""),
            "back",
        );
        c.eq_str(
            "hits the confirm button",
            hud.hit(700.0, 540.0).as_deref().unwrap_or(""),
            "confirm",
        );
        c.ok("inert items do not take hits", hud.hit(400.0, 300.0).is_none());
        c.ok("empty space returns null", hud.hit(500.0, 300.0).is_none());

        hud.set_visible("confirm", false);
        c.ok("hidden items are not hit", hud.hit(700.0, 540.0).is_none());
        c.ok(
            "hidden items leave the visible list",
            !hud.visible_ids().iter().any(|id| id == "confirm"),
        );

        // Laying out again after a rotation moves the anchored items.
        hud.resize(600.0, 800.0, Some(SafeInsets { top: 0.0, ..safe(0.0, 5.0, 10.0, 5.0) }));
        c.close("resize reapplies insets", hud.rect("back").unwrap().y, 10.0, 1e-9);
        c.close(
            "resize re-centres",
            hud.rect("title").unwrap().x + 100.0,
            300.0,
            1e-9,
        );

        c.ok(
            "duplicate ids are rejected",
            hud.add(HudItem::new("back", "tl", 0.0, 0.0, 1.0, 1.0)).is_err(),
        );
        c.eq_usize("snapshot lists visible items", hud.snapshot().len(), 3);
    }
}
