//! Nanite-style virtual geometry: meshlet clusters and a cut through a cluster DAG.
//!
//! Real here: triangles are partitioned into fixed-limit meshlets, each cluster gets
//! a bounding sphere enclosing its source triangles, parents are built bottom-up with
//! increasing geometric error, and a cut walks the DAG from the root, stopping at the
//! first cluster whose projected error is inside the pixel threshold. A cut therefore
//! never contains a cluster and its ancestor.
//!
//! Simplified: meshlets are filled in mesh triangle order rather than by a
//! mesh-optimising partitioner, so clusters can straddle a seam and share vertices
//! with neighbours. A parent aggregates its children's bounds and errors; it is not
//! a re-triangulated lower-detail mesh. Screen-space error assumes one view distance
//! for the whole selection and a linear perspective projection: no frustum,
//! occlusion or backface term. Those are the pieces a real runtime measures per
//! view, and this file says so instead of implying precision it lacks.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

/// Vertices a single cluster may reference.
pub const MAX_CLUSTER_VERTS: usize = 64;
/// Triangles a single cluster may contain.
pub const MAX_CLUSTER_TRIS: usize = 64;

/// An indexed triangle mesh, in the layout the builder consumes.
#[derive(Clone, Debug, Default)]
pub struct Mesh {
    pub positions: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
}

impl Mesh {
    /// A flat grid of quads split into triangles. Deterministic stand-in for a
    /// scanned mesh in tests and in the feature check.
    pub fn grid(cols: usize, rows: usize, spacing: f64) -> Mesh {
        let mut positions = Vec::new();
        for z in 0..=rows {
            for x in 0..=cols {
                positions.push(Vec3::new(x as f64 * spacing, 0.0, z as f64 * spacing));
            }
        }
        let stride = cols + 1;
        let mut triangles = Vec::new();
        for z in 0..rows {
            for x in 0..cols {
                let a = (z * stride + x) as u32;
                let b = (z * stride + x + 1) as u32;
                let c = ((z + 1) * stride + x) as u32;
                let d = ((z + 1) * stride + x + 1) as u32;
                triangles.push([a, c, b]);
                triangles.push([b, c, d]);
            }
        }
        Mesh { positions, triangles }
    }
}

/// One meshlet: a local vertex list plus triangles indexing that list.
/// `source_triangles` records the original triangle indices the meshlet covers,
/// which lets the tests prove a partition rather than trust it.
#[derive(Clone, Debug, Default)]
pub struct Meshlet {
    pub vertices: Vec<Vec3>,
    pub triangles: Vec<[u32; 3]>,
    pub source_triangles: Vec<usize>,
    pub center: Vec3,
    pub radius: f64,
}

/// Split a mesh into meshlets capped by vertex and triangle count.
/// The greedy fill is deterministic and keeps each triangle in exactly one meshlet.
pub fn build_meshlets(mesh: &Mesh) -> Vec<Meshlet> {
    let mut out = Vec::new();
    let mut current = Meshlet::default();
    let mut local: Vec<u32> = Vec::new();

    for (tri_index, tri) in mesh.triangles.iter().enumerate() {
        let added = tri.iter().filter(|&&i| !local.contains(&i)).count();
        let full = current.triangles.len() + 1 > MAX_CLUSTER_TRIS
            || local.len() + added > MAX_CLUSTER_VERTS;
        if !current.triangles.is_empty() && full {
            finalize_meshlet(&mut current);
            out.push(std::mem::take(&mut current));
            local.clear();
        }

        let mut remapped = [0u32; 3];
        for (slot, &index) in tri.iter().enumerate() {
            let at = match local.iter().position(|&v| v == index) {
                Some(at) => at,
                None => {
                    local.push(index);
                    current.vertices.push(mesh.positions[index as usize]);
                    local.len() - 1
                }
            };
            remapped[slot] = at as u32;
        }
        current.triangles.push(remapped);
        current.source_triangles.push(tri_index);
    }

    if !current.triangles.is_empty() {
        finalize_meshlet(&mut current);
        out.push(current);
    }
    out
}
fn finalize_meshlet(meshlet: &mut Meshlet) {
    let count = meshlet.vertices.len().max(1) as f64;
    let center = meshlet
        .vertices
        .iter()
        .fold(Vec3::ZERO, |a, b| a.add(*b))
        .scale(1.0 / count);
    let radius = meshlet
        .vertices
        .iter()
        .map(|v| v.sub(center).length())
        .fold(0.0, f64::max);
    meshlet.center = center;
    meshlet.radius = radius;
}

/// One node of the cluster DAG.
#[derive(Clone, Debug)]
pub struct Cluster {
    pub id: usize,
    /// 0 is the finest level that directly holds triangles.
    pub level: u32,
    /// Meshlet index for a leaf; `None` for an interior node.
    pub meshlet: Option<usize>,
    pub center: Vec3,
    pub radius: f64,
    /// Geometric error in object units; 0 at leaves, larger up the tree.
    pub error: f64,
    pub children: Vec<usize>,
    pub parents: Vec<usize>,
}

/// An edge from child to parent with the error the parent introduces.
#[derive(Clone, Copy, Debug)]
pub struct ClusterEdge {
    pub child: usize,
    pub parent: usize,
    pub error: f64,
}

/// The complete cluster hierarchy.
#[derive(Clone, Debug, Default)]
pub struct ClusterDag {
    pub clusters: Vec<Cluster>,
    pub edges: Vec<ClusterEdge>,
    pub roots: Vec<usize>,
    pub leaf_count: usize,
}

impl ClusterDag {
    /// Build leaves from meshlets, then pair adjacent nodes until one root remains.
    /// Pairing is stable (id order), so the hierarchy is reproducible.
    pub fn build(meshlets: &[Meshlet]) -> ClusterDag {
        let mut clusters: Vec<Cluster> = meshlets
            .iter()
            .enumerate()
            .map(|(i, m)| Cluster {
                id: i,
                level: 0,
                meshlet: Some(i),
                center: m.center,
                radius: m.radius,
                error: 0.0,
                children: Vec::new(),
                parents: Vec::new(),
            })
            .collect();
        let leaf_count = clusters.len();
        let mut level_nodes: Vec<usize> = (0..leaf_count).collect();
        let mut edges = Vec::new();
        let mut level = 0u32;

        while level_nodes.len() > 1 {
            level += 1;
            let mut next = Vec::new();
            let mut i = 0;
            while i < level_nodes.len() {
                let end = (i + 2).min(level_nodes.len());
                let group = &level_nodes[i..end];
                if group.len() == 1 {
                    next.push(group[0]);
                    i = end;
                    continue;
                }

                let id = clusters.len();
                let mut center = Vec3::ZERO;
                for &child in group {
                    center = center.add(clusters[child].center);
                }
                center = center.scale(1.0 / group.len() as f64);
                let mut radius: f64 = 0.0;
                let mut error: f64 = 0.0;
                for &child in group {
                    let separation = clusters[child].center.sub(center).length();
                    radius = radius.max(separation + clusters[child].radius);
                    error = error.max(clusters[child].error + separation + 1.0e-4);
                }

                clusters.push(Cluster {
                    id,
                    level,
                    meshlet: None,
                    center,
                    radius,
                    error,
                    children: group.to_vec(),
                    parents: Vec::new(),
                });
                for &child in group {
                    clusters[child].parents.push(id);
                    edges.push(ClusterEdge { child, parent: id, error });
                }
                next.push(id);
                i = end;
            }
            level_nodes = next;
        }
        let roots = level_nodes;
        ClusterDag { clusters, edges, roots, leaf_count }
    }

    /// Leaves that directly hold triangles.
    pub fn leaves(&self) -> impl Iterator<Item = &Cluster> {
        self.clusters.iter().filter(|c| c.meshlet.is_some())
    }

    /// Projected error in pixels for a cluster at a view distance.
    pub fn projected_error(&self, id: usize, distance: f64, projection_scale: f64) -> f64 {
        self.clusters[id].error * projection_scale / distance.max(1.0e-6)
    }

    /// Pick a cut: start at each root and stop descending once a cluster's
    /// projected error is at or below `threshold_pixels`.
    pub fn select_cut(&self, threshold_pixels: f64, distance: f64, projection_scale: f64) -> Vec<usize> {
        let threshold = threshold_pixels.max(0.0);
        let mut cut = Vec::new();
        let mut stack: Vec<usize> = self.roots.clone();
        while let Some(id) = stack.pop() {
            let cluster = &self.clusters[id];
            if cluster.children.is_empty()
                || self.projected_error(id, distance, projection_scale) <= threshold
            {
                cut.push(id);
            } else {
                stack.extend(cluster.children.iter().copied());
            }
        }
        cut.sort_unstable();
        cut
    }

    /// True when `ancestor` is above `node` in the tree.
    pub fn is_ancestor(&self, ancestor: usize, node: usize) -> bool {
        let mut cursor = node;
        while let Some(&parent) = self.clusters[cursor].parents.first() {
            if parent == ancestor {
                return true;
            }
            cursor = parent;
        }
        false
    }

    /// A cut is valid when no selected cluster contains another selected cluster.
    pub fn is_antichain(&self, cut: &[usize]) -> bool {
        for (i, &a) in cut.iter().enumerate() {
            for &b in &cut[i + 1..] {
                if a == b || self.is_ancestor(a, b) || self.is_ancestor(b, a) { return false; }
            }
        }
        true
    }

    /// Every leaf triangle index, sorted. Used to prove the partition.
    pub fn covered_triangles(&self, meshlets: &[Meshlet]) -> Vec<usize> {
        let mut all: Vec<usize> = self
            .leaves()
            .flat_map(|c| meshlets[c.meshlet.unwrap()].source_triangles.iter().copied())
            .collect();
        all.sort_unstable();
        all
    }
}

pub struct VirtualGeoFeature;

impl Feature for VirtualGeoFeature {
    fn key(&self) -> &'static str { "studio.p3.virtualgeo" }
    fn name(&self) -> &'static str { "Virtual geometry (cluster LOD)" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["build_meshlets", "ClusterDag::build", "ClusterDag::select_cut", "ClusterDag::projected_error"]
    }
    fn run(&self, c: &mut Checks) {
        let mesh = Mesh::grid(20, 20, 1.0);
        c.eq_usize("grid triangle count", mesh.triangles.len(), 800);
        let meshlets = build_meshlets(&mesh);
        c.ok("meshlets produced", !meshlets.is_empty());
        c.ok(
            "meshlet triangle limit",
            meshlets.iter().all(|m| m.triangles.len() <= MAX_CLUSTER_TRIS),
        );
        c.ok(
            "meshlet vertex limit",
            meshlets.iter().all(|m| m.vertices.len() <= MAX_CLUSTER_VERTS),
        );

        let dag = ClusterDag::build(&meshlets);
        c.ok("dag has leaves", dag.leaves().count() == meshlets.len());
        c.ok("dag has root", !dag.roots.is_empty());

        let mut covered = dag.covered_triangles(&meshlets);
        let total = covered.len();
        covered.dedup();
        c.eq_usize("all triangles covered once", total, mesh.triangles.len());
        c.eq_usize("no duplicate coverage", covered.len(), total);
        c.ok("edges link every non-root", dag.edges.len() + dag.roots.len() == dag.clusters.len());

        let enclosed = meshlets.iter().enumerate().all(|(index, m)| {
            let leaf = dag.clusters.iter().find(|c| c.meshlet == Some(index)).unwrap();
            m.vertices
                .iter()
                .all(|v| v.sub(leaf.center).length() <= leaf.radius + 1.0e-6)
        });
        c.ok("bounds enclose leaves", enclosed);
        c.ok(
            "errors increase up the tree",
            dag.clusters.iter().all(|cluster| {
                cluster.parents.iter().all(|&p| dag.clusters[p].error > cluster.error)
            }),
        );

        let fine = dag.select_cut(0.0, 10.0, 400.0);
        let coarse = dag.select_cut(1.0e9, 10.0, 400.0);
        c.eq_usize("zero threshold selects leaves", fine.len(), meshlets.len());
        c.eq_usize("huge threshold selects root", coarse.len(), dag.roots.len());
        c.ok("cut non-empty", !fine.is_empty());
        c.ok("cut is antichain", dag.is_antichain(&fine));
        c.ok("coarse cut is antichain", dag.is_antichain(&coarse));
        c.ok("looser threshold selects fewer", coarse.len() < fine.len());
        c.ok(
            "farther view projects smaller error",
            dag.projected_error(dag.roots[0], 100.0, 400.0)
                < dag.projected_error(dag.roots[0], 10.0, 400.0),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn demo() -> (Mesh, Vec<Meshlet>, ClusterDag) {
        let mesh = Mesh::grid(12, 12, 1.0);
        let meshlets = build_meshlets(&mesh);
        let dag = ClusterDag::build(&meshlets);
        (mesh, meshlets, dag)
    }

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        VirtualGeoFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn every_triangle_is_in_exactly_one_leaf() {
        let (mesh, meshlets, dag) = demo();
        let mut covered = dag.covered_triangles(&meshlets);
        let before = covered.len();
        covered.sort_unstable();
        covered.dedup();
        assert_eq!(covered.len(), before);
        assert_eq!(covered.len(), mesh.triangles.len());
        assert_eq!(covered.last().copied(), Some(mesh.triangles.len() - 1));
    }

    #[test]
    fn meshlet_limits_and_bounds_hold() {
        let (_mesh, meshlets, dag) = demo();
        assert!(meshlets.iter().all(|m| m.vertices.len() <= MAX_CLUSTER_VERTS));
        assert!(meshlets.iter().all(|m| m.triangles.len() <= MAX_CLUSTER_TRIS));
        for (index, m) in meshlets.iter().enumerate() {
            let leaf = dag.clusters.iter().find(|c| c.meshlet == Some(index)).unwrap();
            for v in &m.vertices {
                assert!(v.sub(leaf.center).length() <= leaf.radius + 1.0e-9);
            }
        }
    }

    #[test]
    fn cut_is_antichain_and_tightens_with_threshold() {
        let (_mesh, meshlets, dag) = demo();
        let fine = dag.select_cut(0.0, 8.0, 300.0);
        let coarse = dag.select_cut(1.0e9, 8.0, 300.0);
        assert_eq!(fine.len(), meshlets.len());
        assert_eq!(coarse.len(), dag.roots.len());
        assert!(dag.is_antichain(&fine));
        assert!(dag.is_antichain(&coarse));
        assert!(coarse.len() < fine.len());
        for &a in &fine {
            for &b in &fine {
                if a != b {
                    assert!(!dag.is_ancestor(a, b));
                }
            }
        }
    }
}
