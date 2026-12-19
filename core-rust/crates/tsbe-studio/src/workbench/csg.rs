//! Constructive solid geometry by BSP splitting.
//!
//! The classic csg.js formulation: every face is a convex polygon with a
//! plane; three boolean operations clip one solid's polygons against the
//! other's BSP tree, then rebuild. Meshes come back welded on a 1e-4 grid and
//! triangulated, because a boolean result is normally subdivided along the
//! intersection curve and n-gons there are hard to keep planar.
//!
//! Simplified: coplanar faces of the two operands are resolved as "inside" or
//! "outside" by orientation only, so two solids that merely touch face to face
//! are not supported. Polygons are split by plane, which is what makes the
//! output independent of tessellation order.

use crate::mesh::Mesh;
use std::collections::BTreeMap;

const EPS: f64 = 1e-5;

type V = [f64; 3];

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn lerp(a: V, b: V, t: f64) -> V {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

#[derive(Clone, Copy, Debug)]
struct Plane {
    n: V,
    w: f64,
}

impl Plane {
    fn from_points(a: V, b: V, c: V) -> Option<Plane> {
        let n = cross(sub(b, a), sub(c, a));
        let len = dot(n, n).sqrt();
        if len < 1e-12 {
            return None;
        }
        let n = [n[0] / len, n[1] / len, n[2] / len];
        Some(Plane { n, w: dot(n, a) })
    }

    fn flip(&mut self) {
        self.n = [-self.n[0], -self.n[1], -self.n[2]];
        self.w = -self.w;
    }

    /// Split one polygon into the four output lists (coplanar front/back plus
    /// spanning front/back), the standard csg.js classifier.
    fn split(
        &self,
        poly: &Poly,
        coplanar_front: &mut Vec<Poly>,
        coplanar_back: &mut Vec<Poly>,
        front: &mut Vec<Poly>,
        back: &mut Vec<Poly>,
    ) {
        const COPLANAR: u8 = 0;
        const FRONT: u8 = 1;
        const BACK: u8 = 2;
        const SPANNING: u8 = 3;
        let mut polygon_type = 0u8;
        let mut types = Vec::with_capacity(poly.verts.len());
        for v in &poly.verts {
            let t = dot(self.n, *v) - self.w;
            let ty = if t < -EPS {
                BACK
            } else if t > EPS {
                FRONT
            } else {
                COPLANAR
            };
            polygon_type |= ty;
            types.push(ty);
        }
        match polygon_type {
            COPLANAR => {
                if dot(self.n, poly.plane.n) > 0.0 {
                    coplanar_front.push(poly.clone());
                } else {
                    coplanar_back.push(poly.clone());
                }
            }
            FRONT => front.push(poly.clone()),
            BACK => back.push(poly.clone()),
            _ => {
                let n = poly.verts.len();
                let mut f: Vec<V> = Vec::new();
                let mut b: Vec<V> = Vec::new();
                for i in 0..n {
                    let j = (i + 1) % n;
                    let (ti, tj) = (types[i], types[j]);
                    let (vi, vj) = (poly.verts[i], poly.verts[j]);
                    if ti != BACK {
                        f.push(vi);
                    }
                    if ti != FRONT {
                        b.push(vi);
                    }
                    if (ti | tj) == SPANNING {
                        let denom = dot(self.n, sub(vj, vi));
                        let t = if denom.abs() < 1e-12 { 0.5 } else { (self.w - dot(self.n, vi)) / denom };
                        let v = lerp(vi, vj, t);
                        f.push(v);
                        b.push(v);
                    }
                }
                // Fragments keep the source polygon's plane: recomputing it from
                // the first three vertices breaks when a split leaves collinear
                // points in front, and the fragment would be dropped.
                let f = clean_ring(f);
                if f.len() >= 3 {
                    front.push(Poly { verts: f, plane: poly.plane });
                }
                let b = clean_ring(b);
                if b.len() >= 3 {
                    back.push(Poly { verts: b, plane: poly.plane });
                }
            }
        }
    }
}

/// Drop consecutive duplicate points (and a closing point repeating the first)
/// so split fragments never carry zero-length edges.
fn clean_ring(mut verts: Vec<V>) -> Vec<V> {
    verts.dedup_by(|a, b| {
        let d = sub(*a, *b);
        dot(d, d) < 1e-14
    });
    while verts.len() > 1 {
        let d = sub(verts[0], verts[verts.len() - 1]);
        if dot(d, d) < 1e-14 {
            verts.pop();
        } else {
            break;
        }
    }
    verts
}

#[derive(Clone, Debug)]
struct Poly {
    verts: Vec<V>,
    plane: Plane,
}

impl Poly {
    fn new(verts: Vec<V>) -> Option<Poly> {
        let plane = Plane::from_points(verts[0], verts[1], verts[2])?;
        Some(Poly { verts, plane })
    }

    fn flip(&mut self) {
        self.verts.reverse();
        self.plane.flip();
    }
}

#[derive(Clone, Default)]
struct Node {
    plane: Option<Plane>,
    front: Option<usize>,
    back: Option<usize>,
    polygons: Vec<Poly>,
}

#[derive(Default)]
struct Bsp {
    nodes: Vec<Node>,
}

impl Bsp {
    fn new(polys: Vec<Poly>) -> Bsp {
        let mut tree = Bsp { nodes: vec![Node::default()] };
        tree.build(0, polys);
        tree
    }

    fn build(&mut self, idx: usize, polys: Vec<Poly>) {
        if polys.is_empty() {
            return;
        }
        let plane = match self.nodes[idx].plane {
            Some(plane) => plane,
            None => {
                let plane = polys[0].plane;
                self.nodes[idx].plane = Some(plane);
                plane
            }
        };
        let mut front: Vec<Poly> = Vec::new();
        let mut back: Vec<Poly> = Vec::new();
        let mut coplanar_front: Vec<Poly> = Vec::new();
        let mut coplanar_back: Vec<Poly> = Vec::new();
        for p in &polys {
            plane.split(p, &mut coplanar_front, &mut coplanar_back, &mut front, &mut back);
        }
        self.nodes[idx].polygons.extend(coplanar_front);
        self.nodes[idx].polygons.extend(coplanar_back);
        if !front.is_empty() {
            let child = match self.nodes[idx].front {
                Some(c) => c,
                None => {
                    self.nodes.push(Node::default());
                    let c = self.nodes.len() - 1;
                    self.nodes[idx].front = Some(c);
                    c
                }
            };
            self.build(child, front);
        }
        if !back.is_empty() {
            let child = match self.nodes[idx].back {
                Some(c) => c,
                None => {
                    self.nodes.push(Node::default());
                    let c = self.nodes.len() - 1;
                    self.nodes[idx].back = Some(c);
                    c
                }
            };
            self.build(child, back);
        }
    }

    fn invert(&mut self, idx: usize) {
        if let Some(p) = self.nodes[idx].plane.as_mut() {
            p.flip();
        }
        for poly in self.nodes[idx].polygons.iter_mut() {
            poly.flip();
        }
        let front = self.nodes[idx].front;
        let back = self.nodes[idx].back;
        self.nodes[idx].front = back;
        self.nodes[idx].back = front;
        if let Some(f) = front {
            self.invert(f);
        }
        if let Some(b) = back {
            self.invert(b);
        }
    }

    fn clip_polygons(&self, idx: usize, polys: Vec<Poly>) -> Vec<Poly> {
        let Some(plane) = self.nodes[idx].plane else {
            return polys;
        };
        let mut front: Vec<Poly> = Vec::new();
        let mut back: Vec<Poly> = Vec::new();
        for p in &polys {
            let mut cf: Vec<Poly> = Vec::new();
            let mut cb: Vec<Poly> = Vec::new();
            plane.split(p, &mut cf, &mut cb, &mut front, &mut back);
            front.extend(cf);
            back.extend(cb);
        }
        let front = match self.nodes[idx].front {
            Some(c) => self.clip_polygons(c, front),
            None => front,
        };
        let back = match self.nodes[idx].back {
            Some(c) => self.clip_polygons(c, back),
            None => Vec::new(),
        };
        let mut out = front;
        out.extend(back);
        out
    }

    fn clip_to(&mut self, idx: usize, other: &Bsp) {
        let polys = std::mem::take(&mut self.nodes[idx].polygons);
        self.nodes[idx].polygons = other.clip_polygons(0, polys);
        let front = self.nodes[idx].front;
        let back = self.nodes[idx].back;
        if let Some(f) = front {
            self.clip_to(f, other);
        }
        if let Some(b) = back {
            self.clip_to(b, other);
        }
    }

    fn all_polygons(&self, idx: usize, out: &mut Vec<Poly>) {
        out.extend(self.nodes[idx].polygons.iter().cloned());
        if let Some(f) = self.nodes[idx].front {
            self.all_polygons(f, out);
        }
        if let Some(b) = self.nodes[idx].back {
            self.all_polygons(b, out);
        }
    }
}

fn polygons_of(mesh: &Mesh) -> Vec<Poly> {
    let mut polys = Vec::new();
    for tri in mesh.triangles() {
        let a = mesh.positions[tri[0] as usize];
        let b = mesh.positions[tri[1] as usize];
        let c = mesh.positions[tri[2] as usize];
        let verts = vec![
            [a[0] as f64, a[1] as f64, a[2] as f64],
            [b[0] as f64, b[1] as f64, b[2] as f64],
            [c[0] as f64, c[1] as f64, c[2] as f64],
        ];
        if let Some(p) = Poly::new(verts) {
            polys.push(p);
        }
    }
    polys
}

fn mesh_of(polys: &[Poly]) -> Mesh {
    let mut mesh = Mesh::new();
    let mut lookup: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
    let key = |v: V| -> (i64, i64, i64) {
        ((v[0] * 1e4).round() as i64, (v[1] * 1e4).round() as i64, (v[2] * 1e4).round() as i64)
    };
    let index_of = |mesh: &mut Mesh, lookup: &mut BTreeMap<(i64, i64, i64), u32>, v: V| -> u32 {
        let k = key(v);
        if let Some(i) = lookup.get(&k) {
            return *i;
        }
        let i = mesh.positions.len() as u32;
        mesh.positions.push([v[0] as f32, v[1] as f32, v[2] as f32]);
        lookup.insert(k, i);
        i
    };
    for poly in polys {
        if poly.verts.len() < 3 {
            continue;
        }
        for k in 1..poly.verts.len() - 1 {
            let a = index_of(&mut mesh, &mut lookup, poly.verts[0]);
            let b = index_of(&mut mesh, &mut lookup, poly.verts[k]);
            let c = index_of(&mut mesh, &mut lookup, poly.verts[k + 1]);
            if a == b || b == c || a == c {
                continue;
            }
            let pa = mesh.positions[a as usize];
            let pb = mesh.positions[b as usize];
            let pc = mesh.positions[c as usize];
            let e1 = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
            let e2 = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
            let area2 = cross(
                [e1[0] as f64, e1[1] as f64, e1[2] as f64],
                [e2[0] as f64, e2[1] as f64, e2[2] as f64],
            );
            if dot(area2, area2) < 1e-16 {
                continue;
            }
            mesh.faces.push(vec![a, b, c]);
        }
    }
    mesh
}

/// `op` is "union", "subtract" or "intersect".
pub fn boolean(a: &Mesh, b: &Mesh, op: &str) -> Mesh {
    let mut a = Bsp::new(polygons_of(a));
    let mut b = Bsp::new(polygons_of(b));
    match op {
        "subtract" => {
            a.invert(0);
            a.clip_to(0, &b);
            b.clip_to(0, &a);
            b.invert(0);
            b.clip_to(0, &a);
            b.invert(0);
            let mut all = Vec::new();
            b.all_polygons(0, &mut all);
            a.build(0, all);
            a.invert(0);
        }
        "intersect" => {
            a.invert(0);
            b.clip_to(0, &a);
            b.invert(0);
            a.clip_to(0, &b);
            b.clip_to(0, &a);
            let mut all = Vec::new();
            b.all_polygons(0, &mut all);
            a.build(0, all);
            a.invert(0);
        }
        _ => {
            a.clip_to(0, &b);
            b.clip_to(0, &a);
            b.invert(0);
            b.clip_to(0, &a);
            b.invert(0);
            let mut all = Vec::new();
            b.all_polygons(0, &mut all);
            a.build(0, all);
        }
    }
    let mut out = Vec::new();
    a.all_polygons(0, &mut out);
    let mut mesh = mesh_of(&out);
    // BSP clipping leaves T-junctions where a polygon on one solid was split
    // by a plane the neighbouring polygon never met. They are geometrically
    // closed but topologically open, so insert the missing vertices on edges.
    repair_t_junctions(&mut mesh);
    mesh
}

/// Split face edges at any mesh vertex that lies on them, so every shared
/// boundary is one edge on both sides. Vertices that no longer appear in any
/// face are dropped afterwards.
fn repair_t_junctions(mesh: &mut Mesh) {
    let positions = mesh.positions.clone();
    let eps2 = 1e-8f32;
    let mut changed = false;
    let mut faces = Vec::with_capacity(mesh.faces.len());
    for face in &mesh.faces {
        let mut ring: Vec<u32> = Vec::with_capacity(face.len());
        let n = face.len();
        for i in 0..n {
            let a = face[i];
            let b = face[(i + 1) % n];
            ring.push(a);
            let pa = positions[a as usize];
            let pb = positions[b as usize];
            let ab = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
            let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
            if len2 < 1e-12 {
                continue;
            }
            let mut hits: Vec<(f32, u32)> = Vec::new();
            for (vi, pv) in positions.iter().enumerate() {
                let vi = vi as u32;
                if vi == a || vi == b {
                    continue;
                }
                let ap = [pv[0] - pa[0], pv[1] - pa[1], pv[2] - pa[2]];
                let t = (ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / len2;
                if t <= 1e-4 || t >= 1.0 - 1e-4 {
                    continue;
                }
                let dx = ap[0] - ab[0] * t;
                let dy = ap[1] - ab[1] * t;
                let dz = ap[2] - ab[2] * t;
                if dx * dx + dy * dy + dz * dz <= eps2 {
                    hits.push((t, vi));
                }
            }
            if hits.is_empty() {
                continue;
            }
            hits.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
            let mut last = u32::MAX;
            for (_, v) in hits {
                if v != last && ring.last() != Some(&v) {
                    ring.push(v);
                    last = v;
                    changed = true;
                }
            }
        }
        faces.push(ring);
    }
    if !changed {
        return;
    }
    mesh.faces = faces;
    // Compact: drop vertices no face references any more.
    let mut used = vec![false; mesh.positions.len()];
    for f in &mesh.faces {
        for &v in f {
            used[v as usize] = true;
        }
    }
    if used.iter().any(|u| !*u) {
        let mut remap = vec![0u32; used.len()];
        let mut positions = Vec::with_capacity(used.len());
        for (i, &u) in used.iter().enumerate() {
            if u {
                remap[i] = positions.len() as u32;
                positions.push(mesh.positions[i]);
            }
        }
        for f in &mut mesh.faces {
            for v in f.iter_mut() {
                *v = remap[*v as usize];
            }
        }
        mesh.positions = positions;
    }
}

#[cfg(test)]
impl Mesh {
    /// Test helper: every vertex sits inside the given box.
    fn offsets_within(&self, bound: f32) -> bool {
        self.positions.iter().all(|p| p.iter().all(|v| v.abs() <= bound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signed_volume(mesh: &Mesh) -> f32 {
        let mut v = 0.0f32;
        for t in mesh.triangles() {
            let a = mesh.positions[t[0] as usize];
            let b = mesh.positions[t[1] as usize];
            let c = mesh.positions[t[2] as usize];
            v += (a[0] * (b[1] * c[2] - b[2] * c[1])
                - a[1] * (b[0] * c[2] - b[2] * c[0])
                + a[2] * (b[0] * c[1] - b[1] * c[0]))
                / 6.0;
        }
        v
    }

    #[test]
    fn cube_subtract_cube_leaves_the_ear_cut() {
        // A 1.2 cube poking 0.6 into the +x face of a 2.0 cube: a square pocket
        // 1.2 wide and 0.6 deep. Removed volume 0.6 * 1.2 * 1.2 = 0.864.
        let a = Mesh::cube(2.0);
        let mut b = Mesh::cube(1.2);
        b.translate([1.0, 0.0, 0.0]);
        let cut = boolean(&a, &b, "subtract");
        assert!(cut.faces.len() >= 12, "faces: {}", cut.faces.len());
        let vol = signed_volume(&cut);
        assert!((vol - (8.0 - 0.864)).abs() < 0.02, "pocket volume: {vol}");
        // Surface: 24 - 1.44 (hole) + 2.88 (walls) + 1.44 (back) = 26.88.
        assert!((cut.area() - 26.88).abs() < 0.05, "pocket area: {}", cut.area());
        assert!(cut.is_closed(), "a solid cut by a solid stays closed");
    }

    #[test]
    fn union_and_intersect_agree_with_inclusion() {
        // Offset in all three axes so no faces of the two cubes are coplanar.
        let a = Mesh::cube(2.0);
        let mut b = Mesh::cube(1.4);
        b.translate([0.9, 0.25, -0.1]);
        let u = boolean(&a, &b, "union");
        let i = boolean(&a, &b, "intersect");
        assert!(u.faces.len() > 12 && i.faces.len() > 6);
        assert!(u.is_closed(), "union is closed: {} faces", u.faces.len());
        assert!(i.is_closed(), "intersect is closed: {} faces", i.faces.len());
        assert!(u.offsets_within(2.05) && i.offsets_within(1.55));
        assert!(i.faces.len() < u.faces.len());
        // Inclusion: vol(A) + vol(B) = vol(union) + vol(intersect).
        let va = signed_volume(&a);
        let vb = signed_volume(&b);
        let vu = signed_volume(&u);
        let vi = signed_volume(&i);
        assert!((va + vb - (vu + vi)).abs() < 0.03, "volumes: {va}+{vb} vs {vu}+{vi}");
        assert!(vu > va && vi > 0.5 && vi < vb);
    }
}
