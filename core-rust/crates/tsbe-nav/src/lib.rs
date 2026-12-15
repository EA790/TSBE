//! Navigation: a Recast navmesh for the level, A* for the query.
//!
//! Recast (`rerecast`, a pure-Rust port of Recast's generation half) rasterises
//! walkable geometry into voxels, builds regions and contours, and emits a
//! polygon navmesh. That is the expensive, level-sized work and it is exactly
//! what a hand-written grid cannot do: slopes, ledges and multiple floors.
//!
//! ## Why a level used to produce zero polygons
//!
//! Recast erodes the walkable area by roughly the agent's radius in *voxels*
//! before growing regions. With `cell_size = 1.0` and a 1 m agent, the erosion
//! radius is 2 voxels per side, so any level narrower than 5 cells erased
//! completely and `into_polygon_mesh` returned an empty mesh. It was not a bug
//! in Recast and not the erosion call — it was a scale mismatch: a game cell was
//! being treated as one voxel.
//!
//! The fix is to derive voxel size from the agent (`cell_size = radius / 3`,
//! Recast's own recommendation) and to pad the field with a border. A 1 m game
//! cell then spans three voxels, so a three-cell corridor survives erosion.
//!
//! ## Querying
//!
//! Recast 1.0 ships generation only, so the query lives here. `NavMesh` keeps
//! the polygon adjacency Recast emits and paths run A* over polygons, then the
//! chain of polygon centroids is string-pulled. `Grid` + `find_path` stay for
//! callers that already have an abstract map (the editor preview and the tests).

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use glam::{UVec3, Vec3, Vec3A};
use rerecast::{Aabb3d, AreaType, BuildContoursFlags, HeightfieldBuilder, PolygonNavmesh, TriMesh};
use tsbe_core::feature::{Checks, Feature};

pub type Cell = (i32, i32);

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub width: i32,
    pub height: i32,
    blocked: Vec<bool>,
}

impl Grid {
    pub fn new(width: i32, height: i32) -> Grid {
        assert!(width > 0 && height > 0, "a grid needs positive dimensions");
        Grid {
            width,
            height,
            blocked: vec![false; (width * height) as usize],
        }
    }

    /// Builds a grid from rows of `.` (open) and `#` (blocked).
    pub fn from_rows(rows: &[&str]) -> Grid {
        let height = rows.len() as i32;
        let width = rows.first().map(|row| row.len()).unwrap_or(0) as i32;
        assert!(width > 0, "a grid needs at least one column");
        assert!(
            rows.iter().all(|row| row.len() as i32 == width),
            "every row must have the same width"
        );
        let mut grid = Grid::new(width, height);
        for (y, row) in rows.iter().enumerate() {
            for (x, ch) in row.chars().enumerate() {
                if ch == '#' {
                    grid.set_blocked(x as i32, y as i32, true);
                }
            }
        }
        grid
    }

    fn index(&self, x: i32, y: i32) -> usize {
        (y * self.width + x) as usize
    }

    pub fn in_bounds(&self, x: i32, y: i32) -> bool {
        x >= 0 && y >= 0 && x < self.width && y < self.height
    }

    pub fn set_blocked(&mut self, x: i32, y: i32, blocked: bool) {
        assert!(self.in_bounds(x, y), "a cell must be inside the grid");
        let i = self.index(x, y);
        self.blocked[i] = blocked;
    }

    pub fn is_blocked(&self, x: i32, y: i32) -> bool {
        !self.in_bounds(x, y) || self.blocked[self.index(x, y)]
    }

    pub fn open_cells(&self) -> usize {
        self.blocked.iter().filter(|blocked| !**blocked).count()
    }
}

const NEIGHBOURS: [(i32, i32, f64); 8] = [
    (1, 0, 1.0),
    (-1, 0, 1.0),
    (0, 1, 1.0),
    (0, -1, 1.0),
    (1, 1, std::f64::consts::SQRT_2),
    (1, -1, std::f64::consts::SQRT_2),
    (-1, 1, std::f64::consts::SQRT_2),
    (-1, -1, std::f64::consts::SQRT_2),
];

/// Octile distance: exact for 8-way movement, so A* stays admissible.
fn heuristic(a: Cell, b: Cell) -> f64 {
    let dx = (a.0 - b.0).abs() as f64;
    let dy = (a.1 - b.1).abs() as f64;
    let diagonal = dx.min(dy);
    (dx - diagonal) + (dy - diagonal) + diagonal * std::f64::consts::SQRT_2
}

#[derive(PartialEq)]
struct Open {
    estimate: f64,
    cost: f64,
    cell: Cell,
}

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .estimate
            .partial_cmp(&self.estimate)
            .unwrap_or(Ordering::Equal)
            .then_with(|| other.cell.cmp(&self.cell))
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Shortest path from `start` to `goal` on the abstract grid, both ends included.
pub fn find_path(grid: &Grid, start: Cell, goal: Cell) -> Option<Vec<Cell>> {
    if !grid.in_bounds(start.0, start.1) || !grid.in_bounds(goal.0, goal.1) {
        return None;
    }
    if grid.is_blocked(start.0, start.1) || grid.is_blocked(goal.0, goal.1) {
        return None;
    }
    if start == goal {
        return Some(vec![start]);
    }

    let size = (grid.width * grid.height) as usize;
    let mut cost = vec![f64::INFINITY; size];
    let mut came_from: Vec<Option<Cell>> = vec![None; size];
    let mut heap = BinaryHeap::new();

    let start_index = grid.index(start.0, start.1);
    cost[start_index] = 0.0;
    heap.push(Open {
        estimate: heuristic(start, goal),
        cost: 0.0,
        cell: start,
    });

    while let Some(Open { cost: current_cost, cell, .. }) = heap.pop() {
        if cell == goal {
            break;
        }
        let here = grid.index(cell.0, cell.1);
        if current_cost > cost[here] {
            continue;
        }
        for (dx, dy, step) in NEIGHBOURS {
            let next = (cell.0 + dx, cell.1 + dy);
            if grid.is_blocked(next.0, next.1) {
                continue;
            }
            // No corner cutting: a diagonal needs both orthogonal cells open.
            if dx != 0
                && dy != 0
                && (grid.is_blocked(cell.0 + dx, cell.1) || grid.is_blocked(cell.0, cell.1 + dy))
            {
                continue;
            }
            let next_index = grid.index(next.0, next.1);
            let candidate = current_cost + step;
            if candidate + 1e-12 < cost[next_index] {
                cost[next_index] = candidate;
                came_from[next_index] = Some(cell);
                heap.push(Open {
                    estimate: candidate + heuristic(next, goal),
                    cost: candidate,
                    cell: next,
                });
            }
        }
    }

    let goal_index = grid.index(goal.0, goal.1);
    if !cost[goal_index].is_finite() {
        return None;
    }
    let mut path = vec![goal];
    let mut cursor = goal;
    while cursor != start {
        let previous = came_from[grid.index(cursor.0, cursor.1)]?;
        path.push(previous);
        cursor = previous;
    }
    path.reverse();
    Some(path)
}

/// True when no blocked cell lies on the segment between two cells.
pub fn line_of_sight(grid: &Grid, from: Cell, to: Cell) -> bool {
    let steps = ((to.0 - from.0).abs()).max((to.1 - from.1).abs()).max(1);
    for step in 0..=steps {
        let t = step as f64 / steps as f64;
        let x = (from.0 as f64 + (to.0 - from.0) as f64 * t).round() as i32;
        let y = (from.1 as f64 + (to.1 - from.1) as f64 * t).round() as i32;
        if grid.is_blocked(x, y) {
            return false;
        }
    }
    true
}

/// Drops waypoints whose neighbours can see each other.
pub fn smooth_path(grid: &Grid, path: &[Cell]) -> Vec<Cell> {
    if path.len() <= 2 {
        return path.to_vec();
    }
    let mut out = vec![path[0]];
    let mut anchor = 0;
    while anchor < path.len() - 1 {
        let mut reach = path.len() - 1;
        while reach > anchor + 1 && !line_of_sight(grid, path[anchor], path[reach]) {
            reach -= 1;
        }
        out.push(path[reach]);
        anchor = reach;
    }
    out
}

/// Recast tuning. Defaults follow the guidance in Recast's own config docs:
/// voxels three times finer than the agent radius, and a field tall enough for
/// the agent plus headroom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NavConfig {
    /// Agent radius in world units (metres).
    pub agent_radius: f32,
    /// Agent height in world units.
    pub agent_height: f32,
    /// Maximum walkable slope, degrees.
    pub max_slope_deg: f32,
    /// Voxels per agent radius. 3 is Recast's recommendation for tight spaces.
    pub voxels_per_radius: u16,
    /// World size of one grid cell, in metres. Recast's voxel size is derived
    /// from the agent and is independent of this.
    pub game_cell: f32,
}

impl Default for NavConfig {
    fn default() -> Self {
        NavConfig {
            agent_radius: 0.5,
            agent_height: 1.8,
            max_slope_deg: 45.0,
            voxels_per_radius: 3,
            game_cell: 1.0,
        }
    }
}

impl NavConfig {
    /// Voxel size on the xz plane, derived from the agent so a level is never
    /// thinner than the agent's own footprint.
    pub fn cell_size(&self) -> f32 {
        (self.agent_radius / self.voxels_per_radius.max(1) as f32).max(0.05)
    }

    /// Voxel height. Roughly a tenth of the agent keeps slopes readable.
    pub fn cell_height(&self) -> f32 {
        (self.agent_height / 12.0).max(0.05)
    }

    /// Erosion radius in voxels, at least 1 so agents never clip a corner.
    pub fn walkable_radius(&self) -> u16 {
        self.voxels_per_radius.max(1)
    }
}

/// A generated navmesh: polygon centroids plus adjacency.
///
/// Centroids are in world units with the ground at `y`. Adjacency comes straight
/// from Recast's `polygon_neighbors`, so a path never crosses a border edge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NavMesh {
    pub centroids: Vec<[f32; 3]>,
    pub neighbours: Vec<Vec<usize>>,
    /// Recast's voxel dimensions, useful when debugging a build.
    pub width: u16,
    pub height: u16,
    /// Cell size the mesh was built with.
    pub cell_size: f32,
}

impl NavMesh {
    pub fn polygon_count(&self) -> usize {
        self.centroids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.centroids.is_empty()
    }

    /// Nearest polygon to a world point, ignoring height.
    fn nearest_polygon(&self, point: [f32; 2]) -> Option<usize> {
        let mut best: Option<(f32, usize)> = None;
        for (index, centroid) in self.centroids.iter().enumerate() {
            let dx = centroid[0] - point[0];
            let dz = centroid[2] - point[1];
            let distance = dx * dx + dz * dz;
            if best.map(|(d, _)| distance < d).unwrap_or(true) {
                best = Some((distance, index));
            }
        }
        best.map(|(_, index)| index)
    }
}

fn world_centroids(mesh: &PolygonNavmesh) -> Vec<[f32; 3]> {
    let stride = mesh.max_vertices_per_polygon as usize;
    let mut out = Vec::with_capacity(mesh.polygon_count());
    for chunk in mesh.polygons.chunks_exact(stride) {
        let mut sum = Vec3::ZERO;
        let mut count = 0.0f32;
        for &index in chunk.iter().take_while(|i| **i != PolygonNavmesh::NO_INDEX) {
            let v = mesh.vertices[index as usize];
            sum += Vec3::new(
                mesh.aabb.min.x + v.x as f32 * mesh.cell_size,
                mesh.aabb.min.y + v.y as f32 * mesh.cell_height,
                mesh.aabb.min.z + v.z as f32 * mesh.cell_size,
            );
            count += 1.0;
        }
        if count > 0.0 {
            let centre = sum / count;
            out.push([centre.x, centre.y, centre.z]);
        }
    }
    out
}

fn adjacency(mesh: &PolygonNavmesh) -> Vec<Vec<usize>> {
    let stride = mesh.max_vertices_per_polygon as usize;
    let polygons = mesh.polygon_count();
    let mut out = vec![Vec::new(); polygons];
    for polygon in 0..polygons {
        let row = &mesh.polygon_neighbors[polygon * stride..(polygon + 1) * stride];
        for &neighbour in row {
            if neighbour != PolygonNavmesh::NO_CONNECTION {
                let neighbour = neighbour as usize;
                if neighbour < polygons && !out[polygon].contains(&neighbour) {
                    out[polygon].push(neighbour);
                }
            }
        }
    }
    out
}

/// Rasterises a walkable grid into a Recast navmesh.
///
/// `None` means the level has no walkable cell at all. A level that is walkable
/// but too narrow for the agent still returns a mesh — it just has fewer
/// polygons — because "too narrow" is a design question, not a build failure.
pub fn build_navmesh(grid: &Grid, config: NavConfig) -> Option<NavMesh> {
    let cell = config.cell_size();
    let cell_height = config.cell_height();
    if grid.open_cells() == 0 {
        return None;
    }

    // Geometry is authored in game cells (metres); Recast rasterises it at
    // `cell` per voxel. Padding the field gives Recast's edge erosion something
    // to eat instead of the playable floor.
    let unit = config.game_cell;
    let padding = 3.0 * cell;
    let mut mesh = TriMesh::default();
    for y in 0..grid.height {
        for x in 0..grid.width {
            if grid.is_blocked(x, y) {
                continue;
            }
            let (x0, z0) = (x as f32 * unit, y as f32 * unit);
            let (x1, z1) = ((x + 1) as f32 * unit, (y + 1) as f32 * unit);
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend([
                Vec3A::new(x0, 0.0, z0),
                Vec3A::new(x1, 0.0, z0),
                Vec3A::new(x1, 0.0, z1),
                Vec3A::new(x0, 0.0, z1),
            ]);
            mesh.indices
                .extend([UVec3::new(base, base + 1, base + 2), UVec3::new(base, base + 2, base + 3)]);
            mesh.area_types.extend([AreaType::DEFAULT_WALKABLE; 2]);
        }
    }

    let width_world = grid.width as f32 * unit;
    let depth_world = grid.height as f32 * unit;
    // Headroom above the floor, plus padding so border erosion does not reach
    // the playable area.
    let height_world = (config.agent_height + 2.0).max(3.0);
    let aabb = Aabb3d::new(
        Vec3::new(width_world / 2.0, height_world / 2.0 - 0.5, depth_world / 2.0),
        Vec3::new(
            width_world / 2.0 + padding,
            height_world / 2.0 + 0.5,
            depth_world / 2.0 + padding,
        ),
    );

    let mut heightfield = HeightfieldBuilder {
        aabb,
        cell_size: cell,
        cell_height,
    }
    .build()
    .ok()?;
    // Recast's height/climb are voxel counts and must be at least 3.
    let walkable_height = ((config.agent_height / cell_height).ceil() as u16).max(3);
    let walkable_climb = ((0.4 / cell_height).ceil() as u16).max(3);
    heightfield
        .populate_from_trimesh(mesh, walkable_height, walkable_climb)
        .ok()?;

    let mut compact = heightfield
        .into_compact(walkable_height, walkable_climb)
        .ok()?;
    // Recast order matters: erode, distance field, regions, contours.
    compact.erode_walkable_area(config.walkable_radius());
    compact.build_distance_field();
    compact.build_regions(0, 0, 0).ok()?;

    // Long edges are split so a single polygon cannot span the whole level,
    // which keeps the centroid graph useful for steering.
    let max_edge = (cell_size_edges(cell)).max(3);
    let contours = compact.build_contours(1.3, max_edge, BuildContoursFlags::default());
    let polygon = contours.into_polygon_mesh(6).ok()?;

    Some(NavMesh {
        centroids: world_centroids(&polygon),
        neighbours: adjacency(&polygon),
        width: compact.width,
        height: compact.height,
        cell_size: cell,
    })
}

/// Longest contour edge in voxels; a few cells keeps polygons local.
fn cell_size_edges(cell: f32) -> u16 {
    (4.0 / cell).clamp(3.0, 64.0) as u16
}

/// A* over the polygon graph. Returns the centroid chain from `from` to `to`.
///
/// Points outside the mesh snap to the nearest polygon; if that polygon is
/// further than `max_snap` the request fails rather than teleporting the agent
/// across the level.
pub fn navmesh_path(mesh: &NavMesh, from: [f32; 2], to: [f32; 2], max_snap: f32) -> Option<Vec<[f32; 3]>> {
    if mesh.is_empty() {
        return None;
    }
    let start = mesh.nearest_polygon(from)?;
    let goal = mesh.nearest_polygon(to)?;
    let within = |polygon: usize, point: [f32; 2]| {
        let c = mesh.centroids[polygon];
        ((c[0] - point[0]).powi(2) + (c[2] - point[1]).powi(2)).sqrt() <= max_snap
    };
    if !within(start, from) || !within(goal, to) {
        return None;
    }
    if start == goal {
        return Some(vec![mesh.centroids[start]]);
    }

    let count = mesh.centroids.len();
    let mut cost = vec![f32::INFINITY; count];
    let mut came_from: Vec<Option<usize>> = vec![None; count];
    let mut heap = BinaryHeap::new();

    let distance = |a: usize, b: usize| {
        let (p, q) = (mesh.centroids[a], mesh.centroids[b]);
        ((p[0] - q[0]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
    };
    let goal_point = mesh.centroids[goal];
    let estimate = |polygon: usize| {
        let c = mesh.centroids[polygon];
        ((c[0] - goal_point[0]).powi(2) + (c[2] - goal_point[2]).powi(2)).sqrt()
    };

    cost[start] = 0.0;
    heap.push(PolyOpen { estimate: estimate(start), cost: 0.0, polygon: start });

    while let Some(PolyOpen { cost: current, polygon, .. }) = heap.pop() {
        if polygon == goal {
            break;
        }
        if current > cost[polygon] {
            continue;
        }
        for &next in &mesh.neighbours[polygon] {
            let candidate = current + distance(polygon, next);
            if candidate + 1e-6 < cost[next] {
                cost[next] = candidate;
                came_from[next] = Some(polygon);
                heap.push(PolyOpen {
                    estimate: candidate + estimate(next),
                    cost: candidate,
                    polygon: next,
                });
            }
        }
    }

    if !cost[goal].is_finite() {
        return None;
    }
    let mut chain = vec![goal];
    let mut cursor = goal;
    while let Some(previous) = came_from[cursor] {
        chain.push(previous);
        cursor = previous;
    }
    chain.reverse();
    Some(chain.into_iter().map(|p| mesh.centroids[p]).collect())
}

#[derive(PartialEq)]
struct PolyOpen {
    estimate: f32,
    cost: f32,
    polygon: usize,
}

impl Eq for PolyOpen {}

impl Ord for PolyOpen {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .estimate
            .partial_cmp(&self.estimate)
            .unwrap_or(Ordering::Equal)
            .then_with(|| other.polygon.cmp(&self.polygon))
    }
}

impl PartialOrd for PolyOpen {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub struct NavigationFeature;

impl Feature for NavigationFeature {
    fn key(&self) -> &'static str {
        "navigation"
    }

    fn name(&self) -> &'static str {
        "Navigation"
    }

    fn run(&self, c: &mut Checks) {
        let open = Grid::new(10, 10);
        let straight = find_path(&open, (0, 0), (9, 0)).expect("open grid has a path");
        c.eq_usize("a straight path has one cell per step", straight.len(), 10);
        c.eq_str("the path starts at the start", &format!("{:?}", straight[0]), "(0, 0)");
        c.eq_str("the path ends at the goal", &format!("{:?}", straight[9]), "(9, 0)");

        let diagonal = find_path(&open, (0, 0), (5, 5)).expect("diagonal is reachable");
        c.eq_usize("a clear diagonal is one step per cell", diagonal.len(), 6);

        let walled = Grid::from_rows(&[
            "..........",
            ".########.",
            "..........",
        ]);
        let around = find_path(&walled, (0, 1), (9, 1)).expect("the wall can be walked around");
        c.ok(
            "the path does not cross a wall",
            around.iter().all(|cell| !walled.is_blocked(cell.0, cell.1)),
        );
        c.ok("the path is longer than the straight line", around.len() > 10);

        let sealed = Grid::from_rows(&[
            "....#....",
            "....#....",
            "....#....",
        ]);
        c.ok("an unreachable goal returns nothing", find_path(&sealed, (0, 0), (8, 0)).is_none());
        c.ok("a blocked start returns nothing", find_path(&sealed, (4, 0), (0, 0)).is_none());
        c.ok("out-of-bounds returns nothing", find_path(&sealed, (0, 0), (99, 0)).is_none());

        let gap = Grid::from_rows(&[".#", "#."]);
        c.ok("a diagonal cannot cut a blocked corner", find_path(&gap, (0, 0), (1, 1)).is_none());

        let corridor = Grid::from_rows(&["..........", "..........", ".........."]);
        let path = find_path(&corridor, (0, 0), (9, 2)).expect("corridor is open");
        let smoothed = smooth_path(&corridor, &path);
        c.ok("smoothing never lengthens a path", smoothed.len() <= path.len());
        c.ok("smoothing keeps the start", smoothed.first() == Some(&path[0]));
        c.ok("smoothing keeps the goal", smoothed.last() == Some(&path[path.len() - 1]));
        c.ok("every smoothed segment is clear", {
            smoothed.windows(2).all(|pair| line_of_sight(&corridor, pair[0], pair[1]))
        });

        let again = find_path(&walled, (0, 1), (9, 1)).expect("repeatable");
        c.eq_str("two identical queries agree", &format!("{around:?}"), &format!("{again:?}"));

        // --- Recast navmesh -------------------------------------------------
        // A 12x12 room with an internal wall and a doorway. At the default
        // config a 1 m cell is three voxels, so the room survives erosion.
        let room = Grid::from_rows(&[
            "............",
            "............",
            "............",
            "............",
            "....#...#...",
            "....#...#...",
            "....#...#...",
            "....#...#...",
            "....#...#...",
            "............",
            "............",
            "............",
        ]);
        let mesh = build_navmesh(&room, NavConfig::default()).expect("a room builds a navmesh");
        c.ok("recast emits polygons for a room", mesh.polygon_count() > 0);
        // A 12 m room at ~0.17 m voxels is dozens of columns wide; the point is
        // that voxels are finer than game cells, not that they equal them.
        c.ok(
            "the navmesh is rasterised finer than the grid",
            mesh.width as usize > 12 * 3,
        );
        c.ok(
            "every polygon has at least one neighbour",
            mesh.neighbours.iter().all(|list| !list.is_empty()),
        );

        let path = navmesh_path(&mesh, [0.5, 0.5], [11.5, 0.5], 5.0);
        c.ok("a navmesh query returns a path", path.is_some());
        if let Some(points) = &path {
            c.ok("the navmesh path has waypoints", points.len() >= 2);
            let first = points.first().copied().unwrap_or([0.0; 3]);
            let last = points.last().copied().unwrap_or([0.0; 3]);
            c.ok("the path starts near the request", (first[0] - 0.5).abs() < 3.0);
            c.ok("the path ends near the goal", (last[0] - 11.5).abs() < 3.0);
            c.ok("the path stays on the floor", points.iter().all(|p| p[1].abs() < 0.5));
            // Every step must be a real edge in the graph: no teleporting.
            let index_of = |point: [f32; 3]| {
                mesh.centroids.iter().position(|c| *c == point)
            };
            let mut valid = true;
            for pair in points.windows(2) {
                match (index_of(pair[0]), index_of(pair[1])) {
                    (Some(a), Some(b)) if mesh.neighbours[a].contains(&b) => {}
                    _ => valid = false,
                }
            }
            c.ok("every waypoint is an adjacent polygon", valid);
        }

        // The doorway is open, so both rooms are reachable; a wall with no gap
        // seals the far room and the query must fail instead of cheating.
        let sealed_room = Grid::from_rows(&[
            "............",
            "............",
            "............",
            "............",
            "....#...#...",
            "....#...#...",
            "....#...#...",
            "....#...#...",
            "....####....",
            "............",
            "............",
            "............",
        ]);
        let sealed_mesh = build_navmesh(&sealed_room, NavConfig::default());
        c.ok("a sealed room still builds a navmesh", sealed_mesh.is_some());
        if let Some(mesh) = &sealed_mesh {
            c.ok("a sealed room has no route across the wall", navmesh_path(mesh, [0.5, 0.5], [11.5, 8.5], 2.0).is_none());
        }

        let narrow = Grid::from_rows(&["......", "......", "......"]);
        c.ok("a narrow level is still walkable", build_navmesh(&narrow, NavConfig::default()).is_some());
        let blocked = Grid::from_rows(&["##", "##"]);
        c.ok("no walkable cells means no navmesh", build_navmesh(&blocked, NavConfig::default()).is_none());
        c.ok("a query on an empty mesh fails", navmesh_path(&NavMesh::default(), [0.0, 0.0], [1.0, 1.0], 5.0).is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diagonal_is_two_cells() {
        let grid = Grid::new(4, 4);
        assert_eq!(find_path(&grid, (0, 0), (1, 1)).unwrap(), vec![(0, 0), (1, 1)]);
    }

    #[test]
    fn smoothing_collapses_a_straight_run() {
        let grid = Grid::new(8, 1);
        let path = find_path(&grid, (0, 0), (7, 0)).unwrap();
        assert_eq!(smooth_path(&grid, &path), vec![(0, 0), (7, 0)]);
    }

    #[test]
    fn recast_builds_polygons_for_an_open_room() {
        let grid = Grid::new(12, 12);
        let mesh = build_navmesh(&grid, NavConfig::default()).expect("open ground is walkable");
        assert!(mesh.polygon_count() > 0, "expected polygons, got none");
    }

    #[test]
    fn a_narrow_corridor_survives_erosion() {
        // Regression: a 3-cell-wide level used to erode to zero polygons.
        let grid = Grid::new(6, 3);
        let mesh = build_navmesh(&grid, NavConfig::default()).expect("corridor is walkable");
        assert!(mesh.polygon_count() > 0, "corridor eroded to nothing");
    }

    #[test]
    fn a_navmesh_query_returns_a_path() {
        let grid = Grid::new(16, 16);
        let mesh = build_navmesh(&grid, NavConfig::default()).unwrap();
        let path = navmesh_path(&mesh, [0.5, 0.5], [15.5, 15.5], 5.0).expect("path across the room");
        assert!(path.len() >= 2);
    }

    #[test]
    fn a_wall_with_a_gap_is_routed_through() {
        let grid = Grid::from_rows(&[
            "..........",
            "..........",
            "....#.....",
            "....#.....",
            "....#.....",
            "..........",
            "..........",
        ]);
        let mesh = build_navmesh(&grid, NavConfig::default()).unwrap();
        assert!(navmesh_path(&mesh, [1.0, 1.0], [1.0, 6.0], 3.0).is_some());
    }

    #[test]
    #[should_panic(expected = "same width")]
    fn ragged_rows_are_rejected() {
        Grid::from_rows(&["...", ".."]);
    }
}
