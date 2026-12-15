//! Mesh kernel: indexed polygon meshes with real extrude, bevel and Catmull-Clark subdivision.
//!
//! Faces are n-gons, not triangles, because that is what a modeller works with
//! and what makes subdivision and bevel well defined. Triangulation happens at
//! upload time, not in the document.
//!
//! What is modelled: topology-preserving extrusion, face bevel (inset + offset),
//! one level of Catmull-Clark, crease-free normal recomputation, and manifold
//! validation. What is not: edge-loop bevel with profile curves, boolean
//! operations, and non-manifold repair. Those are separate subsystems, and the
//! checks below do not pretend otherwise.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

pub type Vert = [f32; 3];

/// An indexed polygon mesh. Every face lists its corners in winding order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub positions: Vec<Vert>,
    pub faces: Vec<Vec<u32>>,
}

impl Mesh {
    pub fn new() -> Self {
        Mesh::default()
    }

    /// A unit cube, the standard sanity mesh.
    pub fn cube(size: f32) -> Self {
        let h = size / 2.0;
        let positions = vec![
            [-h, -h, -h],
            [h, -h, -h],
            [h, h, -h],
            [-h, h, -h],
            [-h, -h, h],
            [h, -h, h],
            [h, h, h],
            [-h, h, h],
        ];
        let faces = vec![
            vec![0, 3, 2, 1], // -z
            vec![4, 5, 6, 7], // +z
            vec![0, 1, 5, 4], // -y
            vec![2, 3, 7, 6], // +y
            vec![1, 2, 6, 5], // +x
            vec![0, 4, 7, 3], // -x
        ];
        Mesh { positions, faces }
    }

    /// A grid in the XY plane, split into quads. Used by sculpting and by the
    /// terrain preview, where a regular lattice keeps brush maths cheap.
    pub fn grid(nx: usize, ny: usize, spacing: f32) -> Self {
        let mut positions = Vec::with_capacity(nx * ny);
        for y in 0..ny {
            for x in 0..nx {
                positions.push([
                    x as f32 * spacing,
                    y as f32 * spacing,
                    0.0,
                ]);
            }
        }
        let mut faces = Vec::new();
        for y in 0..ny.saturating_sub(1) {
            for x in 0..nx.saturating_sub(1) {
                let i = (y * nx + x) as u32;
                faces.push(vec![i, i + 1, i + nx as u32 + 1, i + nx as u32]);
            }
        }
        Mesh { positions, faces }
    }

    pub fn vert_count(&self) -> usize {
        self.positions.len()
    }

    pub fn face_count(&self) -> usize {
        self.faces.len()
    }

    /// Euler characteristic V - E + F. A closed genus-0 surface is 2.
    pub fn euler(&self) -> i64 {
        let edges = self.edge_counts();
        self.positions.len() as i64 - edges.len() as i64 + self.faces.len() as i64
    }

    /// Undirected edge -> number of incident faces.
    pub fn edge_counts(&self) -> BTreeMap<(u32, u32), u32> {
        let mut map = BTreeMap::new();
        for face in &self.faces {
            for i in 0..face.len() {
                let a = face[i];
                let b = face[(i + 1) % face.len()];
                let key = if a < b { (a, b) } else { (b, a) };
                *map.entry(key).or_insert(0) += 1;
            }
        }
        map
    }

    /// True when every edge is shared by exactly two faces. This is the property
    /// extrusion and subdivision must preserve; a stray hole is a bug, and
    /// catching it here is cheaper than catching it in the renderer.
    pub fn is_closed(&self) -> bool {
        self.edge_counts().values().all(|count| *count == 2)
    }

    pub fn area(&self) -> f32 {
        self.faces
            .iter()
            .map(|face| {
                // Newell's method: correct for non-planar n-gons, unlike a fan.
                let mut n = [0.0f32; 3];
                for i in 0..face.len() {
                    let a = self.positions[face[i] as usize];
                    let b = self.positions[face[(i + 1) % face.len()] as usize];
                    n[0] += (a[1] - b[1]) * (a[2] + b[2]);
                    n[1] += (a[2] - b[2]) * (a[0] + b[0]);
                    n[2] += (a[0] - b[0]) * (a[1] + b[1]);
                }
                0.5 * (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt()
            })
            .sum()
    }

    /// Outward normal of one face, normalised (Newell again).
    pub fn face_normal(&self, face: &[u32]) -> Vert {
        let mut n = [0.0f32; 3];
        for i in 0..face.len() {
            let a = self.positions[face[i] as usize];
            let b = self.positions[face[(i + 1) % face.len()] as usize];
            n[0] += (a[1] - b[1]) * (a[2] + b[2]);
            n[1] += (a[2] - b[2]) * (a[0] + b[0]);
            n[2] += (a[0] - b[0]) * (a[1] + b[1]);
        }
        normalize(n)
    }

    /// Area-weighted vertex normals. Weighting by area matters on a cube with
    /// subdivided faces: unweighted averaging tilts normals towards whichever
    /// face has more vertices.
    pub fn vertex_normals(&self) -> Vec<Vert> {
        let mut out = vec![[0.0f32; 3]; self.positions.len()];
        for face in &self.faces {
            let mut n = [0.0f32; 3];
            for i in 0..face.len() {
                let a = self.positions[face[i] as usize];
                let b = self.positions[face[(i + 1) % face.len()] as usize];
                n[0] += (a[1] - b[1]) * (a[2] + b[2]);
                n[1] += (a[2] - b[2]) * (a[0] + b[0]);
                n[2] += (a[0] - b[0]) * (a[1] + b[1]);
            }
            // Newell's n has magnitude 2 * area, so accumulating it *is* the
            // area weighting.
            for &v in face {
                let slot = &mut out[v as usize];
                slot[0] += n[0];
                slot[1] += n[1];
                slot[2] += n[2];
            }
        }
        out.into_iter().map(normalize).collect()
    }

    /// Move every vertex along a direction. The UI uses this for "extrude
    /// region", where the region is defined by a face selection.
    pub fn translate(&mut self, delta: Vert) {
        for p in &mut self.positions {
            p[0] += delta[0];
            p[1] += delta[1];
            p[2] += delta[2];
        }
    }

    /// Extrude a set of faces by `offset` along their averaged normal.
    ///
    /// The new geometry is: a copy of each selected face lifted by the offset,
    /// side walls along the boundary of the selection, and the original faces
    /// removed. Interior edges of the selection get no wall, which is what makes
    /// a multi-face extrusion behave like one solid rather than a stack of boxes.
    pub fn extrude(&mut self, selected: &[usize], offset: f32) -> ExtrudeStats {
        let mut selected: Vec<usize> = selected
            .into_iter()
            .copied()
            .filter(|&i| i < self.faces.len())
            .collect();
        selected.sort_unstable();
        selected.dedup();
        if selected.is_empty() {
            return ExtrudeStats::default();
        }

        // One normal for the whole selection: extruding faces along their own
        // normals tears the mesh at concave joins.
        let mut dir = [0.0f32; 3];
        for &fi in &selected {
            let n = self.face_normal(&self.faces[fi]);
            dir[0] += n[0];
            dir[1] += n[1];
            dir[2] += n[2];
        }
        dir = normalize(dir);
        let delta = [dir[0] * offset, dir[1] * offset, dir[2] * offset];

        // Duplicate only the vertices actually used, and remap consistently so
        // neighbouring faces still share their corners.
        let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
        let mut new_faces = Vec::with_capacity(selected.len());
        for &fi in &selected {
            let mut face = Vec::with_capacity(self.faces[fi].len());
            for &v in &self.faces[fi] {
                let next = *remap.entry(v).or_insert_with(|| {
                    let base = self.positions[v as usize];
                    self.positions.push([base[0] + delta[0], base[1] + delta[1], base[2] + delta[2]]);
                    (self.positions.len() - 1) as u32
                });
                face.push(next);
            }
            new_faces.push(face);
        }

        // Boundary of the selection: an edge used by exactly one selected face.
        let mut edge_use: BTreeMap<(u32, u32), usize> = BTreeMap::new();
        for &fi in &selected {
            let face = &self.faces[fi];
            for i in 0..face.len() {
                let a = face[i];
                let b = face[(i + 1) % face.len()];
                let key = if a < b { (a, b) } else { (b, a) };
                *edge_use.entry(key).or_insert(0) += 1;
            }
        }

        let mut walls = 0usize;
        for (&(a, b), &count) in &edge_use {
            if count != 1 {
                continue; // interior edge: the two faces stay welded
            }
            // Recover the winding from the face that owns the edge.
            let owner = selected
                .iter()
                .map(|&fi| &self.faces[fi])
                .find(|face| {
                    face.windows(2)
                        .chain(std::iter::once(&[face[face.len() - 1], face[0]][..]))
                        .any(|w| w[0] == a && w[1] == b)
                });
            let (lo, hi) = match owner {
                Some(face) => {
                    let i = (0..face.len())
                        .find(|&i| face[i] == a && face[(i + 1) % face.len()] == b)
                        .unwrap();
                    (face[i], face[(i + 1) % face.len()])
                }
                None => (a, b),
            };
            let up_lo = remap[&lo];
            let up_hi = remap[&hi];
            // Wall keeps the volume outward: (lo, hi, hi', lo').
            self.faces.push(vec![lo, hi, up_hi, up_lo]);
            walls += 1;
        }

        for &fi in selected.iter().rev() {
            self.faces.remove(fi);
        }
        self.faces.extend(new_faces);

        ExtrudeStats {
            faces: selected.len(),
            walls,
            new_vertices: remap.len(),
        }
    }

    /// Bevel a set of faces: inset the face by `inset` and raise it by `lift`,
    /// filling the ring between the original outline and the new one.
    ///
    /// This is the face-bevel that produces a chamfered panel, not an edge-loop
    /// bevel with a profile. The ring quads are planar because the inset is
    /// computed with the face's own plane.
    pub fn bevel_faces(&mut self, selected: &[usize], inset: f32, lift: f32) -> ExtrudeStats {
        let mut stats = ExtrudeStats::default();
        let mut selected: Vec<usize> = selected
            .into_iter()
            .copied()
            .filter(|&i| i < self.faces.len())
            .collect();
        selected.sort_unstable();
        selected.dedup();

        for &fi in &selected {
            let face = self.faces[fi].clone();
            if face.len() < 3 {
                continue;
            }
            let centre = centroid(&self.positions, &face);
            let normal = self.face_normal(&face);

            let mut inner = Vec::with_capacity(face.len());
            for &v in &face {
                let p = self.positions[v as usize];
                // Pull the corner towards the centroid, then lift along the
                // normal. Doing it per corner keeps the ring quad planar.
                let dir = [centre[0] - p[0], centre[1] - p[1], centre[2] - p[2]];
                let len = (dir[0] * dir[0] + dir[1] * dir[1] + dir[2] * dir[2]).sqrt();
                let t = if len > 1e-6 { (inset / len).min(0.45) } else { 0.0 };
                inner.push([
                    p[0] + dir[0] * t + normal[0] * lift,
                    p[1] + dir[1] * t + normal[1] * lift,
                    p[2] + dir[2] * t + normal[2] * lift,
                ]);
            }
            let base = self.positions.len() as u32;
            self.positions.extend(inner);
            let raised: Vec<u32> = (0..face.len() as u32).map(|i| base + i).collect();

            for i in 0..face.len() {
                let j = (i + 1) % face.len();
                // Ring quad: outer edge (v_i, v_j), inner edge raised, same winding.
                self.faces.push(vec![face[i], face[j], raised[j], raised[i]]);
                stats.walls += 1;
            }
            self.faces[fi] = raised;
            stats.faces += 1;
        }
        stats.new_vertices = stats.walls; // one inner vertex per corner per face
        stats
    }

    /// One level of Catmull-Clark.
    ///
    /// Face points are centroids; edge points average the edge with the two
    /// adjacent face points; vertex points follow the (F + 2R + (n-3)P) / n rule.
    /// Quads in, quads out, and the surface stays closed if it started closed.
    pub fn subdivide(&self) -> Mesh {
        if self.faces.is_empty() {
            return self.clone();
        }

        // Face points.
        let face_points: Vec<Vert> = self
            .faces
            .iter()
            .map(|f| centroid(&self.positions, f))
            .collect();

        // Edge -> (adjacent faces).
        let mut edge_faces: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        for (fi, face) in self.faces.iter().enumerate() {
            for i in 0..face.len() {
                let a = face[i];
                let b = face[(i + 1) % face.len()];
                let key = if a < b { (a, b) } else { (b, a) };
                edge_faces.entry(key).or_default().push(fi);
            }
        }

        let mut positions = Vec::new();
        // New vertices: [original verts][face points][edge points].
        positions.extend_from_slice(&self.positions);
        let face_base = positions.len() as u32;
        positions.extend_from_slice(&face_points);

        let mut edge_index: BTreeMap<(u32, u32), u32> = BTreeMap::new();
        for (&(a, b), faces) in &edge_faces {
            let pa = self.positions[a as usize];
            let pb = self.positions[b as usize];
            let mut p = [
                (pa[0] + pb[0]) * 0.5,
                (pa[1] + pb[1]) * 0.5,
                (pa[2] + pb[2]) * 0.5,
            ];
            if faces.len() == 2 {
                // Interior edge: average with the two face points.
                let f0 = face_points[faces[0]];
                let f1 = face_points[faces[1]];
                for k in 0..3 {
                    p[k] = (pa[k] + pb[k] + f0[k] + f1[k]) * 0.25;
                }
            }
            edge_index.insert((a, b), positions.len() as u32);
            positions.push(p);
        }

        // Vertex points.
        let mut vert_faces: Vec<Vec<usize>> = vec![Vec::new(); self.positions.len()];
        let mut vert_edges: Vec<Vec<(u32, u32)>> = vec![Vec::new(); self.positions.len()];
        for (fi, face) in self.faces.iter().enumerate() {
            for i in 0..face.len() {
                let a = face[i];
                let b = face[(i + 1) % face.len()];
                vert_faces[a as usize].push(fi);
                let key = if a < b { (a, b) } else { (b, a) };
                if !vert_edges[a as usize].contains(&key) {
                    vert_edges[a as usize].push(key);
                }
            }
        }
        for (vi, p) in self.positions.iter().enumerate() {
            let faces = &vert_faces[vi];
            let edges = &vert_edges[vi];
            let n = edges.len() as f32;
            if n < 3.0 || faces.len() != edges.len() {
                continue; // boundary or degenerate: keep the point
            }
            let mut f = [0.0f32; 3];
            for &fi in faces {
                let fp = face_points[fi];
                f[0] += fp[0];
                f[1] += fp[1];
                f[2] += fp[2];
            }
            f = [f[0] / faces.len() as f32, f[1] / faces.len() as f32, f[2] / faces.len() as f32];
            let mut r = [0.0f32; 3];
            for key in edges {
                let a = self.positions[key.0 as usize];
                let b = self.positions[key.1 as usize];
                r[0] += (a[0] + b[0]) * 0.5;
                r[1] += (a[1] + b[1]) * 0.5;
                r[2] += (a[2] + b[2]) * 0.5;
            }
            r = [r[0] / n, r[1] / n, r[2] / n];
            for k in 0..3 {
                positions[vi][k] = (f[k] + 2.0 * r[k] + (n - 3.0) * p[k]) / n;
            }
        }

        // New faces: one quad per corner of each old face.
        let mut faces = Vec::new();
        for (fi, face) in self.faces.iter().enumerate() {
            let count = face.len();
            for i in 0..count {
                let prev = face[(i + count - 1) % count];
                let v = face[i];
                let next = face[(i + 1) % count];
                let e_prev = edge_index[&(if prev < v { (prev, v) } else { (v, prev) })];
                let e_next = edge_index[&(if v < next { (v, next) } else { (next, v) })];
                faces.push(vec![v, e_next, face_base + fi as u32, e_prev]);
            }
        }

        Mesh { positions, faces }
    }

    /// Fan triangulation for upload. Preserves winding.
    pub fn triangles(&self) -> Vec<[u32; 3]> {
        let mut out = Vec::with_capacity(self.faces.len());
        for face in &self.faces {
            if face.len() < 3 {
                continue;
            }
            for i in 1..face.len() - 1 {
                out.push([face[0], face[i], face[i + 1]]);
            }
        }
        out
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExtrudeStats {
    pub faces: usize,
    pub walls: usize,
    pub new_vertices: usize,
}

fn centroid(positions: &[Vert], face: &[u32]) -> Vert {
    let mut c = [0.0f32; 3];
    for &v in face {
        let p = positions[v as usize];
        c[0] += p[0];
        c[1] += p[1];
        c[2] += p[2];
    }
    let n = face.len().max(1) as f32;
    [c[0] / n, c[1] / n, c[2] / n]
}

fn normalize(v: Vert) -> Vert {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len < 1e-9 {
        [0.0, 0.0, 0.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

pub struct MeshFeature;

impl Feature for MeshFeature {
    fn key(&self) -> &'static str {
        "studio.p1.mesh"
    }
    fn name(&self) -> &'static str {
        "Mesh editing"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "Mesh::cube",
            "Mesh::grid",
            "Mesh::extrude",
            "Mesh::bevel_faces",
            "Mesh::subdivide",
            "Mesh::vertex_normals",
            "Mesh::triangles",
            "Mesh::euler",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let cube = Mesh::cube(2.0);
        c.eq_usize("cube verts", cube.vert_count(), 8);
        c.eq_usize("cube faces", cube.face_count(), 6);
        c.ok("cube closed", cube.is_closed());
        c.eq_usize("cube euler", cube.euler() as usize, 2);
        c.close("cube area", cube.area().into(), 24.0, 1e-4);

        // Extruding one face adds 4 verts, removes 1 face, adds 1 + 4 walls.
        let mut extruded = cube.clone();
        let stats = extruded.extrude(&[1], 0.5);
        c.eq_usize("extrude new verts", stats.new_vertices, 4);
        c.eq_usize("extrude walls", stats.walls, 4);
        c.ok("extrude keeps shell closed", extruded.is_closed());
        // Removing a 4-unit face and adding its lifted copy leaves the area
        // unchanged; the four walls add 2 x 0.5 each.
        c.close("extrude adds walls", extruded.area().into(), 28.0, 1e-4);
        c.eq_usize("extrude face count", extruded.face_count(), 10);

        // Interference: extruding two adjacent faces must weld the shared edge,
        // so 6 new verts and 6 walls, not 8 and 8. Face 0 (-z) and face 2 (-y)
        // share the edge 0-1; faces 2 and 3 would be opposite and prove nothing.
        let mut pair = cube.clone();
        let pair_stats = pair.extrude(&[0, 2], 0.25);
        c.eq_usize("multi-face extrude verts", pair_stats.new_vertices, 6);
        c.eq_usize("multi-face extrude walls", pair_stats.walls, 6);
        c.ok("multi-face extrude closed", pair.is_closed());

        // Bevel one face: the ring replaces the face with 4 quads + 1 face.
        let mut bevelled = cube.clone();
        let b = bevelled.bevel_faces(&[0], 0.3, 0.1);
        c.eq_usize("bevel ring quads", b.walls, 4);
        c.ok("bevel keeps shell closed", bevelled.is_closed());

        // Catmull-Clark: each quad becomes 4 quads, and the shell stays closed.
        let sub = cube.subdivide();
        c.eq_usize("subdiv faces", sub.face_count(), 24);
        c.ok("subdiv closed", sub.is_closed());
        c.eq_usize("subdiv euler", sub.euler() as usize, 2);
        // A cube collapses towards a sphere: area shrinks, volume is preserved-ish.
        c.ok("subdiv shrinks area", sub.area() < cube.area());

        // Normals on a cube point along the axis of their face.
        let normals = cube.vertex_normals();
        let corner = normals[6]; // (+,+,+)
        c.close("normal x", corner[0] as f64, 0.577350, 1e-4);
        c.close("normal y", corner[1] as f64, 0.577350, 1e-4);
        c.close("normal z", corner[2] as f64, 0.577350, 1e-4);

        // Triangulation of an n-gon keeps winding and count.
        let tris = cube.triangles();
        c.eq_usize("triangulated cube", tris.len(), 12);
        let grid = Mesh::grid(4, 4, 1.0);
        c.eq_usize("grid verts", grid.vert_count(), 16);
        c.eq_usize("grid faces", grid.face_count(), 9);
        c.close("grid area", grid.area().into(), 9.0, 1e-4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        MeshFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 8);
    }

    #[test]
    fn subdivision_is_stable_over_two_levels() {
        let cube = Mesh::cube(1.0);
        let once = cube.subdivide();
        let twice = once.subdivide();
        assert!(twice.is_closed());
        assert_eq!(twice.euler(), 2);
        assert_eq!(twice.face_count(), 96);
    }

    #[test]
    fn extrusion_never_leaves_open_edges() {
        for face in 0..6 {
            let mut mesh = Mesh::cube(1.0);
            mesh.extrude(&[face], 0.3);
            assert!(mesh.is_closed(), "face {face} left an open edge");
        }
    }
}
