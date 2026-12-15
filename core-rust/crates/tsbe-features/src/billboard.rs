//! World-anchored billboard labels, ported from `games/three/billboard.ts`.
//!
//! The work is all in screen space: project the anchor and drop anything behind
//! the eye, scale with distance, fade past a range, clamp off-screen anchors to
//! the border, then declutter by priority so a hovered unit wins over a
//! background village.

use crate::math3d::project_ndc;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;
use tsbe_core::{clamp, clamp01};

#[derive(Clone, Debug)]
pub struct BillboardItem {
    pub id: String,
    pub position: Vec3,
    pub text: String,
    /// Higher wins when two labels overlap.
    pub priority: f64,
    /// Screen-space nudge in pixels, applied after projection.
    pub offset: (f64, f64),
    /// Extra size multiplier.
    pub scale: f64,
}

impl BillboardItem {
    pub fn new(id: &str, position: Vec3) -> Self {
        BillboardItem {
            id: id.to_string(),
            position,
            text: String::new(),
            priority: 0.0,
            offset: (0.0, 0.0),
            scale: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BillboardPlacement {
    pub id: String,
    /// Screen position in pixels, origin top-left.
    pub x: f64,
    pub y: f64,
    pub scale: f64,
    pub alpha: f64,
    pub text: String,
    /// False when the anchor is behind the camera or faded out.
    pub visible: bool,
    /// True when the anchor was pushed to the screen border.
    pub clamped: bool,
    /// True when a higher-priority label covered this one.
    pub hidden: bool,
    pub distance: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BillboardStats {
    pub anchors: usize,
    pub projected: usize,
    pub drawn: usize,
    pub behind: usize,
    pub faded: usize,
    pub clamped: usize,
    pub hidden: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct BillboardOptions {
    /// Distance where fading begins.
    pub fade_start: f64,
    /// Distance where the label is gone.
    pub fade_end: f64,
    /// Reference distance for size normalisation.
    pub ref_distance: f64,
    /// Base scale at the reference distance.
    pub base_scale: f64,
    /// Keep off-screen anchors on the border instead of dropping them.
    pub clamp_to_edge: bool,
    /// Resolve overlaps by priority.
    pub declutter: bool,
    /// Screen-space gap between decluttered labels, in pixels.
    pub padding: f64,
}

impl Default for BillboardOptions {
    fn default() -> Self {
        BillboardOptions {
            fade_start: 60.0,
            fade_end: 140.0,
            ref_distance: 10.0,
            base_scale: 1.0,
            clamp_to_edge: true,
            declutter: true,
            padding: 2.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.x0 < b.x1 && b.x0 < a.x1 && a.y0 < b.y1 && b.y0 < a.y1
}

/// Default estimate: a monospaced-ish box, generous enough to avoid collisions.
fn default_measure(text: &str, scale: f64) -> (f64, f64) {
    (
        (text.chars().count() as f64 * 7.0 + 8.0).max(8.0) * scale,
        18.0 * scale,
    )
}

#[derive(Clone, Debug)]
pub struct BillboardLayer {
    pub width: usize,
    pub height: usize,
    items: Vec<BillboardItem>,
    options: BillboardOptions,
    last_stats: BillboardStats,
}

impl BillboardLayer {
    pub fn new(width: usize, height: usize, options: BillboardOptions) -> Result<Self, String> {
        if width < 1 || height < 1 {
            return Err("a billboard layer needs a viewport".to_string());
        }
        if options.fade_end <= options.fade_start {
            return Err("fadeEnd must follow fadeStart".to_string());
        }
        Ok(BillboardLayer { width, height, items: Vec::new(), options, last_stats: BillboardStats::default() })
    }

    pub fn size(&self) -> usize {
        self.items.len()
    }

    pub fn add(&mut self, item: BillboardItem) -> Result<(), String> {
        if self.items.iter().any(|i| i.id == item.id) {
            return Err(format!("duplicate billboard {}", item.id));
        }
        self.items.push(item);
        Ok(())
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|i| i.id != id);
        self.items.len() != before
    }

    pub fn get(&self, id: &str) -> Option<&BillboardItem> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Projects and resolves every anchor for this frame.
    pub fn layout(&mut self, view_projection: &[f64; 16], eye: Vec3) -> Vec<BillboardPlacement> {
        let mut placed: Vec<BillboardPlacement> = Vec::new();
        let mut behind = 0;
        let mut faded = 0;
        let mut clamped = 0;

        for item in &self.items {
            let distance = item.position.sub(eye).length();
            let text = item.text.clone();

            let Some(ndc) = project_ndc(view_projection, item.position) else {
                behind += 1;
                placed.push(self.placement(item, 0.0, 0.0, 0.0, 0.0, false, false, distance));
                continue;
            };

            // Distance scaling keeps the apparent size roughly constant.
            let grow = clamp(self.options.ref_distance / distance.max(1e-3), 0.35, 3.0);
            let scale = self.options.base_scale * grow * item.scale;
            let alpha = 1.0
                - clamp01(
                    (distance - self.options.fade_start)
                        / (self.options.fade_end - self.options.fade_start),
                );
            if alpha <= 0.001 {
                faded += 1;
                placed.push(self.placement(item, 0.0, 0.0, scale, 0.0, false, false, distance));
                continue;
            }

            let (ox, oy) = item.offset;
            let mut x = (ndc.x * 0.5 + 0.5) * self.width as f64 + ox;
            // NDC +y is up; canvas y grows downward.
            let mut y = (0.5 - ndc.y * 0.5) * self.height as f64 + oy;
            let (box_w, box_h) = default_measure(&text, scale);
            let margin_x = box_w / 2.0;
            let margin_y = box_h / 2.0;

            let on_screen = x >= 0.0
                && x <= self.width as f64
                && y >= 0.0
                && y <= self.height as f64;
            if !on_screen {
                if !self.options.clamp_to_edge {
                    placed.push(self.placement(item, x, y, scale, alpha, false, false, distance));
                    continue;
                }
                x = clamp(x, margin_x, self.width as f64 - margin_x);
                y = clamp(y, margin_y, self.height as f64 - margin_y);
                clamped += 1;
            }

            placed.push(self.placement(item, x, y, scale, alpha, true, !on_screen, distance));
        }

        // Nearest first, so a close label is considered before a distant one.
        placed.sort_by(|a, b| {
            a.distance
                .partial_cmp(&b.distance)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });

        let mut visible_count = 0;
        if self.options.declutter {
            let mut accepted: Vec<Rect> = Vec::new();
            let mut order: Vec<usize> = (0..placed.len()).collect();
            order.sort_by(|&ia, &ib| {
                let a = &placed[ia];
                let b = &placed[ib];
                let pa = self.get(&a.id).map(|i| i.priority).unwrap_or(0.0);
                let pb = self.get(&b.id).map(|i| i.priority).unwrap_or(0.0);
                if pa != pb {
                    pb.partial_cmp(&pa).unwrap_or(std::cmp::Ordering::Equal)
                } else {
                    a.distance.partial_cmp(&b.distance).unwrap_or(std::cmp::Ordering::Equal)
                }
            });
            for index in order {
                if !placed[index].visible {
                    continue;
                }
                let item = self.get(&placed[index].id).cloned();
                let text = item.as_ref().map(|i| i.text.clone()).unwrap_or_default();
                let (box_w, box_h) = default_measure(&text, placed[index].scale);
                let rect = Rect {
                    x0: placed[index].x - box_w / 2.0 - self.options.padding,
                    y0: placed[index].y - box_h / 2.0 - self.options.padding,
                    x1: placed[index].x + box_w / 2.0 + self.options.padding,
                    y1: placed[index].y + box_h / 2.0 + self.options.padding,
                };
                if accepted.iter().any(|other| overlaps(*other, rect)) {
                    placed[index].hidden = true;
                    placed[index].visible = false;
                } else {
                    accepted.push(rect);
                    visible_count += 1;
                }
            }
        } else {
            visible_count = placed.iter().filter(|p| p.visible).count();
        }

        // Draw order: furthest first, so nearer labels paint over.
        placed.sort_by(|a, b| {
            b.distance
                .partial_cmp(&a.distance)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });

        self.last_stats = BillboardStats {
            anchors: self.items.len(),
            projected: placed.len() - behind,
            drawn: visible_count,
            behind,
            faded,
            clamped,
            hidden: placed.iter().filter(|p| p.hidden).count(),
        };
        placed
    }

    fn placement(
        &self,
        item: &BillboardItem,
        x: f64,
        y: f64,
        scale: f64,
        alpha: f64,
        visible: bool,
        clamped: bool,
        distance: f64,
    ) -> BillboardPlacement {
        BillboardPlacement {
            id: item.id.clone(),
            x,
            y,
            scale,
            alpha,
            text: item.text.clone(),
            visible,
            clamped,
            hidden: false,
            distance,
        }
    }

    pub fn stats(&self) -> BillboardStats {
        self.last_stats
    }
}

/// Minimal camera for the check, so the feature does not depend on Camera3D's UI state.
fn test_camera(width: f64, height: f64, far: f64) -> [f64; 16] {
    let f = 1.0 / (std::f64::consts::PI / 6.0).tan();
    let aspect = width / height;
    let near_plane = 0.1;
    [
        f / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        (far + near_plane) / (near_plane - far),
        (2.0 * far * near_plane) / (near_plane - far),
        0.0,
        0.0,
        -1.0,
        0.0,
    ]
}

fn label(id: &str, x: f64, y: f64, z: f64) -> BillboardItem {
    BillboardItem::new(id, Vec3::new(x, y, z))
}

pub struct BillboardFeature;

impl Feature for BillboardFeature {
    fn key(&self) -> &'static str {
        "billboard"
    }
    fn name(&self) -> &'static str {
        "Billboard UI"
    }
    fn id(&self) -> u32 {
        65
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["BillboardLayer.layout", "add", "remove", "stats"]
    }

    fn run(&self, c: &mut Checks) {
        let mut layer = BillboardLayer::new(
            800,
            600,
            BillboardOptions { fade_start: 50.0, fade_end: 120.0, ref_distance: 10.0, ..Default::default() },
        )
        .unwrap();
        layer
            .add(BillboardItem { text: "Archer".to_string(), priority: 5.0, ..label("unit", 0.0, 0.0, -10.0) })
            .unwrap();
        layer.add(BillboardItem { text: "Back".to_string(), ..label("behind", 0.0, 0.0, 10.0) }).unwrap();
        layer.add(BillboardItem { text: "East".to_string(), ..label("edge", 100.0, 0.0, -10.0) }).unwrap();
        c.eq_usize("anchors are registered", layer.size(), 3);

        // The projection needs a real camera matrix.
        let vp = test_camera(800.0, 600.0, 200.0);

        let layout = layer.layout(&vp, Vec3::ZERO);
        let unit = layout.iter().find(|p| p.id == "unit").unwrap();
        c.close("an anchor straight ahead lands in the middle", unit.x, 400.0, 1e-6);
        c.close("and vertically centred", unit.y, 300.0, 1e-6);
        c.ok("it is drawn", unit.visible);
        c.close("near labels are opaque", unit.alpha, 1.0, 1e-9);

        let behind = layout.iter().find(|p| p.id == "behind").unwrap();
        c.ok("anchors behind the camera are dropped", !behind.visible);
        c.eq_usize("the drop is counted", layer.stats().behind, 1);

        let edge = layout.iter().find(|p| p.id == "edge").unwrap();
        c.ok("an off-screen anchor is still placed", edge.visible);
        c.ok("it is marked as clamped", edge.clamped);
        c.ok(
            "it sits on the border, inside the viewport",
            edge.x <= 800.0 && edge.y >= 0.0 && edge.y <= 600.0,
        );
        c.eq_usize("clamping is counted", layer.stats().clamped, 1);

        // Distance scaling and fading.
        layer.add(BillboardItem { text: "Far".to_string(), ..label("far", 0.0, 0.0, -80.0) }).unwrap();
        layer
            .add(BillboardItem { text: "Gone".to_string(), ..label("gone", 0.0, 0.0, -400.0) })
            .unwrap();
        let ranged = layer.layout(&vp, Vec3::ZERO);
        let far = ranged.iter().find(|p| p.id == "far").unwrap();
        c.ok("distant labels shrink", far.scale < unit.scale);
        c.ok("distant labels start to fade", far.alpha < unit.alpha && far.alpha > 0.0);
        let gone = ranged.iter().find(|p| p.id == "gone").unwrap();
        c.ok("labels past the fade range disappear", !gone.visible);
        c.eq_usize("fading is counted", layer.stats().faded, 1);

        // Offsets are applied in screen space.
        let mut nudged =
            BillboardLayer::new(800, 600, BillboardOptions { ref_distance: 10.0, ..Default::default() })
                .unwrap();
        nudged
            .add(BillboardItem {
                text: "N".to_string(),
                offset: (20.0, -15.0),
                ..label("n", 0.0, 0.0, -10.0)
            })
            .unwrap();
        let n = nudged.layout(&vp, Vec3::ZERO)[0].clone();
        c.close("the x offset is applied", n.x, 420.0, 1e-6);
        c.close("the y offset is applied downward", n.y, 285.0, 1e-6);

        // Decluttering: the higher priority label survives.
        let mut stacked =
            BillboardLayer::new(800, 600, BillboardOptions { ref_distance: 10.0, ..Default::default() })
                .unwrap();
        stacked
            .add(BillboardItem { text: "Village".to_string(), priority: 1.0, ..label("low", 0.0, 0.0, -10.0) })
            .unwrap();
        stacked
            .add(BillboardItem {
                text: "Selected".to_string(),
                priority: 9.0,
                ..label("high", 0.0, 0.0, -10.0)
            })
            .unwrap();
        let resolved = stacked.layout(&vp, Vec3::ZERO);
        c.ok(
            "the high-priority label is kept",
            resolved.iter().find(|p| p.id == "high").map(|p| p.visible).unwrap_or(false),
        );
        c.ok(
            "the low-priority label is dropped",
            !resolved.iter().find(|p| p.id == "low").map(|p| p.visible).unwrap_or(true),
        );
        c.eq_usize("the drop is counted as hidden", stacked.stats().hidden, 1);

        // Without decluttering both survive.
        let mut uncrowded = BillboardLayer::new(
            800,
            600,
            BillboardOptions { ref_distance: 10.0, declutter: false, ..Default::default() },
        )
        .unwrap();
        uncrowded.add(BillboardItem { text: "A".to_string(), ..label("a", 0.0, 0.0, -10.0) }).unwrap();
        uncrowded.add(BillboardItem { text: "B".to_string(), ..label("b", 0.0, 0.0, -10.0) }).unwrap();
        c.eq_usize(
            "declutter can be disabled",
            uncrowded.layout(&vp, Vec3::ZERO).iter().filter(|p| p.visible).count(),
            2,
        );

        // Labels are drawn far to near.
        let mut depth_order = BillboardLayer::new(
            800,
            600,
            BillboardOptions {
                ref_distance: 10.0,
                declutter: false,
                fade_start: 500.0,
                fade_end: 600.0,
                ..Default::default()
            },
        )
        .unwrap();
        depth_order.add(BillboardItem { text: "near".to_string(), ..label("near", 0.0, 0.0, -5.0) }).unwrap();
        depth_order.add(BillboardItem { text: "far".to_string(), ..label("far", 0.0, 0.0, -40.0) }).unwrap();
        let order: Vec<BillboardPlacement> = depth_order
            .layout(&vp, Vec3::ZERO)
            .into_iter()
            .filter(|p| p.visible)
            .collect();
        c.eq_str("the far label paints first", &order[0].id, "far");
        c.eq_str("the near label paints last", &order[1].id, "near");

        // Edge clamping can be turned off.
        let mut no_clamp = BillboardLayer::new(
            800,
            600,
            BillboardOptions {
                ref_distance: 10.0,
                clamp_to_edge: false,
                fade_start: 500.0,
                fade_end: 600.0,
                ..Default::default()
            },
        )
        .unwrap();
        no_clamp.add(BillboardItem { text: "Off".to_string(), ..label("off", 200.0, 0.0, -10.0) }).unwrap();
        c.ok(
            "clamping can be disabled",
            no_clamp.layout(&vp, Vec3::ZERO).first().map(|p| p.visible).unwrap_or(true) == false,
        );

        // Duplicate ids are rejected, removal is safe.
        c.ok(
            "duplicate ids are rejected",
            layer.add(BillboardItem::new("unit", Vec3::ZERO)).is_err(),
        );
        c.ok("anchors can be removed", layer.remove("unit"));
        c.ok("removing an unknown id is harmless", !layer.remove("ghost"));
        c.eq_usize("the surviving anchors are counted", layer.size(), 4);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::BillboardFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
