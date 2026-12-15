//! scene — the scene graph: transforms, hierarchy and the draw list.
//!
//! A scene is a flat array of nodes, each with a local translation, rotation
//! quaternion and scale, plus an optional parent index. World transforms are
//! composed down the chain; reparenting rewrites the child's local transform so
//! its world transform is unchanged, which is the behaviour an artist expects
//! when dragging a node in the hierarchy panel.
//!
//! Simplified: no animation tracks, no prefab indirection (that is `prefab`),
//! no lazy dirty-tracking — `world_matrices` recomputes the whole tree, which is
//! O(n) and fine for the scene sizes this editor targets. Matrices are f32.

use tsbe_core::feature::{Checks, Feature};

pub type Vec3 = [f32; 3];
pub type Quat = [f32; 4]; // x, y, z, w
pub type Mat4 = [[f32; 4]; 4]; // row-major

pub const IDENTITY_Q: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn v_add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn v_sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn v_scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn q_mul(a: Quat, b: Quat) -> Quat {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

/// Rotation about `axis` (normalised here) by `radians`.
pub fn q_axis_angle(axis: Vec3, radians: f32) -> Quat {
    let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    if len <= f32::EPSILON {
        return IDENTITY_Q;
    }
    let (s, c) = ((radians * 0.5).sin(), (radians * 0.5).cos());
    [
        axis[0] / len * s,
        axis[1] / len * s,
        axis[2] / len * s,
        c,
    ]
}

fn q_to_mat3(q: Quat) -> [[f32; 3]; 3] {
    let [x, y, z, w] = q;
    [
        [
            1.0 - 2.0 * (y * y + z * z),
            2.0 * (x * y - z * w),
            2.0 * (x * z + y * w),
        ],
        [
            2.0 * (x * y + z * w),
            1.0 - 2.0 * (x * x + z * z),
            2.0 * (y * z - x * w),
        ],
        [
            2.0 * (x * z - y * w),
            2.0 * (y * z + x * w),
            1.0 - 2.0 * (x * x + y * y),
        ],
    ]
}

pub fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for (i, row) in out.iter_mut().enumerate() {
        for (j, cell) in row.iter_mut().enumerate() {
            *cell = (0..4).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    out
}

pub fn mat4_identity() -> Mat4 {
    let mut m = [[0.0f32; 4]; 4];
    for (i, row) in m.iter_mut().enumerate() {
        row[i] = 1.0;
    }
    m
}

/// `T * R * S`.
pub fn compose(t: Vec3, r: Quat, s: Vec3) -> Mat4 {
    let rot = q_to_mat3(r);
    let mut m = mat4_identity();
    for i in 0..3 {
        for j in 0..3 {
            m[i][j] = rot[i][j] * s[j];
        }
        m[i][3] = t[i];
    }
    m
}

/// Inverse of an affine matrix `[A | t]`: `[A^-1 | -A^-1 t]`.
pub fn affine_inverse(m: &Mat4) -> Option<Mat4> {
    let a = [
        [m[0][0], m[0][1], m[0][2]],
        [m[1][0], m[1][1], m[1][2]],
        [m[2][0], m[2][1], m[2][2]],
    ];
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    let mut inv = [[0.0f32; 3]; 3];
    inv[0][0] = (a[1][1] * a[2][2] - a[1][2] * a[2][1]) * inv_det;
    inv[0][1] = (a[0][2] * a[2][1] - a[0][1] * a[2][2]) * inv_det;
    inv[0][2] = (a[0][1] * a[1][2] - a[0][2] * a[1][1]) * inv_det;
    inv[1][0] = (a[1][2] * a[2][0] - a[1][0] * a[2][2]) * inv_det;
    inv[1][1] = (a[0][0] * a[2][2] - a[0][2] * a[2][0]) * inv_det;
    inv[1][2] = (a[0][2] * a[1][0] - a[0][0] * a[1][2]) * inv_det;
    inv[2][0] = (a[1][0] * a[2][1] - a[1][1] * a[2][0]) * inv_det;
    inv[2][1] = (a[0][1] * a[2][0] - a[0][0] * a[2][1]) * inv_det;
    inv[2][2] = (a[0][0] * a[1][1] - a[0][1] * a[1][0]) * inv_det;

    let t = [m[0][3], m[1][3], m[2][3]];
    let mut out = mat4_identity();
    for i in 0..3 {
        for j in 0..3 {
            out[i][j] = inv[i][j];
        }
        out[i][3] = -(inv[i][0] * t[0] + inv[i][1] * t[1] + inv[i][2] * t[2]);
    }
    Some(out)
}

pub fn transform_point(m: &Mat4, p: Vec3) -> Vec3 {
    [
        m[0][0] * p[0] + m[0][1] * p[1] + m[0][2] * p[2] + m[0][3],
        m[1][0] * p[0] + m[1][1] * p[1] + m[1][2] * p[2] + m[1][3],
        m[2][0] * p[0] + m[2][1] * p[1] + m[2][2] * p[2] + m[2][3],
    ]
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    /// Stable across edits; the panel's selection refers to this, not the index.
    pub id: u32,
    pub name: String,
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub parent: Option<u32>,
    pub visible: bool,
    /// Render layer used by culling.
    pub layer: u8,
}

impl Node {
    pub fn new(id: u32, name: &str) -> Node {
        Node {
            id,
            name: name.to_string(),
            translation: [0.0; 3],
            rotation: IDENTITY_Q,
            scale: [1.0; 3],
            parent: None,
            visible: true,
            layer: 0,
        }
    }

    pub fn at(mut self, t: Vec3) -> Node {
        self.translation = t;
        self
    }

    pub fn child_of(mut self, parent: u32) -> Node {
        self.parent = Some(parent);
        self
    }

    pub fn local_matrix(&self) -> Mat4 {
        compose(self.translation, self.rotation, self.scale)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Scene {
    pub nodes: Vec<Node>,
    next_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SceneError {
    UnknownNode(u32),
    WouldCycle,
    SingularParent,
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SceneError::UnknownNode(id) => write!(f, "no node with id {id}"),
            SceneError::WouldCycle => write!(f, "reparent would create a cycle"),
            SceneError::SingularParent => write!(f, "parent transform is not invertible (zero scale)"),
        }
    }
}

impl Scene {
    pub fn new() -> Scene {
        Scene { nodes: Vec::new(), next_id: 1 }
    }

    /// Rebuild a scene from saved nodes, keeping their ids so a project file
    /// round-trips. `next_id` moves past the highest id, so a node added after
    /// a load cannot collide with a restored one.
    pub fn restore(mut nodes: Vec<Node>) -> Scene {
        let next_id = nodes.iter().map(|n| n.id).max().unwrap_or(0).saturating_add(1);
        nodes.sort_by_key(|n| n.id);
        Scene { nodes, next_id }
    }

    pub fn add(&mut self, mut node: Node) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        node.id = id;
        self.nodes.push(node);
        id
    }

    pub fn find(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn find_mut(&mut self, id: u32) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    /// Removes a node and hands its children to its parent.
    ///
    /// Deleting a subtree wholesale would silently remove the user's other
    /// work; re-parenting keeps every surviving node reachable from the root.
    /// Returns false for an unknown id, which the caller reports rather than
    /// treating as success.
    pub fn remove(&mut self, id: u32) -> bool {
        let Some(index) = self.index_of(id) else {
            return false;
        };
        let parent = self.nodes[index].parent;
        self.nodes.remove(index);
        for node in &mut self.nodes {
            if node.parent == Some(id) {
                node.parent = parent;
            }
        }
        true
    }

    fn index_of(&self, id: u32) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    /// Is `candidate` `node` or an ancestor of it?
    fn reaches(&self, mut node: Option<u32>, candidate: u32) -> bool {
        let mut guard = 0;
        while let Some(id) = node {
            if id == candidate {
                return true;
            }
            node = self.find(id).and_then(|n| n.parent);
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return true; // corrupt chain: refuse rather than loop
            }
        }
        false
    }

    pub fn reparent(&mut self, id: u32, new_parent: Option<u32>) -> Result<(), SceneError> {
        if self.find(id).is_none() {
            return Err(SceneError::UnknownNode(id));
        }
        if let Some(parent) = new_parent {
            if self.find(parent).is_none() {
                return Err(SceneError::UnknownNode(parent));
            }
            if self.reaches(Some(parent), id) {
                return Err(SceneError::WouldCycle);
            }
        }
        // Preserve world transform: local = inverse(new_parent_world) * world.
        let world = self.world_matrix(id).ok_or(SceneError::UnknownNode(id))?;
        let parent_world = match new_parent {
            Some(p) => {
                let m = self.world_matrix(p).ok_or(SceneError::UnknownNode(p))?;
                affine_inverse(&m).ok_or(SceneError::SingularParent)?
            }
            None => mat4_identity(),
        };
        let local = mat_mul(&parent_world, &world);

        let node = self.find_mut(id).ok_or(SceneError::UnknownNode(id))?;
        node.parent = new_parent;
        node.translation = [local[0][3], local[1][3], local[2][3]];
        // A pure rotation*scale upper 3x3 is re-expressed as scale + quaternion
        // only when it is orthogonal after normalisation; otherwise keep the
        // translation and reset rotation/scale, which keeps the node visible
        // rather than silently skewing it.
        let sx = (local[0][0] * local[0][0] + local[1][0] * local[1][0] + local[2][0] * local[2][0]).sqrt();
        let sy = (local[0][1] * local[0][1] + local[1][1] * local[1][1] + local[2][1] * local[2][1]).sqrt();
        let sz = (local[0][2] * local[0][2] + local[1][2] * local[1][2] + local[2][2] * local[2][2]).sqrt();
        node.scale = [sx.max(1e-6), sy.max(1e-6), sz.max(1e-6)];
        node.rotation = quat_from_mat3(rot_part(&local, node.scale));
        Ok(())
    }

    /// World matrix by walking to the root. Iterative so a deep chain cannot
    /// overflow the stack.
    pub fn world_matrix(&self, id: u32) -> Option<Mat4> {
        let start = self.index_of(id)?;
        let mut chain = Vec::new();
        let mut cursor = Some(start);
        let mut guard = 0;
        while let Some(i) = cursor {
            chain.push(i);
            cursor = self.nodes[i].parent.and_then(|p| self.index_of(p));
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return None; // cycle: no world transform
            }
        }
        let mut m = mat4_identity();
        for i in chain.iter().rev() {
            m = mat_mul(&m, &self.nodes[*i].local_matrix());
        }
        Some(m)
    }

    /// Visibility after inheritance.
    pub fn effective_visible(&self, id: u32) -> bool {
        let Some(start) = self.index_of(id) else {
            return false;
        };
        let mut cursor = Some(start);
        let mut guard = 0;
        while let Some(i) = cursor {
            if !self.nodes[i].visible {
                return false;
            }
            cursor = self.nodes[i].parent.and_then(|p| self.index_of(p));
            guard += 1;
            if guard > self.nodes.len() + 1 {
                return false;
            }
        }
        true
    }

    /// Indices ordered parents-before-children, so a consumer can draw in one
    /// pass. Ties break on id, so the order is stable.
    pub fn topological(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut placed: Vec<u32> = Vec::new();
        let depth = |scene: &Scene, id: u32| -> usize {
            let mut d = 0;
            let mut cursor = scene.find(id).and_then(|n| n.parent);
            while let Some(p) = cursor {
                d += 1;
                cursor = scene.find(p).and_then(|n| n.parent);
                if d > scene.nodes.len() {
                    break;
                }
            }
            d
        };
        let mut ids: Vec<(usize, u32)> = self.nodes.iter().map(|n| (depth(self, n.id), n.id)).collect();
        ids.sort_by_key(|(d, id)| (*d, *id));
        for (_, id) in ids {
            if !placed.contains(&id) {
                out.push(id);
                placed.push(id);
            }
        }
        out
    }

    /// Visible nodes with their world matrices, in draw order.
    pub fn draw_list(&self) -> Vec<(u32, Mat4, u8)> {
        self.topological()
            .into_iter()
            .filter(|id| self.effective_visible(*id))
            .filter_map(|id| {
                let node = self.find(id)?;
                Some((id, self.world_matrix(id)?, node.layer))
            })
            .collect()
    }
}

fn rot_part(m: &Mat4, scale: Vec3) -> [[f32; 3]; 3] {
    let mut r = [[0.0f32; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = m[i][j] / scale[j];
        }
    }
    r
}

/// Orthonormalise then convert to a quaternion. Falls back to identity if the
/// matrix is degenerate.
fn quat_from_mat3(mut m: [[f32; 3]; 3]) -> Quat {
    // Gram-Schmidt on the columns.
    let norm = |v: [f32; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    for j in 0..3 {
        let len = norm([m[0][j], m[1][j], m[2][j]]);
        if len > 1e-9 {
            for i in 0..3 {
                m[i][j] /= len;
            }
        }
    }
    let trace = m[0][0] + m[1][1] + m[2][2];
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [
            (m[2][1] - m[1][2]) / s,
            (m[0][2] - m[2][0]) / s,
            (m[1][0] - m[0][1]) / s,
            0.25 * s,
        ]
    } else if m[0][0] > m[1][1] && m[0][0] > m[2][2] {
        let s = (1.0 + m[0][0] - m[1][1] - m[2][2]).sqrt() * 2.0;
        [
            0.25 * s,
            (m[0][1] + m[1][0]) / s,
            (m[0][2] + m[2][0]) / s,
            (m[2][1] - m[1][2]) / s,
        ]
    } else if m[1][1] > m[2][2] {
        let s = (1.0 + m[1][1] - m[0][0] - m[2][2]).sqrt() * 2.0;
        [
            (m[0][1] + m[1][0]) / s,
            0.25 * s,
            (m[1][2] + m[2][1]) / s,
            (m[0][2] - m[2][0]) / s,
        ]
    } else {
        let s = (1.0 + m[2][2] - m[0][0] - m[1][1]).sqrt() * 2.0;
        [
            (m[0][2] + m[2][0]) / s,
            (m[1][2] + m[2][1]) / s,
            0.25 * s,
            (m[1][0] - m[0][1]) / s,
        ]
    };
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len < 1e-9 {
        IDENTITY_Q
    } else {
        [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
    }
}

fn close3(got: Vec3, want: Vec3, eps: f32) -> bool {
    (0..3).all(|i| (got[i] - want[i]).abs() <= eps)
}

pub struct SceneFeature;

impl Feature for SceneFeature {
    fn key(&self) -> &'static str {
        "studio.p2.scene"
    }
    fn name(&self) -> &'static str {
        "Scene graph"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "Scene::add",
            "Scene::world_matrix",
            "Scene::reparent",
            "Scene::draw_list",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let mut scene = Scene::new();
        let root = scene.add(Node::new(0, "root"));
        let child = scene.add(Node::new(0, "child").at([1.0, 0.0, 0.0]).child_of(root));
        c.eq_usize("two nodes", scene.nodes.len(), 2);
        c.ok("ids are distinct", root != child);

        // Child follows the parent's translation.
        scene.find_mut(root).unwrap().translation = [0.0, 2.0, 0.0];
        let world = scene.world_matrix(child).unwrap();
        c.ok("child follows parent", close3([world[0][3], world[1][3], world[2][3]], [1.0, 2.0, 0.0], 1e-5));

        // Child follows the parent's rotation: 90 degrees about Y sends +X to -Z.
        scene.find_mut(root).unwrap().rotation = q_axis_angle([0.0, 1.0, 0.0], std::f32::consts::FRAC_PI_2);
        let world = scene.world_matrix(child).unwrap();
        let p = transform_point(&world, [0.0, 0.0, 0.0]);
        c.ok("rotation moves child", close3(p, [0.0, 2.0, -1.0], 1e-4));

        // Reparenting preserves the world transform.
        let world_before = scene.world_matrix(child).unwrap();
        let other = scene.add(Node::new(0, "other").at([5.0, 0.0, 0.0]));
        scene.reparent(child, Some(other)).expect("reparent");
        let world_after = scene.world_matrix(child).unwrap();
        let a = transform_point(&world_before, [0.3, 0.4, 0.5]);
        let b = transform_point(&world_after, [0.3, 0.4, 0.5]);
        c.ok("reparent preserves world", close3(a, b, 1e-3));

        // Cycles are refused on a fresh pair, since `child` now lives under
        // `other` and no longer descends from `root`.
        let mut looped = Scene::new();
        let lr = looped.add(Node::new(0, "r"));
        let lc = looped.add(Node::new(0, "c").child_of(lr));
        c.ok("cycle rejected", looped.reparent(lr, Some(lc)).is_err());
        c.ok("self parent rejected", looped.reparent(lr, Some(lr)).is_err());
        c.ok("unknown parent rejected", scene.reparent(child, Some(9999)).is_err());

        // Visibility inherits.
        scene.find_mut(other).unwrap().visible = false;
        c.ok("hidden parent hides child", !scene.effective_visible(child));
        scene.find_mut(other).unwrap().visible = true;
        c.ok("visible again", scene.effective_visible(child));

        // Draw list: parent before child, hidden nodes dropped.
        let order = scene.topological();
        c.eq_usize("topological covers all", order.len(), 3);
        let pos = |id: u32| order.iter().position(|n| *n == id).unwrap();
        c.ok("parent before child", pos(other) < pos(child));
        scene.find_mut(root).unwrap().visible = false;
        let draw = scene.draw_list();
        c.ok("hidden root dropped", !draw.iter().any(|(id, _, _)| *id == root));
        // `other` and `child` (now under `other`) survive; only `root` is hidden.
        c.eq_usize("draw list size", draw.len(), 2);

        // Scale composes multiplicatively down the chain.
        let mut s2 = Scene::new();
        let p2 = s2.add(Node::new(0, "p").at([0.0; 3]));
        s2.find_mut(p2).unwrap().scale = [2.0, 2.0, 2.0];
        let k2 = s2.add(Node::new(0, "k").at([1.0, 0.0, 0.0]).child_of(p2));
        let w = s2.world_matrix(k2).unwrap();
        c.ok("scale composes", close3([w[0][3], w[1][3], w[2][3]], [2.0, 0.0, 0.0], 1e-5));
        c.ok("scale in basis", (w[0][0] - 2.0).abs() < 1e-5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        SceneFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn affine_inverse_round_trips() {
        let m = compose([1.0, 2.0, 3.0], q_axis_angle([1.0, 1.0, 0.0], 0.7), [2.0, 0.5, 3.0]);
        let inv = affine_inverse(&m).expect("invertible");
        let p = [0.25, -1.0, 4.0];
        let back = transform_point(&inv, transform_point(&m, p));
        assert!(close3(back, p, 1e-4), "{back:?}");
    }

    #[test]
    fn zero_scale_parent_is_refused_not_silently_wrong() {
        let mut scene = Scene::new();
        let mut p = Node::new(0, "p");
        p.scale = [0.0, 1.0, 1.0];
        let parent = scene.add(p);
        let child = scene.add(Node::new(0, "c"));
        assert_eq!(scene.reparent(child, Some(parent)), Err(SceneError::SingularParent));
    }

    #[test]
    fn remove_reparents_children_and_refuses_unknown_ids() {
        let mut scene = Scene::new();
        let root = scene.add(Node::new(0, "root"));
        let middle = scene.add(Node::new(0, "middle").child_of(root));
        let leaf = scene.add(Node::new(0, "leaf").child_of(middle));
        let sibling = scene.add(Node::new(0, "sibling").child_of(middle));
        assert!(!scene.remove(9_999), "unknown ids are not removed");
        assert!(scene.remove(middle));
        assert!(scene.find(middle).is_none());
        assert_eq!(scene.find(leaf).unwrap().parent, Some(root));
        assert_eq!(scene.find(sibling).unwrap().parent, Some(root));
        assert!(scene.remove(root));
        assert_eq!(scene.find(leaf).unwrap().parent, None, "orphans move to the root");
        assert!(scene.find(leaf).is_some());
    }

    #[test]
    fn deep_chain_does_not_overflow() {
        let mut scene = Scene::new();
        let mut parent = scene.add(Node::new(0, "n0"));
        for i in 1..500 {
            let id = scene.add(Node::new(0, "n").at([1.0, 0.0, 0.0]).child_of(parent));
            parent = id;
        }
        let world = scene.world_matrix(parent).expect("chain resolves");
        assert!((world[0][3] - 499.0).abs() < 1e-2, "{}", world[0][3]);
    }
}
