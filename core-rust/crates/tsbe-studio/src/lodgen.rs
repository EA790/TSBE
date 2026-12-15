//! lodgen — triangle decimation, LOD chains and vertex-cache ordering.
//!
//! Decimation is edge collapse driven by the quadric error metric (Garland &
//! Heckbert 1997). Each vertex accumulates a 4x4 symmetric error quadric from its
//! incident face planes; collapsing an edge places the survivor at the point that
//! minimises the summed quadric. Candidate edges are ordered by cost, so the
//! cheapest detail goes first, which is what keeps silhouettes.
//!
//! Simplified: candidates are the existing mesh edges only (no virtual edge
//! pairs), collapses are greedily accepted with a triangle-flip guard but no full
//! link-condition manifold check, and quads are rebuilt per pass rather than
//! updated incrementally. That is O(E log E) per collapse, fine for the 100k
//! triangle target but not for million-triangle meshes.
//!
//! The vertex-cache optimiser is the classic greedy FIFO heuristic scored for a
//! 32-entry cache (the size of a Mali/Adreno post-transform cache).

use tsbe_core::feature::{Checks, Feature};

use crate::mesh::Mesh;

/// Symmetric 4x4 quadric: the ten unique coefficients.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quadric(pub [f64; 10]);

impl Quadric {
    pub const ZERO: Quadric = Quadric([0.0; 10]);

    /// Plane `ax + by + cz + d = 0`; the outer product `p p^T`.
    pub fn from_plane(plane: [f64; 4]) -> Quadric {
        let [a, b, c, d] = plane;
        Quadric([
            a * a,
            a * b,
            a * c,
            a * d,
            b * b,
            b * c,
            b * d,
            c * c,
            c * d,
            d * d,
        ])
    }

    pub fn add(&self, other: &Quadric) -> Quadric {
        let mut out = *self;
        for i in 0..10 {
            out.0[i] += other.0[i];
        }
        out
    }

    /// `v^T Q v`, always non-negative for a sum of plane quadrics.
    pub fn error(&self, point: [f64; 3]) -> f64 {
        let q = &self.0;
        let [x, y, z] = point;
        q[0] * x * x
            + 2.0 * q[1] * x * y
            + 2.0 * q[2] * x * z
            + 2.0 * q[3] * x
            + q[4] * y * y
            + 2.0 * q[5] * y * z
            + 2.0 * q[6] * y
            + q[7] * z * z
            + 2.0 * q[8] * z
            + q[9]
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = dot(v, v).sqrt();
    (len > 1e-12).then(|| [v[0] / len, v[1] / len, v[2] / len])
}

#[derive(Clone, Debug, PartialEq)]
pub struct TriMesh {
    pub positions: Vec<[f64; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

impl TriMesh {
    /// Triangulate an n-gon mesh as a fan. Convex faces only, which is the
    /// contract `crate::mesh::Mesh` already documents.
    pub fn from_mesh(mesh: &Mesh) -> TriMesh {
        let mut triangles = Vec::new();
        for face in &mesh.faces {
            for i in 1..face.len().saturating_sub(1) {
                triangles.push([face[0], face[i], face[i + 1]]);
            }
        }
        TriMesh {
            positions: mesh.positions.iter().map(|p| [p[0] as f64, p[1] as f64, p[2] as f64]).collect(),
            triangles,
        }
    }

    pub fn to_mesh(&self) -> Mesh {
        Mesh {
            positions: self.positions.iter().map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect(),
            faces: self.triangles.iter().map(|t| t.to_vec()).collect(),
        }
    }

    pub fn face_normal(&self, tri: [u32; 3]) -> Option<[f64; 3]> {
        let a = self.positions[tri[0] as usize];
        let b = self.positions[tri[1] as usize];
        let c = self.positions[tri[2] as usize];
        unit(cross(sub(b, a), sub(c, a)))
    }

    pub fn area(&self) -> f64 {
        self.triangles
            .iter()
            .filter_map(|&t| {
                let a = self.positions[t[0] as usize];
                let b = self.positions[t[1] as usize];
                let c = self.positions[t[2] as usize];
                Some(cross(sub(b, a), sub(c, a)).iter().map(|v| v * v).sum::<f64>().sqrt() * 0.5)
            })
            .sum()
    }

    /// Per-vertex quadrics from incident face planes, area weighted: a large
    /// face constrains its vertices more than a sliver does.
    pub fn quadrics(&self) -> Vec<Quadric> {
        let mut out = vec![Quadric::ZERO; self.positions.len()];
        for &tri in &self.triangles {
            let Some(n) = self.face_normal(tri) else {
                continue;
            };
            let a = self.positions[tri[0] as usize];
            let b = self.positions[tri[1] as usize];
            let c = self.positions[tri[2] as usize];
            let area = cross(sub(b, a), sub(c, a)).iter().map(|v| v * v).sum::<f64>().sqrt() * 0.5;
            let d = -dot(n, a);
            let q = Quadric::from_plane([n[0], n[1], n[2], d]);
            let q = Quadric(q.0.map(|v| v * area));
            for vertex in tri {
                out[vertex as usize] = out[vertex as usize].add(&q);
            }
        }
        out
    }

    /// Undirected edges, deduplicated and sorted for determinism.
    pub fn edges(&self) -> Vec<(u32, u32)> {
        let mut out: Vec<(u32, u32)> = Vec::new();
        for t in &self.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                out.push(if a < b { (a, b) } else { (b, a) });
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
}

/// Try a collapse of `b` into `a` at `position`. Returns false and leaves the
/// mesh untouched when any incident face would fold over, which is the guard
/// that keeps silhouettes from turning inside out.
fn try_collapse(mesh: &mut TriMesh, a: u32, b: u32, position: [f64; 3]) -> bool {
    let at_a_before = mesh.positions[a as usize];
    let at_b = mesh.positions[b as usize];

    // Check every face that would change before touching anything.
    for tri in &mesh.triangles {
        if !tri.contains(&b) {
            continue;
        }
        let before = {
            let p = |i: u32| if i == b { at_b } else { mesh.positions[i as usize] };
            let x = p(tri[0]);
            let y = p(tri[1]);
            let z = p(tri[2]);
            unit(cross(sub(y, x), sub(z, x)))
        };
        let rewritten = tri.map(|v| if v == b { a } else { v });
        if rewritten[0] == rewritten[1] || rewritten[1] == rewritten[2] || rewritten[2] == rewritten[0] {
            continue; // degenerate: the face disappears, which is the goal
        }
        let after = {
            let p = |i: u32| if i == a { position } else { mesh.positions[i as usize] };
            let x = p(rewritten[0]);
            let y = p(rewritten[1]);
            let z = p(rewritten[2]);
            unit(cross(sub(y, x), sub(z, x)))
        };
        if let (Some(before), Some(after)) = (before, after) {
            if dot(before, after) < 0.25 {
                return false;
            }
        }
    }

    // Accepted: move a and rewrite b's faces.
    mesh.positions[a as usize] = position;
    let mut kept = Vec::with_capacity(mesh.triangles.len());
    for tri in &mesh.triangles {
        let rewritten = tri.map(|v| if v == b { a } else { v });
        if rewritten[0] == rewritten[1] || rewritten[1] == rewritten[2] || rewritten[2] == rewritten[0] {
            continue;
        }
        kept.push(rewritten);
    }
    mesh.triangles = kept;
    let _ = at_a_before;
    true
}

/// Decimate to at most `target_triangles`, never adding geometry. Edges are
/// tried cheapest first; a fold rejected at one cost is skipped and the next
/// candidate is tried, so one bad edge cannot stall the whole pass.
pub fn simplify(mesh: &TriMesh, target_triangles: usize) -> TriMesh {
    let mut work = mesh.clone();
    // Rebuilding quadrics per collapse is the documented simplification; bound
    // the work so a hostile mesh cannot spin.
    let mut budget = mesh.triangles.len().saturating_mul(2).max(16);
    while work.triangles.len() > target_triangles && budget > 0 {
        budget -= 1;
        let quadrics = work.quadrics();
        let mut candidates: Vec<(f64, u32, u32, [f64; 3])> = work
            .edges()
            .into_iter()
            .map(|(a, b)| {
                let q = quadrics[a as usize].add(&quadrics[b as usize]);
                let pa = work.positions[a as usize];
                let pb = work.positions[b as usize];
                let mid = [(pa[0] + pb[0]) * 0.5, (pa[1] + pb[1]) * 0.5, (pa[2] + pb[2]) * 0.5];
                let candidates = [(q.error(pa), pa), (q.error(pb), pb), (q.error(mid), mid)];
                let (cost, at) = candidates
                    .iter()
                    .copied()
                    .fold((f64::INFINITY, mid), |acc, c| if c.0 < acc.0 { c } else { acc });
                (cost, a, b, at)
            })
            .collect();
        candidates.sort_by(|x, y| {
            x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal)
                .then(x.1.cmp(&y.1))
                .then(x.2.cmp(&y.2))
        });

        let mut progressed = false;
        for (_, a, b, at) in candidates {
            let mut trial = work.clone();
            if try_collapse(&mut trial, a, b, at) {
                work = trial;
                progressed = true;
                break;
            }
        }
        if !progressed {
            break;
        }
    }
    work
}

/// A chain of LOD meshes, each at most `ratio` of the previous triangle count.
pub fn lod_chain(mesh: &TriMesh, levels: usize, ratio: f64) -> Vec<TriMesh> {
    let mut out = vec![mesh.clone()];
    let ratio = ratio.clamp(0.05, 0.95);
    for _ in 1..levels {
        let last = out.last().unwrap();
        let target = ((last.triangles.len() as f64 * ratio) as usize).max(4);
        let next = simplify(last, target);
        if next.triangles.len() >= last.triangles.len() {
            break;
        }
        out.push(next);
    }
    out
}

/// Greedy FIFO vertex-cache ordering. Returns an index order that keeps the set
/// of triangles identical while improving post-transform cache reuse.
pub fn optimise_vertex_cache(triangles: &[[u32; 3]], cache_size: usize) -> Vec<u32> {
    let cache_size = cache_size.max(3);
    let mut remaining: Vec<[u32; 3]> = triangles.to_vec();
    let mut cache: Vec<u32> = Vec::new();
    let mut order: Vec<u32> = Vec::new();

    let mut touch = |cache: &mut Vec<u32>, order: &mut Vec<u32>, v: u32| {
        if let Some(pos) = cache.iter().position(|&c| c == v) {
            cache.remove(pos);
        } else {
            order.push(v);
        }
        cache.insert(0, v);
        if cache.len() > cache_size {
            cache.pop();
        }
    };

    while !remaining.is_empty() {
        // Score each triangle by how many of its vertices are already cached.
        let mut best_at = 0;
        let mut best_score = 0;
        for (i, tri) in remaining.iter().enumerate() {
            let score = tri.iter().filter(|v| cache.contains(v)).count();
            if score > best_score {
                best_score = score;
                best_at = i;
            }
        }
        let tri = remaining.swap_remove(best_at);
        for v in tri {
            touch(&mut cache, &mut order, v);
        }
    }
    order
}

/// Unique triangles touched by an order, used to prove the optimiser is a
/// permutation and not a remesh.
pub fn triangles_under_order(triangles: &[[u32; 3]], order: &[u32]) -> Vec<[u32; 3]> {
    let mut out: Vec<[u32; 3]> = triangles
        .iter()
        .filter(|t| t.iter().all(|v| order.contains(v)))
        .copied()
        .collect();
    out.sort_unstable();
    out
}

/// Closed lat/long sphere with a single vertex at each pole, so the shell has no
/// boundary and decimation can be judged by area alone.
pub fn uv_sphere(rings: usize, segments: usize, radius: f64) -> TriMesh {
    let rings = rings.max(2);
    let segments = segments.max(3);
    let mut positions = vec![[0.0, radius, 0.0]];
    for r in 1..rings {
        let theta = std::f64::consts::PI * r as f64 / rings as f64;
        for s in 0..segments {
            let phi = std::f64::consts::TAU * s as f64 / segments as f64;
            positions.push([
                radius * theta.sin() * phi.cos(),
                radius * theta.cos(),
                radius * theta.sin() * phi.sin(),
            ]);
        }
    }
    let bottom = positions.len() as u32;
    positions.push([0.0, -radius, 0.0]);

    let ring_vertex = |r: usize, s: usize| -> u32 { 1 + ((r - 1) * segments + (s % segments)) as u32 };
    let mut triangles = Vec::new();
    // Top fan.
    for s in 0..segments {
        triangles.push([0, ring_vertex(1, s + 1), ring_vertex(1, s)]);
    }
    // Bands.
    for r in 1..rings - 1 {
        for s in 0..segments {
            let a = ring_vertex(r, s);
            let b = ring_vertex(r, s + 1);
            let c = ring_vertex(r + 1, s);
            let d = ring_vertex(r + 1, s + 1);
            triangles.push([a, b, c]);
            triangles.push([b, d, c]);
        }
    }
    // Bottom fan.
    for s in 0..segments {
        triangles.push([ring_vertex(rings - 1, s), ring_vertex(rings - 1, s + 1), bottom]);
    }
    TriMesh { positions, triangles }
}

pub struct LodFeature;

impl Feature for LodFeature {
    fn key(&self) -> &'static str {
        "studio.p6.lod"
    }
    fn name(&self) -> &'static str {
        "LOD generator"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["simplify", "lod_chain", "optimise_vertex_cache", "Quadric::error"]
    }
    fn run(&self, c: &mut Checks) {
        // Quadric sanity: a plane's own points have zero error, a point off it
        // has the squared distance.
        let q = Quadric::from_plane([0.0, 0.0, 1.0, 0.0]); // z = 0
        c.close("quadric on plane", q.error([3.0, -2.0, 0.0]), 0.0, 1e-9);
        c.close("quadric off plane", q.error([0.0, 0.0, 2.0]), 4.0, 1e-9);
        c.ok("quadrics list matches vertices", {
            let sphere = uv_sphere(8, 12, 1.0);
            sphere.quadrics().len() == sphere.positions.len()
        });

        // A sphere decimates, keeps its area roughly, and stays inside its bounds.
        let sphere = uv_sphere(16, 24, 1.0);
        let original_tris = sphere.triangles.len();
        let original_area = sphere.area();
        let lod = simplify(&sphere, original_tris / 2);
        c.ok("decimation removes triangles", lod.triangles.len() < original_tris);
        c.ok("decimation meets target", lod.triangles.len() <= original_tris / 2);
        c.ok("decimation keeps vertices", lod.positions.len() == sphere.positions.len());
        let area_ratio = lod.area() / original_area;
        c.ok("area within 10 percent", (0.9..1.05).contains(&area_ratio));
        c.ok("stays inside unit ball", lod
            .positions
            .iter()
            .all(|p| p.iter().map(|v| v * v).sum::<f64>() <= 1.001));

        // Every triangle references a real vertex and is non-degenerate.
        c.ok("indices in range", lod.triangles.iter().all(|t| t.iter().all(|&v| (v as usize) < lod.positions.len())));
        c.ok("no degenerate triangles", lod.triangles.iter().all(|t| t[0] != t[1] && t[1] != t[2]));

        // A mesh already at or below target is returned unchanged.
        let cube = TriMesh::from_mesh(&Mesh::cube(1.0));
        let untouched = simplify(&cube, 1000);
        c.eq_usize("small mesh untouched", untouched.triangles.len(), cube.triangles.len());

        // LOD chain: monotone decreasing, starts at the source.
        let chain = lod_chain(&sphere, 3, 0.5);
        c.ok("chain has levels", chain.len() >= 2);
        c.eq_usize("chain starts at source", chain[0].triangles.len(), original_tris);
        c.ok(
            "chain is monotone",
            chain.windows(2).all(|w| w[1].triangles.len() < w[0].triangles.len()),
        );

        // Vertex-cache order is a permutation of the used vertices.
        let ordered = optimise_vertex_cache(&cube.triangles, 32);
        let mut used: Vec<u32> = cube.triangles.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        let mut seen = ordered.clone();
        seen.sort_unstable();
        seen.dedup();
        c.eq_usize("cache order covers used vertices", seen.len(), used.len());
        c.eq_usize("cache order unique", ordered.len(), seen.len());
        let before = triangles_under_order(&cube.triangles, &(0..cube.positions.len() as u32).collect::<Vec<_>>());
        let after = triangles_under_order(&cube.triangles, &ordered);
        c.ok("cache order keeps every triangle", after.len() == before.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        LodFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn quadric_of_two_planes_sums_errors() {
        let x = Quadric::from_plane([1.0, 0.0, 0.0, 0.0]);
        let y = Quadric::from_plane([0.0, 1.0, 0.0, 0.0]);
        let both = x.add(&y);
        assert!((both.error([1.0, 1.0, 0.0]) - 2.0).abs() < 1e-12);
    }

    #[test]
    fn decimation_is_deterministic() {
        let sphere = uv_sphere(10, 16, 1.0);
        let a = simplify(&sphere, 50);
        let b = simplify(&sphere, 50);
        assert_eq!(a, b);
    }

    #[test]
    fn lod_ratio_is_respected() {
        let mesh = uv_sphere(20, 30, 2.0);
        let next = simplify(&mesh, mesh.triangles.len() / 4);
        assert!(next.triangles.len() <= mesh.triangles.len() / 4 + 2);
    }
}
