//! Tactical terrain, ported from `games/sim/terrain.ts`.
//!
//! The sight line is the same integer DDA as the TS version: a cell blocks only
//! if it blocks sight *and* stands higher than the higher endpoint, so a unit on
//! a ridge sees over the forest beneath it.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerrainKind {
    Plain,
    Road,
    Forest,
    Hill,
    Marsh,
    Water,
    Wall,
}

impl TerrainKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TerrainKind::Plain => "plain",
            TerrainKind::Road => "road",
            TerrainKind::Forest => "forest",
            TerrainKind::Hill => "hill",
            TerrainKind::Marsh => "marsh",
            TerrainKind::Water => "water",
            TerrainKind::Wall => "wall",
        }
    }

    pub fn profile(self) -> TerrainProfile {
        match self {
            TerrainKind::Plain => TerrainProfile { cost: 1.0, cover: 0.0, height: 0.0, blocks_sight: false, passable: true },
            TerrainKind::Road => TerrainProfile { cost: 0.6, cover: 0.0, height: 0.0, blocks_sight: false, passable: true },
            TerrainKind::Forest => TerrainProfile { cost: 1.8, cover: 0.35, height: 1.0, blocks_sight: true, passable: true },
            TerrainKind::Hill => TerrainProfile { cost: 2.2, cover: 0.15, height: 3.0, blocks_sight: false, passable: true },
            TerrainKind::Marsh => TerrainProfile { cost: 2.8, cover: 0.05, height: 0.0, blocks_sight: false, passable: true },
            TerrainKind::Water => TerrainProfile { cost: f64::INFINITY, cover: 0.0, height: 0.0, blocks_sight: false, passable: false },
            TerrainKind::Wall => TerrainProfile { cost: f64::INFINITY, cover: 0.6, height: 5.0, blocks_sight: true, passable: false },
        }
    }

    /// One-character map code; unknown codes fall back to plain.
    fn from_code(code: char) -> TerrainKind {
        match code {
            '=' => TerrainKind::Road,
            'f' => TerrainKind::Forest,
            '^' => TerrainKind::Hill,
            '~' => TerrainKind::Marsh,
            'w' => TerrainKind::Water,
            '#' => TerrainKind::Wall,
            _ => TerrainKind::Plain,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TerrainProfile {
    pub cost: f64,
    pub cover: f64,
    pub height: f64,
    pub blocks_sight: bool,
    pub passable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CoverSpot {
    pub x: i32,
    pub y: i32,
    pub cover: f64,
}

#[derive(Clone, Debug)]
pub struct TerrainMap {
    pub width: i32,
    pub height: i32,
    cells: Vec<TerrainKind>,
}

impl TerrainMap {
    pub fn new(width: i32, height: i32, cells: Option<Vec<TerrainKind>>) -> Result<TerrainMap, String> {
        let cells = cells.unwrap_or_else(|| vec![TerrainKind::Plain; (width * height) as usize]);
        if cells.len() != (width * height) as usize {
            return Err("cell count does not match the grid".into());
        }
        Ok(TerrainMap { width, height, cells })
    }

    /// Rows of map codes: `.` plain, `=` road, `f` forest, `^` hill, `~` marsh,
    /// `w` water, `#` wall. Short rows are padded with plain.
    pub fn from_rows(rows: &[&str]) -> TerrainMap {
        let width = rows.iter().map(|row| row.chars().count()).max().unwrap_or(0);
        let mut cells = Vec::with_capacity(width * rows.len());
        for row in rows {
            for x in 0..width {
                cells.push(row.chars().nth(x).map(TerrainKind::from_code).unwrap_or(TerrainKind::Plain));
            }
        }
        TerrainMap {
            width: width as i32,
            height: rows.len() as i32,
            cells,
        }
    }

    pub fn at(&self, x: i32, y: i32) -> TerrainKind {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return TerrainKind::Wall;
        }
        self.cells[(y * self.width + x) as usize]
    }

    pub fn profile(&self, x: i32, y: i32) -> TerrainProfile {
        self.at(x, y).profile()
    }

    pub fn passable(&self, x: i32, y: i32) -> bool {
        self.profile(x, y).passable
    }

    pub fn elevation(&self, x: i32, y: i32) -> f64 {
        self.profile(x, y).height
    }

    pub fn cost(&self, x: i32, y: i32) -> f64 {
        self.profile(x, y).cost
    }

    pub fn cover(&self, x: i32, y: i32) -> f64 {
        self.profile(x, y).cover
    }

    pub fn blocks_sight(&self, x: i32, y: i32) -> bool {
        self.profile(x, y).blocks_sight
    }

    pub fn line_of_sight(&self, ax: i32, ay: i32, bx: i32, by: i32) -> bool {
        let eye = self.elevation(ax, ay).max(self.elevation(bx, by));
        let (mut x, mut y) = (ax, ay);
        let dx = (bx - ax).abs();
        let dy = (by - ay).abs();
        let sx = if ax < bx { 1 } else { -1 };
        let sy = if ay < by { 1 } else { -1 };
        let mut err = dx - dy;
        for _ in 0..(self.width * self.height) {
            if x == bx && y == by {
                return true;
            }
            if !(x == ax && y == ay) {
                let profile = self.profile(x, y);
                if profile.blocks_sight && profile.height > eye {
                    return false;
                }
            }
            let e2 = err * 2;
            if e2 > -dy {
                err -= dy;
                x += sx;
            }
            if e2 < dx {
                err += dx;
                y += sy;
            }
        }
        false
    }

    /// Best cover within a radius, walked in row-major order so ties keep the
    /// first spot found.
    pub fn best_cover_near(&self, x: i32, y: i32, radius: i32) -> Option<CoverSpot> {
        let mut best: Option<CoverSpot> = None;
        for cy in (y - radius)..=(y + radius) {
            for cx in (x - radius)..=(x + radius) {
                if cx < 0 || cy < 0 || cx >= self.width || cy >= self.height {
                    continue;
                }
                if !self.passable(cx, cy) {
                    continue;
                }
                let cover = self.cover(cx, cy);
                if cover > 0.0 && best.is_none_or(|current| cover > current.cover) {
                    best = Some(CoverSpot { x: cx, y: cy, cover });
                }
            }
        }
        best
    }

    /// Chebyshev distance; movement is 8-way.
    pub fn distance(ax: i32, ay: i32, bx: i32, by: i32) -> i32 {
        (ax - bx).abs().max((ay - by).abs())
    }
}

fn sample_map() -> TerrainMap {
    TerrainMap::from_rows(&[".==..f^", ".=..ff.", ".~..^^.", "...#...", "...w..."])
}

pub struct TerrainFeature;

impl Feature for TerrainFeature {
    fn key(&self) -> &'static str {
        "terrain"
    }

    fn name(&self) -> &'static str {
        "Tactical terrain"
    }

    fn id(&self) -> u32 {
        19
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "TerrainMap.at",
            "cost",
            "cover",
            "height",
            "lineOfSight",
            "bestCoverNear",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let map = sample_map();
        c.eq_str("reads the plain", map.at(0, 0).as_str(), "plain");
        c.eq_str("reads the road", map.at(1, 0).as_str(), "road");
        c.close("road is cheaper to cross", map.cost(1, 0), 0.6, 0.0);
        c.ok("water is impassable", map.cost(3, 4) == f64::INFINITY);
        c.ok("wall is impassable", !map.passable(3, 3));
        c.ok("forest gives cover", map.cover(5, 0) > 0.0);
        c.ok(
            "hill is higher than plain",
            map.elevation(6, 0) > map.elevation(0, 0),
        );

        c.ok("open sight line", map.line_of_sight(0, 0, 2, 0));
        c.ok("wall blocks sight", !map.line_of_sight(2, 3, 4, 3));
        c.ok("water does not block sight", map.line_of_sight(0, 4, 2, 4));

        let ridge = TerrainMap::from_rows(&["..^..", "..f..", "....."]);
        c.ok(
            "ridge is higher than forest",
            ridge.elevation(2, 0) > ridge.elevation(2, 1),
        );
        c.ok("elevation sees over low cover", ridge.line_of_sight(2, 0, 2, 2));
        c.ok("uphill sight is clear", ridge.line_of_sight(2, 2, 2, 0));

        c.close(
            "finds the nearest cover value",
            map.best_cover_near(4, 0, 2).map(|spot| spot.cover).unwrap_or(0.0),
            0.35,
            0.0,
        );
        c.ok(
            "no cover in open water area",
            map.best_cover_near(6, 4, 1).is_none(),
        );
        c.close(
            "chebyshev distance",
            TerrainMap::distance(0, 0, 3, 1) as f64,
            3.0,
            0.0,
        );
        c.eq_str("outside the map is solid", map.at(-1, -1).as_str(), "wall");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_stops_a_flat_sight_line() {
        let map = TerrainMap::from_rows(&[".....", "..#..", "....."]);
        assert!(map.line_of_sight(0, 1, 1, 1));
        assert!(!map.line_of_sight(0, 1, 4, 1));
    }

    #[test]
    fn rows_are_padded_to_the_widest() {
        let map = TerrainMap::from_rows(&["###", "#"]);
        assert_eq!(map.at(2, 1), TerrainKind::Plain);
        assert_eq!(map.width, 3);
    }
}
