//! UV unwrapping: per-corner coordinates, planar projections, packing and island overlap.
//!
//! UVs live per face-corner, not per vertex, because a seam is exactly the case
//! where one vertex has two coordinates. Storing them per vertex forces a mesh
//! split that the document should not carry.
//!
//! What is modelled: planar projection along an axis, cylindrical projection,
//! island detection from UV adjacency, shelf packing with padding, and an
//! overlap test. What is not: seam-aware LSCM or ABF++ unwrapping. Planar and
//! cylindrical projections are what a level artist uses on architecture; organic
//! meshes need a real solver, which is listed in the catalog as not built.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

use crate::mesh::Mesh;

pub type Uv = [f32; 2];

#[derive(Clone, Debug, Default)]
pub struct UvMap {
    /// One coordinate per face corner: `corners[face][i]`.
    pub corners: Vec<Vec<Uv>>,
}

impl UvMap {
    pub fn for_mesh(mesh: &Mesh) -> Self {
        UvMap {
            corners: mesh.faces.iter().map(|f| vec![[0.0, 0.0]; f.len()]).collect(),
        }
    }

    pub fn face_count(&self) -> usize {
        self.corners.len()
    }

    /// Planar projection onto the plane whose normal is the dominant axis.
    /// `axis` 0 = YZ, 1 = XZ, 2 = XY.
    pub fn planar(mesh: &Mesh, axis: usize) -> Self {
        let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in &mesh.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        let span = |k: usize| (max[k] - min[k]).max(1e-6);
        let map = |p: &[f32; 3]| -> Uv {
            match axis {
                0 => [(p[2] - min[2]) / span(2), (p[1] - min[1]) / span(1)],
                1 => [(p[0] - min[0]) / span(0), (p[2] - min[2]) / span(2)],
                _ => [(p[0] - min[0]) / span(0), (p[1] - min[1]) / span(1)],
            }
        };
        UvMap {
            corners: mesh
                .faces
                .iter()
                .map(|f| f.iter().map(|&v| map(&mesh.positions[v as usize])).collect())
                .collect(),
        }
    }

    /// Cylindrical projection about the Y axis: angle becomes u, height becomes v.
    pub fn cylindrical(mesh: &Mesh) -> Self {
        let (mut min_y, mut max_y) = (f32::INFINITY, f32::NEG_INFINITY);
        for p in &mesh.positions {
            min_y = min_y.min(p[1]);
            max_y = max_y.max(p[1]);
        }
        let span_y = (max_y - min_y).max(1e-6);
        UvMap {
            corners: mesh
                .faces
                .iter()
                .map(|f| {
                    f.iter()
                        .map(|&v| {
                            let p = mesh.positions[v as usize];
                            let angle = p[2].atan2(p[0]);
                            let u = (angle / std::f32::consts::TAU + 0.5).clamp(0.0, 1.0);
                            [u, (p[1] - min_y) / span_y]
                        })
                        .collect()
                })
                .collect(),
        }
    }

    /// Group corners into islands, cutting wherever UVs disagree.
    ///
    /// Two corners join when they are the two sides of the same mesh edge and
    /// both endpoints carry matching UVs. This is the seam rule, and it is why
    /// islands are a property of the mesh *and* the map: the same projection
    /// gives one island on a cylinder and several on a cube.
    pub fn islands(&self, mesh: &Mesh) -> Vec<Vec<usize>> {
        // Two steps: weld corners that share a vertex *and* a UV coordinate,
        // then join faces that share two welded points. Sharing one point is a
        // corner touch (two quads meeting diagonally) and must not join them;
        // sharing two is a shared edge, which is what "same island" means.
        let mut points: BTreeMap<(u32, i64, i64), u32> = BTreeMap::new();
        let mut face_points: Vec<Vec<u32>> = Vec::with_capacity(mesh.faces.len());
        let mut corner_point: Vec<u32> = Vec::new();

        for (fi, face) in mesh.faces.iter().enumerate() {
            let uvs = &self.corners[fi];
            let mut ids = Vec::with_capacity(face.len());
            for (i, &vertex) in face.iter().enumerate() {
                let uv = uvs.get(i).copied().unwrap_or([0.0, 0.0]);
                let key = (
                    vertex,
                    (uv[0] * 4096.0).round() as i64,
                    (uv[1] * 4096.0).round() as i64,
                );
                let next = points.len() as u32;
                let id = *points.entry(key).or_insert(next);
                ids.push(id);
                corner_point.push(id);
            }
            face_points.push(ids);
        }

        let mut parent: Vec<usize> = (0..mesh.faces.len()).collect();
        fn find(parent: &mut Vec<usize>, x: usize) -> usize {
            let mut x = x;
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        for i in 0..face_points.len() {
            for j in (i + 1)..face_points.len() {
                let shared = face_points[i]
                    .iter()
                    .filter(|id| face_points[j].contains(id))
                    .count();
                if shared >= 2 {
                    let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                    if ri != rj {
                        parent[ri] = rj;
                    }
                }
            }
        }

        // Group corners by the root of their face.
        let mut buckets: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut cursor = 0usize;
        for (fi, face) in mesh.faces.iter().enumerate() {
            let root = find(&mut parent, fi);
            for _ in 0..face.len() {
                buckets.entry(root).or_default().push(cursor);
                cursor += 1;
            }
        }
        buckets.into_values().collect()
    }

    /// Normalise every coordinate into [0,1] over the whole map.
    pub fn normalize(&mut self) {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for face in &self.corners {
            for uv in face {
                for k in 0..2 {
                    min[k] = min[k].min(uv[k]);
                    max[k] = max[k].max(uv[k]);
                }
            }
        }
        let span = [(max[0] - min[0]).max(1e-6), (max[1] - min[1]).max(1e-6)];
        for face in &mut self.corners {
            for uv in face {
                uv[0] = (uv[0] - min[0]) / span[0];
                uv[1] = (uv[1] - min[1]) / span[1];
            }
        }
    }

    /// Bounding box of one island in UV space.
    fn island_bounds(&self, island: &[usize]) -> ([f32; 2], [f32; 2]) {
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        let mut cursor = 0usize;
        for face in &self.corners {
            for (i, uv) in face.iter().enumerate() {
                if island.contains(&(cursor + i)) {
                    for k in 0..2 {
                        min[k] = min[k].min(uv[k]);
                        max[k] = max[k].max(uv[k]);
                    }
                }
            }
            cursor += face.len();
        }
        (min, max)
    }

    /// Shelf-pack islands into the unit square with `padding` between them.
    ///
    /// The map is rescaled if the shelves overflow, so the result is always
    /// inside [0,1] — a packer that silently leaves the square produces assets
    /// that sample outside their texture, which is worse than a smaller scale.
    ///
    /// Returns the area utilisation in [0,1] as a rough quality signal.
    pub fn pack(&mut self, islands: &[Vec<usize>], padding: f32) -> f32 {
        if islands.is_empty() {
            return 0.0;
        }
        // Normalise first: islands then have comparable sizes regardless of the
        // projection's units (a metre-scaled mesh and a millimetre one pack the
        // same way).
        self.normalize();
        let pad = padding.clamp(0.0, 0.2);

        // Tall islands first keeps shelves tight.
        let mut order: Vec<(usize, f32, f32)> = islands
            .iter()
            .enumerate()
            .map(|(i, island)| {
                let (min, max) = self.island_bounds(island);
                (i, max[1] - min[1], max[0] - min[0])
            })
            .collect();
        order.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        let mut x = pad;
        let mut y = pad;
        let mut shelf_height = 0.0f32;
        let mut placements: Vec<(usize, f32, f32)> = Vec::new(); // island, dx, dy
        let mut island_area = 0.0f32;

        for (index, height, width) in order {
            if x + width + pad > 1.0 {
                x = pad;
                y += shelf_height + pad;
                shelf_height = 0.0;
            }
            let (min, _) = self.island_bounds(&islands[index]);
            placements.push((index, x - min[0], y - min[1]));
            island_area += width * height;
            x += width + pad;
            shelf_height = shelf_height.max(height);
        }

        // Apply, tracking the extent so the result can be scaled to fit.
        let mut corner_island = vec![usize::MAX; self.corners.iter().map(Vec::len).sum()];
        for (i, island) in islands.iter().enumerate() {
            for &c in island {
                if c < corner_island.len() {
                    corner_island[c] = i;
                }
            }
        }
        let mut extent = 0.0f32;
        let mut cursor = 0usize;
        for face in &mut self.corners {
            for uv in face.iter_mut() {
                let island = corner_island[cursor];
                if let Some(&(_, dx, dy)) = placements.iter().find(|p| p.0 == island) {
                    uv[0] += dx;
                    uv[1] += dy;
                }
                extent = extent.max(uv[0]).max(uv[1]);
                cursor += 1;
            }
        }
        // Scale about the origin so the packed map never leaves the square.
        if extent > 1.0 {
            let k = 1.0 / extent;
            for face in &mut self.corners {
                for uv in face {
                    uv[0] *= k;
                    uv[1] *= k;
                }
            }
        }

        let extent_sq = (extent.min(1.0)).max(1e-6).powi(2);
        (island_area / extent_sq).clamp(0.0, 1.0)
    }

    /// Count faces whose centroid lies strictly inside another face's UV
    /// polygon. That is what an overlap is; sharing an edge or a corner is
    /// ordinary unwrapping and must not be reported.
    ///
    /// O(n²) with a bounding-box early-out. It is a validation tool, not a hot
    /// path, and the catalog says so.
    pub fn overlap_count(&self) -> usize {
        let polys: Vec<(usize, [f32; 4])> = self
            .corners
            .iter()
            .enumerate()
            .filter(|(_, f)| f.len() >= 3)
            .map(|(i, f)| {
                let mut bb = [f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY];
                for uv in f {
                    bb[0] = bb[0].min(uv[0]);
                    bb[1] = bb[1].min(uv[1]);
                    bb[2] = bb[2].max(uv[0]);
                    bb[3] = bb[3].max(uv[1]);
                }
                (i, bb)
            })
            .collect();

        let mut clashes = 0usize;
        for (i, bb) in &polys {
            let face = &self.corners[*i];
            let mut cx = 0.0;
            let mut cy = 0.0;
            for uv in face {
                cx += uv[0];
                cy += uv[1];
            }
            cx /= face.len() as f32;
            cy /= face.len() as f32;
            // Centroid of this face, tested against every other face's polygon.
            for (j, other_bb) in &polys {
                if j == i {
                    continue;
                }
                if cx < other_bb[0] || cx > other_bb[2] || cy < other_bb[1] || cy > other_bb[3] {
                    continue;
                }
                if point_in_polygon([cx, cy], &self.corners[*j]) {
                    clashes += 1;
                    break;
                }
            }
            let _ = bb;
        }
        clashes
    }
}

/// Ray-casting test in 2D. Points exactly on an edge are treated as outside,
/// which keeps two faces that merely touch from counting as an overlap.
fn point_in_polygon(p: [f32; 2], poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let crosses = (a[1] > p[1]) != (b[1] > p[1]);
        if !crosses {
            continue;
        }
        let t = (p[1] - a[1]) / (b[1] - a[1]);
        let x = a[0] + t * (b[0] - a[0]);
        if p[0] < x {
            inside = !inside;
        }
    }
    inside
}


pub struct UvFeature;

impl Feature for UvFeature {
    fn key(&self) -> &'static str {
        "studio.p1.uv"
    }
    fn name(&self) -> &'static str {
        "UV editing"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        let cube = Mesh::cube(2.0);

        // Planar XY projection maps the cube's x/z into [0,1].
        let xy = UvMap::planar(&cube, 2);
        c.eq_usize("uv faces", xy.face_count(), 6);
        let first = xy.corners[0][0];
        c.ok("uv in unit square", first[0] >= 0.0 && first[0] <= 1.0 && first[1] >= 0.0 && first[1] <= 1.0);
        let xs: Vec<f32> = xy.corners.iter().flatten().map(|uv| uv[0]).collect();
        c.close("uv x min", xs.iter().cloned().fold(f32::INFINITY, f32::min) as f64, 0.0, 1e-5);
        c.close("uv x max", xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max) as f64, 1.0, 1e-5);

        // A cube face has four distinct corners in a planar map.
        c.eq_usize("cube face corners", xy.corners[0].len(), 4);

        // Cylindrical projection keeps v in [0,1] over the height.
        let cyl = UvMap::cylindrical(&cube);
        let vs: Vec<f32> = cyl.corners.iter().flatten().map(|uv| uv[1]).collect();
        c.close("cyl v min", vs.iter().cloned().fold(f32::INFINITY, f32::min) as f64, 0.0, 1e-5);
        c.close("cyl v max", vs.iter().cloned().fold(f32::NEG_INFINITY, f32::max) as f64, 1.0, 1e-5);

        // Normalising a scaled map returns it to the unit square.
        let mut scaled = xy.clone();
        for face in &mut scaled.corners {
            for uv in face {
                uv[0] = uv[0] * 3.0 + 4.0;
                uv[1] = uv[1] * 2.0 - 1.0;
            }
        }
        scaled.normalize();
        let max_u = scaled.corners.iter().flatten().map(|uv| uv[0]).fold(f32::NEG_INFINITY, f32::max);
        c.close("normalise max u", max_u as f64, 1.0, 1e-5);

        // Islands: a flat grid's planar map is one continuous island, because
        // every shared edge agrees in UV. That is the case the packer cares
        // about; the cube is degenerate here (its side faces collapse to lines
        // under an XY projection).
        let grid_mesh = Mesh::grid(4, 4, 1.0);
        let mut grid_uv = UvMap::planar(&grid_mesh, 2);
        let islands = grid_uv.islands(&grid_mesh);
        c.eq_usize("flat grid is one island", islands.len(), 1);
        c.eq_usize("island covers every corner", islands[0].len(), 4 * 9);

        // A seam must cut the island: rotate half the UVs by 0.5 in u.
        let mut cut = grid_uv.clone();
        let mut cursor = 0usize;
        for (fi, face) in cut.corners.iter_mut().enumerate() {
            if fi >= 4 {
                for uv in face.iter_mut() {
                    uv[0] += 0.5;
                }
            }
            cursor += face.len();
        }
        let _ = cursor;
        c.ok("seam splits island", cut.islands(&grid_mesh).len() > 1);

        // Packing keeps every coordinate in the unit square.
        let occupancy = grid_uv.pack(&islands, 0.02);
        let inside = grid_uv
            .corners
            .iter()
            .flatten()
            .all(|uv| uv[0] >= -0.001 && uv[0] <= 1.001 && uv[1] >= -0.001 && uv[1] <= 1.001);
        c.ok("packed in unit square", inside);
        c.ok(
            "packing reports occupancy",
            occupancy > 0.0 && occupancy <= 1.0 && occupancy.is_finite(),
        );

        // Overlap: stacked faces are detected, edge-sharing is not.
        c.ok("planar cube overlaps", xy.overlap_count() > 0);
        let flat = UvMap::planar(&grid_mesh, 2);
        c.eq_usize("flat grid has no overlap", flat.overlap_count(), 0);
        let mut clash = flat.clone();
        if clash.corners.len() > 1 {
            clash.corners[1] = clash.corners[0].clone();
            clash.corners[1][0][0] += 0.001;
            clash.corners[1][1][0] += 0.001;
            clash.corners[1][2][0] += 0.001;
            clash.corners[1][3][0] += 0.001;
        }
        c.ok("duplicated face detected", clash.overlap_count() > 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tsbe_core::feature::{Checks, Feature};

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        UvFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 8);
    }

    #[test]
    fn planar_projection_is_affine() {
        let mesh = Mesh::grid(3, 3, 1.0);
        let uv = UvMap::planar(&mesh, 2);
        let a = uv.corners[0][0];
        let b = uv.corners[0][1];
        assert!((b[0] - a[0]).abs() > 0.0);
    }
}
