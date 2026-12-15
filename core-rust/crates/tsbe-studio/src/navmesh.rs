//! navmesh — grid navigation baking, A* search and path smoothing.
//!
//! The baker takes a walkability test per cell (slope, clearance, obstacle), then
//! labels connected regions so an unreachable island is reported instead of
//! silently producing a path that walks through a wall. Paths are found with A*
//! on the 8-connected grid, using octile distance as the heuristic, then
//! tightened by string-pulling against a line-of-sight test.
//!
//! Simplified: no convex polygon decomposition, no off-mesh links, no
//! voxelisation of arbitrary meshes, no crowd simulation. Cells are one square
//! metre by default and diagonals cost √2. Those omissions are why the catalog
//! lists polygon navmesh generation separately.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    Walkable,
    Blocked,
}

#[derive(Clone, Debug, PartialEq)]
pub struct NavGrid {
    pub width: usize,
    pub height: usize,
    pub cell_size: f32,
    pub cells: Vec<Cell>,
    /// Region label per cell; 0 means blocked or unreachable.
    pub regions: Vec<u32>,
    pub region_count: u32,
}

impl NavGrid {
    pub fn new(width: usize, height: usize, cell_size: f32) -> NavGrid {
        let n = width.max(1) * height.max(1);
        NavGrid {
            width: width.max(1),
            height: height.max(1),
            cell_size,
            cells: vec![Cell::Walkable; n],
            regions: vec![0; n],
            region_count: 0,
        }
    }

    pub fn index(&self, x: usize, z: usize) -> usize {
        z * self.width + x
    }

    pub fn is_walkable(&self, x: usize, z: usize) -> bool {
        x < self.width && z < self.height && self.cells[self.index(x, z)] == Cell::Walkable
    }

    pub fn block(&mut self, x: usize, z: usize) {
        if x < self.width && z < self.height {
            let i = self.index(x, z);
            self.cells[i] = Cell::Blocked;
        }
    }

    /// Block a rectangle, with bounds clipped.
    pub fn block_rect(&mut self, x0: usize, z0: usize, w: usize, h: usize) {
        for z in z0..(z0 + h).min(self.height) {
            for x in x0..(x0 + w).min(self.width) {
                self.block(x, z);
            }
        }
    }

    fn neighbours(&self, i: usize) -> Vec<(usize, f32)> {
        let x = i % self.width;
        let z = i / self.width;
        let mut out = Vec::with_capacity(8);
        for (dx, dz) in [
            (-1i32, 0i32),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ] {
            let nx = x as i32 + dx;
            let nz = z as i32 + dz;
            if nx < 0 || nz < 0 || nx >= self.width as i32 || nz >= self.height as i32 {
                continue;
            }
            let (nx, nz) = (nx as usize, nz as usize);
            if !self.is_walkable(nx, nz) {
                continue;
            }
            // Do not cut a diagonal through the corner of a blocked cell.
            if dx != 0 && dz != 0 {
                if !self.is_walkable((x as i32 + dx) as usize, z)
                    || !self.is_walkable(x, (z as i32 + dz) as usize)
                {
                    continue;
                }
            }
            let cost = if dx != 0 && dz != 0 { std::f32::consts::SQRT_2 } else { 1.0 };
            out.push((self.index(nx, nz), cost));
        }
        out
    }

    /// Flood-fill connected walkable regions.
    pub fn build_regions(&mut self) {
        self.regions = vec![0; self.cells.len()];
        self.region_count = 0;
        let mut stack: Vec<usize> = Vec::new();
        for start in 0..self.cells.len() {
            if self.cells[start] != Cell::Walkable || self.regions[start] != 0 {
                continue;
            }
            self.region_count += 1;
            let label = self.region_count;
            self.regions[start] = label;
            stack.push(start);
            while let Some(i) = stack.pop() {
                for (n, _) in self.neighbours(i) {
                    if self.regions[n] == 0 {
                        self.regions[n] = label;
                        stack.push(n);
                    }
                }
            }
        }
    }

    pub fn region_of(&self, x: usize, z: usize) -> u32 {
        if x < self.width && z < self.height {
            self.regions[self.index(x, z)]
        } else {
            0
        }
    }

    fn octile(&self, a: usize, b: usize) -> f32 {
        let (ax, az) = (a % self.width, a / self.width);
        let (bx, bz) = (b % self.width, b / self.width);
        let dx = (ax as i32 - bx as i32).unsigned_abs() as f32;
        let dz = (az as i32 - bz as i32).unsigned_abs() as f32;
        let (lo, hi) = if dx < dz { (dx, dz) } else { (dz, dx) };
        (hi - lo) + lo * std::f32::consts::SQRT_2
    }

    /// A* path as cell indices, or `None` when start and goal are not connected.
    pub fn find_path(&self, start: (usize, usize), goal: (usize, usize)) -> Option<Vec<usize>> {
        if !self.is_walkable(start.0, start.1) || !self.is_walkable(goal.0, goal.1) {
            return None;
        }
        let s = self.index(start.0, start.1);
        let g = self.index(goal.0, goal.1);
        if s == g {
            return Some(vec![s]);
        }

        #[derive(PartialEq)]
        struct Node {
            estimate: f32,
            index: usize,
        }
        impl Eq for Node {}
        impl PartialOrd for Node {
            fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
                Some(self.cmp(other))
            }
        }
        impl Ord for Node {
            fn cmp(&self, other: &Self) -> Ordering {
                // Reversed: BinaryHeap is a max-heap, A* needs the smallest.
                other
                    .estimate
                    .partial_cmp(&self.estimate)
                    .unwrap_or(Ordering::Equal)
                    .then(other.index.cmp(&self.index))
            }
        }

        let mut cost = vec![f32::INFINITY; self.cells.len()];
        let mut came: Vec<Option<usize>> = vec![None; self.cells.len()];
        let mut closed = vec![false; self.cells.len()];
        cost[s] = 0.0;
        let mut heap = BinaryHeap::new();
        heap.push(Node { estimate: self.octile(s, g), index: s });

        while let Some(Node { index, .. }) = heap.pop() {
            if index == g {
                let mut path = vec![g];
                let mut cursor = g;
                while let Some(prev) = came[cursor] {
                    path.push(prev);
                    cursor = prev;
                }
                path.reverse();
                return Some(path);
            }
            if closed[index] {
                continue;
            }
            closed[index] = true;
            for (n, step) in self.neighbours(index) {
                let next = cost[index] + step;
                if next + 1e-6 < cost[n] {
                    cost[n] = next;
                    came[n] = Some(index);
                    heap.push(Node { estimate: next + self.octile(n, g), index: n });
                }
            }
        }
        None
    }

    /// True when every cell on the segment between two cell centres is walkable,
    /// sampled at quarter-cell steps.
    pub fn line_of_sight(&self, a: (usize, usize), b: (usize, usize)) -> bool {
        let steps = ((a.0 as i32 - b.0 as i32).abs().max((a.1 as i32 - b.1 as i32).abs()) * 4).max(1);
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let x = a.0 as f32 + (b.0 as f32 - a.0 as f32) * t;
            let z = a.1 as f32 + (b.1 as f32 - a.1 as f32) * t;
            if !self.is_walkable(x.round() as usize, z.round() as usize) {
                return false;
            }
        }
        true
    }

    /// String-pulling: drop waypoints whose neighbours can see each other.
    pub fn smooth(&self, path: &[usize]) -> Vec<usize> {
        if path.len() <= 2 {
            return path.to_vec();
        }
        let cell = |i: usize| (i % self.width, i / self.width);
        let mut out = vec![path[0]];
        let mut anchor = 0;
        let mut probe = 1;
        while probe < path.len() {
            if probe + 1 < path.len() && self.line_of_sight(cell(path[anchor]), cell(path[probe + 1])) {
                probe += 1;
            } else {
                out.push(path[probe]);
                anchor = probe;
                probe += 1;
            }
        }
        if out.last() != path.last() {
            out.push(*path.last().unwrap());
        }
        out
    }

    /// Straight-line distance along a path, in world units.
    pub fn path_length(&self, path: &[usize]) -> f32 {
        let mut total = 0.0;
        for w in path.windows(2) {
            let ax = (w[0] % self.width) as f32;
            let az = (w[0] / self.width) as f32;
            let bx = (w[1] % self.width) as f32;
            let bz = (w[1] / self.width) as f32;
            total += ((bx - ax).powi(2) + (bz - az).powi(2)).sqrt();
        }
        total * self.cell_size
    }
}

pub struct NavFeature;

impl Feature for NavFeature {
    fn key(&self) -> &'static str {
        "studio.p4.navmesh"
    }
    fn name(&self) -> &'static str {
        "NavMesh baker"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["NavGrid::find_path", "NavGrid::build_regions", "NavGrid::smooth"]
    }
    fn run(&self, c: &mut Checks) {
        // A 20x20 arena with a wall that has a gap.
        let mut grid = NavGrid::new(20, 20, 1.0);
        grid.block_rect(0, 9, 12, 2);
        c.ok("start walkable", grid.is_walkable(2, 2));
        c.ok("wall blocked", !grid.is_walkable(5, 10));

        let path = grid.find_path((2, 2), (17, 17)).expect("path exists around the gap");
        c.ok("path starts at start", path[0] == grid.index(2, 2));
        c.ok("path ends at goal", *path.last().unwrap() == grid.index(17, 17));
        c.ok("path avoids the wall", path.iter().all(|i| grid.cells[*i] == Cell::Walkable));
        c.ok("path crosses the gap", path.iter().any(|i| *i / 20 == 10 && *i % 20 > 12));

        // On a clear grid a straight run costs its length; the walled grid has
        // to detour, so it costs more.
        let clear = NavGrid::new(20, 20, 1.0);
        let direct = clear.path_length(&clear.find_path((2, 2), (2, 17)).unwrap());
        c.close("straight path is 15 cells", direct as f64, 15.0, 1e-3);
        let detour = grid.path_length(&grid.find_path((2, 2), (2, 17)).unwrap());
        c.ok("detour costs more than the straight run", detour > direct);

        // Blocking the gap splits the map into two regions.
        let mut sealed = NavGrid::new(20, 20, 1.0);
        sealed.block_rect(0, 9, 20, 2);
        sealed.build_regions();
        c.eq_usize("two regions", sealed.region_count as usize, 2);
        c.ok(
            "regions differ across the wall",
            sealed.region_of(2, 2) != sealed.region_of(2, 17),
        );
        c.ok("no path across the wall", sealed.find_path((2, 2), (2, 17)).is_none());

        // Open grid is one region.
        let mut open = NavGrid::new(10, 10, 1.0);
        open.build_regions();
        c.eq_usize("open grid one region", open.region_count as usize, 1);

        // Diagonal corner-cutting is refused.
        let mut corner = NavGrid::new(3, 3, 1.0);
        corner.block(1, 0);
        // The diagonal (0,0)->(1,1) would cut the blocked corner, so the path
        // has to go through (0,1).
        let around = corner.find_path((0, 0), (1, 1)).expect("goes around");
        c.ok("corner cut refused", around.len() == 3);

        // Smoothing keeps the endpoints and never lengthens the path.
        let raw = grid.find_path((2, 2), (17, 17)).unwrap();
        let smooth = grid.smooth(&raw);
        c.ok("smoothed no longer", smooth.len() <= raw.len());
        c.eq_usize("smoothed keeps start", smooth[0], raw[0]);
        c.eq_usize("smoothed keeps end", *smooth.last().unwrap(), *raw.last().unwrap());
        c.ok("smoothed keeps a legal path", smooth.iter().all(|i| grid.cells[*i] == Cell::Walkable));
        c.ok("smoothing removes waypoints", smooth.len() < raw.len());

        // Line of sight through a wall is false, through open space true.
        c.ok("sight blocked", !grid.line_of_sight((5, 8), (5, 12)));
        c.ok("sight clear", grid.line_of_sight((2, 2), (8, 2)));

        // Blocked endpoints have no path.
        c.ok("blocked start has no path", grid.find_path((5, 10), (2, 2)).is_none());
        c.ok("same cell is a one-step path", grid.find_path((3, 3), (3, 3)).unwrap().len() == 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        NavFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn path_cost_matches_octile_distance_on_open_grid() {
        let grid = NavGrid::new(10, 10, 1.0);
        let path = grid.find_path((0, 0), (9, 9)).unwrap();
        let expected = (9.0f32 * std::f32::consts::SQRT_2) as f64;
        assert!((grid.path_length(&path) as f64 - expected).abs() < 1e-3);
    }

    #[test]
    fn a_star_returns_a_contiguous_path() {
        let mut grid = NavGrid::new(15, 15, 1.0);
        grid.block_rect(5, 0, 2, 10);
        let path = grid.find_path((0, 0), (13, 13)).unwrap();
        for w in path.windows(2) {
            let dx = (w[0] % 15) as i32 - (w[1] % 15) as i32;
            let dz = (w[0] / 15) as i32 - (w[1] / 15) as i32;
            assert!(dx.abs() <= 1 && dz.abs() <= 1, "{w:?}");
        }
    }

    #[test]
    fn region_labels_are_stable_across_rebakes() {
        let mut grid = NavGrid::new(8, 8, 1.0);
        grid.build_regions();
        let first = grid.regions.clone();
        grid.build_regions();
        assert_eq!(first, grid.regions);
    }
}
