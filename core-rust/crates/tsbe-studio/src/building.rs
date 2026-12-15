//! building — snapped placement, occupancy, structural support and refunds.
//!
//! Pieces snap to a grid and cover a rotated footprint; a cell can only hold one
//! piece. Support is a BFS over pieces whose cells touch on a shared face, with
//! distance 0 for foundations and anything resting on the ground plane. A piece
//! is stable while its distance is within its kind's `max_support`; removing a
//! load-bearing piece re-runs the BFS and cascades collapse outward. Demolition
//! refunds `60% * remaining hp` of the piece cost.
//!
//! Simplified: axis-aligned footprints only, no stress/torque simulation, no
//! partial support from terrain slopes, and collapse is instantaneous.

use std::collections::{BTreeMap, VecDeque};
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub struct Cell {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Cell {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Cell { x, y, z }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PieceKind {
    Foundation,
    Floor,
    Wall,
    Pillar,
    Roof,
}

impl PieceKind {
    pub fn cost(self) -> u32 {
        match self {
            PieceKind::Foundation => 40,
            PieceKind::Floor => 20,
            PieceKind::Wall => 12,
            PieceKind::Pillar => 8,
            PieceKind::Roof => 24,
        }
    }
    /// Maximum BFS hops from a grounded piece.
    pub fn max_support(self) -> u32 {
        match self {
            PieceKind::Foundation => 0,
            PieceKind::Floor => 5,
            PieceKind::Wall => 6,
            PieceKind::Pillar => 6,
            PieceKind::Roof => 4,
        }
    }
    pub fn max_hp(self) -> f64 {
        100.0
    }
    /// `(x, z)` extent before rotation.
    pub fn footprint(self) -> (i32, i32) {
        match self {
            PieceKind::Foundation | PieceKind::Floor => (2, 2),
            PieceKind::Wall | PieceKind::Pillar => (1, 1),
            PieceKind::Roof => (2, 1),
        }
    }
    pub fn grounded(self) -> bool {
        matches!(self, PieceKind::Foundation)
    }
}

/// Footprint after `rot` quarter-turns; odd rotations swap x and z.
pub fn footprint_for(kind: PieceKind, rot: u8) -> (i32, i32) {
    let (w, d) = kind.footprint();
    if rot % 2 == 1 {
        (d, w)
    } else {
        (w, d)
    }
}

#[derive(Clone, Debug)]
pub struct Piece {
    pub id: u32,
    pub kind: PieceKind,
    pub origin: Cell,
    pub rot: u8,
    pub hp: f64,
}

/// Round `value` to the nearest multiple of `size`; non-positive sizes pass through.
pub fn snap(value: f64, size: f64) -> f64 {
    if size <= 0.0 {
        value
    } else {
        (value / size).round() * size
    }
}

pub fn cells_for(piece: &Piece) -> Vec<Cell> {
    let (w, d) = footprint_for(piece.kind, piece.rot);
    let mut cells = Vec::with_capacity((w * d) as usize);
    for dz in 0..d {
        for dx in 0..w {
            cells.push(Cell::new(piece.origin.x + dx, piece.origin.y, piece.origin.z + dz));
        }
    }
    cells
}

fn adjacent(a: &Piece, b: &Piece) -> bool {
    for ca in cells_for(a) {
        for cb in cells_for(b) {
            let dx = (ca.x - cb.x).abs();
            let dy = (ca.y - cb.y).abs();
            let dz = (ca.z - cb.z).abs();
            if dx + dy + dz == 1 {
                return true;
            }
        }
    }
    false
}

#[derive(Clone, Debug, Default)]
pub struct BuildGrid {
    pub pieces: Vec<Piece>,
    occupancy: BTreeMap<Cell, u32>,
    next_id: u32,
}

impl BuildGrid {
    pub fn new() -> Self {
        BuildGrid::default()
    }

    pub fn can_place(&self, kind: PieceKind, origin: Cell, rot: u8) -> bool {
        let probe = Piece { id: u32::MAX, kind, origin, rot: rot % 4, hp: 1.0 };
        cells_for(&probe).iter().all(|cell| !self.occupancy.contains_key(cell))
    }

    /// Rejects footprint collisions with `"cell occupied"`.
    pub fn place(&mut self, kind: PieceKind, origin: Cell, rot: u8) -> Result<u32, &'static str> {
        if !self.can_place(kind, origin, rot) {
            return Err("cell occupied");
        }
        let id = self.next_id;
        let piece = Piece { id, kind, origin, rot: rot % 4, hp: kind.max_hp() };
        for cell in cells_for(&piece) {
            self.occupancy.insert(cell, id);
        }
        self.pieces.push(piece);
        self.next_id += 1;
        Ok(id)
    }

    pub fn remove(&mut self, id: u32) -> Option<u32> {
        let index = self.pieces.iter().position(|p| p.id == id)?;
        let piece = self.pieces.remove(index);
        for cell in cells_for(&piece) {
            self.occupancy.remove(&cell);
        }
        let wear = (piece.hp / piece.kind.max_hp()).clamp(0.0, 1.0);
        Some((piece.kind.cost() as f64 * wear * 0.6).floor() as u32)
    }

    pub fn total_cost(&self) -> u32 {
        self.pieces.iter().map(|p| p.kind.cost()).sum()
    }

    pub fn occupied_cells(&self) -> usize {
        self.occupancy.len()
    }

    pub fn find(&self, id: u32) -> Option<&Piece> {
        self.pieces.iter().find(|p| p.id == id)
    }

    /// BFS hop distance to the nearest anchored piece, parallel to `pieces`.
    /// `u32::MAX` means no structural path to ground.
    pub fn support_distances(&self) -> Vec<u32> {
        let n = self.pieces.len();
        let mut dist = vec![u32::MAX; n];
        let mut queue = VecDeque::new();
        for (i, piece) in self.pieces.iter().enumerate() {
            if piece.kind.grounded() || piece.origin.y == 0 {
                dist[i] = 0;
                queue.push_back(i);
            }
        }
        while let Some(i) = queue.pop_front() {
            for j in 0..n {
                if dist[j] == u32::MAX && adjacent(&self.pieces[i], &self.pieces[j]) {
                    dist[j] = dist[i] + 1;
                    queue.push_back(j);
                }
            }
        }
        dist
    }

    pub fn unsupported_ids(&self) -> Vec<u32> {
        self.pieces
            .iter()
            .zip(self.support_distances())
            .filter(|(piece, dist)| *dist > piece.kind.max_support())
            .map(|(piece, _)| piece.id)
            .collect()
    }

    pub fn is_stable(&self) -> bool {
        self.unsupported_ids().is_empty()
    }

    /// Removes unstable pieces round by round, so losing one support can take
    /// down whatever depended on it. Collapsed pieces refund nothing.
    pub fn collapse_unstable(&mut self) -> Vec<u32> {
        let mut collapsed = Vec::new();
        loop {
            let doomed = self.unsupported_ids();
            if doomed.is_empty() {
                break;
            }
            for id in doomed {
                if let Some(index) = self.pieces.iter().position(|p| p.id == id) {
                    let piece = self.pieces.remove(index);
                    for cell in cells_for(&piece) {
                        self.occupancy.remove(&cell);
                    }
                    collapsed.push(id);
                }
            }
        }
        collapsed
    }
}

pub struct BuildingFeature;

impl Feature for BuildingFeature {
    fn key(&self) -> &'static str {
        "studio.p7.building"
    }
    fn name(&self) -> &'static str {
        "Building"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        c.close("positions snap to the grid", snap(2.24, 0.5), 2.0, 1e-12);
        c.close("snapping rounds to the nearest cell", snap(2.26, 0.5), 2.5, 1e-12);
        c.eq_usize("rotation swaps a roof footprint", footprint_for(PieceKind::Roof, 1).1 as usize, 2);
        c.eq_usize("walls cover one cell", footprint_for(PieceKind::Wall, 0).0 as usize, 1);

        let mut grid = BuildGrid::new();
        let foundation = grid.place(PieceKind::Foundation, Cell::new(0, 0, 0), 0).unwrap();
        c.eq_usize("a 2x2 foundation occupies four cells", grid.occupied_cells(), 4);
        c.ok(
            "overlapping placement is rejected",
            grid.place(PieceKind::Pillar, Cell::new(1, 0, 1), 0).is_err(),
        );
        c.ok("free cells accept a piece", grid.can_place(PieceKind::Pillar, Cell::new(2, 0, 0), 0));

        let pillar = grid.place(PieceKind::Pillar, Cell::new(2, 0, 0), 0).unwrap();
        let floor = grid.place(PieceKind::Floor, Cell::new(2, 1, 0), 0).unwrap();
        grid.place(PieceKind::Wall, Cell::new(4, 1, 1), 0).unwrap();
        let roof = grid.place(PieceKind::Roof, Cell::new(4, 2, 1), 0).unwrap();
        c.eq_usize("all five pieces are placed", grid.pieces.len(), 5);
        c.eq_usize("piece costs add up", grid.total_cost() as usize, 104);
        c.ok("the connected build is stable", grid.is_stable());

        let distances = grid.support_distances();
        c.eq_usize("the foundation anchors the graph", distances[0] as usize, 0);
        c.eq_usize("support walks outward from ground", distances[4] as usize, 3);

        let refund = grid.remove(pillar).expect("pillar exists");
        c.eq_usize("demolition refunds 60 percent", refund as usize, 4);
        c.ok("removing the pillar frees its cell", !grid.pieces.iter().any(|p| p.id == pillar));
        let collapsed = grid.collapse_unstable();
        c.eq_usize("losing support collapses one piece per round", collapsed.len(), 3);
        c.ok("the cascade reaches the roof", !grid.pieces.iter().any(|p| p.id == roof));
        c.eq_usize("only the foundation remains", grid.pieces.len(), 1);
        c.eq_usize("collapse frees occupied cells", grid.occupied_cells(), 4);

        let mut worn = BuildGrid::new();
        let wall = worn.place(PieceKind::Wall, Cell::new(0, 0, 0), 0).unwrap();
        worn.pieces[0].hp = 50.0;
        c.eq_usize("damaged pieces refund less", worn.remove(wall).unwrap() as usize, 3);
        c.ok("a floating piece is unsupported", {
            let mut floating = BuildGrid::new();
            floating.place(PieceKind::Roof, Cell::new(0, 3, 0), 0).unwrap();
            !floating.is_stable()
        });
        c.eq_usize("foundation ids start at zero", foundation as usize, 0);
        c.ok("the floor collapsed too", !grid.pieces.iter().any(|p| p.id == floor));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&BuildingFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 8);
    }

    #[test]
    fn support_bfs_measures_hops_from_ground() {
        let mut g = BuildGrid::new();
        g.place(PieceKind::Foundation, Cell::new(0, 0, 0), 0).unwrap();
        g.place(PieceKind::Pillar, Cell::new(2, 0, 0), 0).unwrap();
        g.place(PieceKind::Floor, Cell::new(2, 1, 0), 0).unwrap();
        assert_eq!(g.support_distances(), vec![0, 0, 1]);
        assert!(g.is_stable());
    }

    #[test]
    fn removing_a_load_bearing_piece_cascades() {
        let mut g = BuildGrid::new();
        g.place(PieceKind::Foundation, Cell::new(0, 0, 0), 0).unwrap();
        let pillar = g.place(PieceKind::Pillar, Cell::new(2, 0, 0), 0).unwrap();
        let floor = g.place(PieceKind::Floor, Cell::new(2, 1, 0), 0).unwrap();
        g.remove(pillar);
        assert_eq!(g.collapse_unstable(), vec![floor]);
        assert_eq!(g.pieces.len(), 1);
    }

    #[test]
    fn snapping_and_rotation_are_closed_form() {
        assert_eq!(snap(-1.26, 0.5), -1.5);
        assert_eq!(snap(3.0, 0.0), 3.0);
        assert_eq!(footprint_for(PieceKind::Roof, 0), (2, 1));
        assert_eq!(footprint_for(PieceKind::Roof, 3), (1, 2));
    }
}
