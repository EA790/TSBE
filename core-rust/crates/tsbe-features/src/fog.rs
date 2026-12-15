//! Fog of war, ported from `games/world/fog.ts`.
//!
//! Two layers: currently visible and ever explored. Visibility is line-of-sight
//! from the observer through a blocking predicate, so a wall leaves a wedge of
//! shadow. Explored cells stay dimly known after the unit leaves.

use tsbe_core::feature::{Checks, Feature};

pub struct FogOfWar {
    width: i32,
    height: i32,
    visible: Vec<bool>,
    explored: Vec<bool>,
}

impl FogOfWar {
    pub fn new(width: i32, height: i32) -> Result<Self, String> {
        if width <= 0 || height <= 0 {
            return Err("fog grid must have size".to_string());
        }
        Ok(FogOfWar {
            width,
            height,
            visible: vec![false; (width * height) as usize],
            explored: vec![false; (width * height) as usize],
        })
    }

    fn idx(&self, x: i32, y: i32) -> usize {
        (y * self.width + x) as usize
    }

    pub fn is_visible(&self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && x < self.width
            && y < self.height
            && self.visible[self.idx(x, y)]
    }

    pub fn is_explored(&self, x: i32, y: i32) -> bool {
        x >= 0
            && y >= 0
            && x < self.width
            && y < self.height
            && self.explored[self.idx(x, y)]
    }

    /// Clears the visible layer; explored memory is kept.
    pub fn clear_visible(&mut self) {
        self.visible.fill(false);
    }

    /// Reveals a radius around the observer. `blocked` stops the ray at the
    /// first wall; the wall cell itself is visible.
    pub fn reveal(&mut self, cx: i32, cy: i32, radius: i32) -> usize {
        self.reveal_blocked(cx, cy, radius, |_, _| false)
    }

    pub fn reveal_blocked<F>(&mut self, cx: i32, cy: i32, radius: i32, blocked: F) -> usize
    where
        F: Fn(i32, i32) -> bool,
    {
        let mut revealed = 0;
        let r = radius.max(0).min(self.width.max(self.height));
        for y in (cy - r)..=(cy + r) {
            for x in (cx - r)..=(cx + r) {
                if x < 0 || y < 0 || x >= self.width || y >= self.height {
                    continue;
                }
                let distance = (((x - cx) * (x - cx) + (y - cy) * (y - cy)) as f64).sqrt();
                if distance > r as f64 + 0.001 {
                    continue;
                }
                if !line_clear(cx, cy, x, y, &blocked) {
                    continue;
                }
                let at = self.idx(x, y);
                if !self.visible[at] {
                    revealed += 1;
                }
                self.visible[at] = true;
                self.explored[at] = true;
            }
        }
        revealed
    }

    pub fn explored_percent(&self) -> f64 {
        let seen = self.explored.iter().filter(|cell| **cell).count();
        ((seen as f64 / self.explored.len() as f64) * 1000.0).round() / 10.0
    }

    /// 0 = unseen, 1 = remembered, 2 = visible.
    pub fn cell_state(&self, x: i32, y: i32) -> u8 {
        if self.is_visible(x, y) {
            2
        } else if self.is_explored(x, y) {
            1
        } else {
            0
        }
    }

    pub fn snapshot(&self) -> (Vec<bool>, Vec<bool>) {
        (self.visible.clone(), self.explored.clone())
    }
}

/// Samples every cell on the sight line, excluding both endpoints.
fn line_clear<F>(ax: i32, ay: i32, bx: i32, by: i32, blocked: &F) -> bool
where
    F: Fn(i32, i32) -> bool,
{
    let steps = (bx - ax).abs().max((by - ay).abs());
    if steps <= 1 {
        return true;
    }
    for i in 1..steps {
        let t = i as f64 / steps as f64;
        let x = (ax as f64 + (bx - ax) as f64 * t).round() as i32;
        let y = (ay as f64 + (by - ay) as f64 * t).round() as i32;
        if (x != ax || y != ay) && blocked(x, y) {
            return false;
        }
    }
    true
}

fn is_wall(x: i32, y: i32) -> bool {
    matches!((x, y), (5, 5) | (5, 6) | (5, 7) | (6, 5) | (6, 6) | (6, 7))
}

pub struct FogFeature;

impl Feature for FogFeature {
    fn key(&self) -> &'static str {
        "fog"
    }

    fn name(&self) -> &'static str {
        "Fog of war"
    }

    fn id(&self) -> u32 {
        23
    }

    fn group(&self) -> &'static str {
        "world"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "FogOfWar.reveal",
            "clearVisible",
            "isVisible",
            "isExplored",
            "exploredPercent",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut fog = FogOfWar::new(20, 20).unwrap();
        c.ok("starts hidden", !fog.is_visible(2, 2));
        c.eq_usize("unseen cell state", fog.cell_state(0, 0) as usize, 0);

        let first = fog.reveal(2, 2, 3);
        c.ok("reveals cells", first > 0);
        c.ok("observer cell is visible", fog.is_visible(2, 2));
        c.ok("cell in radius is visible", fog.is_visible(4, 2));
        c.ok("cell outside radius stays hidden", !fog.is_visible(10, 2));
        c.eq_usize("visible state", fog.cell_state(3, 3) as usize, 2);

        // Explored memory survives leaving.
        fog.clear_visible();
        c.ok("visible layer clears", !fog.is_visible(2, 2));
        c.ok("explored layer persists", fog.is_explored(2, 2));
        c.eq_usize("remembered state", fog.cell_state(2, 2) as usize, 1);

        // A wall blocks the shadow behind it.
        let mut wall_fog = FogOfWar::new(20, 20).unwrap();
        wall_fog.reveal_blocked(2, 6, 8, is_wall);
        c.ok("wall itself is visible", wall_fog.is_visible(5, 6));
        c.ok("wall casts a shadow", !wall_fog.is_visible(8, 6));
        c.ok("open angle remains visible", wall_fog.is_visible(4, 8));

        let p1 = fog.explored_percent();
        fog.reveal(15, 15, 2);
        c.ok("explored percentage grows", fog.explored_percent() > p1);
        c.ok("percentage is capped", fog.explored_percent() <= 100.0);

        let snap = fog.snapshot();
        let seen = snap.1.iter().filter(|cell| **cell).count();
        fog.reveal(18, 18, 1);
        let now = fog.snapshot().1.iter().filter(|cell| **cell).count();
        c.ok("snapshot is a copy", now > seen);
        c.close("new map is unexplored", FogOfWar::new(4, 4).unwrap().explored_percent(), 0.0, 1e-12);
        c.ok("empty grid is rejected", FogOfWar::new(0, 4).is_err());
    }
}
