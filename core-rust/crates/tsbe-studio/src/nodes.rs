//! nodes — a typed geometry-node graph.
//!
//! Nodes exchange one geometry value over typed sockets (`Float`, `Vec3`,
//! `Geometry`). Evaluation is topological with a three-colour DFS, so cycles are
//! reported rather than recursing. Randomness is a seeded xorshift64, making
//! scatter and attributes reproducible.
//!
//! Simplified: one geometry socket per node (Merge accepts several edges), no
//! sub-graph instancing, no vector attributes and no rotation in transforms.

use std::collections::{BTreeMap, BTreeSet};

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 { pub x: f32, pub y: f32, pub z: f32 }

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self { Vec3 { x, y, z } }
    pub fn dot(self, o: Vec3) -> f32 { self.x * o.x + self.y * o.y + self.z * o.z }
    pub fn length(self) -> f32 { self.dot(self).sqrt() }
    pub fn distance(self, o: Vec3) -> f32 { (self - o).length() }
}

impl std::ops::Add for Vec3 {
    type Output = Vec3;
    fn add(self, r: Vec3) -> Vec3 { Vec3::new(self.x + r.x, self.y + r.y, self.z + r.z) }
}
impl std::ops::Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, r: Vec3) -> Vec3 { Vec3::new(self.x - r.x, self.y - r.y, self.z - r.z) }
}
impl std::ops::Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, r: f32) -> Vec3 { Vec3::new(self.x * r, self.y * r, self.z * r) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform { pub translation: Vec3, pub scale: Vec3 }

impl Transform {
    pub fn identity() -> Self { Transform { translation: Vec3::new(0.0, 0.0, 0.0), scale: Vec3::new(1.0, 1.0, 1.0) } }

    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        Vec3::new(p.x * self.scale.x, p.y * self.scale.y, p.z * self.scale.z) + self.translation
    }

    pub fn compose(&self, child: &Transform) -> Transform {
        let offset = Vec3::new(
            child.translation.x * self.scale.x,
            child.translation.y * self.scale.y,
            child.translation.z * self.scale.z,
        );
        Transform {
            translation: self.translation + offset,
            scale: Vec3::new(child.scale.x * self.scale.x, child.scale.y * self.scale.y, child.scale.z * self.scale.z),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub positions: Vec<Vec3>, pub faces: Vec<[usize; 3]>,
    pub transforms: Vec<Transform>, pub attributes: BTreeMap<String, Vec<f32>>,
}

impl Geometry {
    pub fn points(points: &[Vec3]) -> Self {
        Geometry { positions: points.to_vec(), faces: Vec::new(),
            transforms: vec![Transform::identity(); points.len()], attributes: BTreeMap::new() }
    }

    /// A quad on the XZ plane: two triangles, useful as a scatter source.
    pub fn quad(size: f32) -> Self {
        let mut g = Geometry::points(&[Vec3::new(-size, 0.0, -size), Vec3::new(size, 0.0, -size),
            Vec3::new(size, 0.0, size), Vec3::new(-size, 0.0, size)]);
        g.faces = vec![[0, 1, 2], [0, 2, 3]];
        g
    }
}

/// Appends `src`, offsetting faces and padding attributes to one per point.
pub fn append(dst: &mut Geometry, src: &Geometry) {
    let offset = dst.positions.len();
    dst.positions.extend_from_slice(&src.positions);
    dst.transforms.extend_from_slice(&src.transforms);
    dst.faces.extend(src.faces.iter().map(|f| [f[0] + offset, f[1] + offset, f[2] + offset]));
    let new_len = dst.positions.len();
    let keys: BTreeSet<String> = dst.attributes.keys().chain(src.attributes.keys()).cloned().collect();
    for key in keys {
        let values = dst.attributes.entry(key.clone()).or_default();
        values.resize(offset, 0.0);
        let src_values = src.attributes.get(&key);
        values.extend((0..src.positions.len()).map(|i| src_values.and_then(|v| v.get(i)).copied().unwrap_or(0.0)));
        values.resize(new_len, 0.0);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SocketType { Float, Vec3, Geometry }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Socket { pub name: &'static str, pub ty: SocketType }

pub fn accepts(source: SocketType, target: SocketType) -> bool { source == target }

#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self { Rng(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed }) }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13; x ^= x >> 7; x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn next_f32(&mut self) -> f32 { ((self.next_u64() >> 40) as f32) / ((1u64 << 24) as f32) }

    /// Uniform in [-1, 1).
    pub fn next_signed(&mut self) -> f32 { self.next_f32() * 2.0 - 1.0 }
}

#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Input, Transform { translation: Vec3, scale: Vec3 },
    Scatter { count: usize, seed: u64, jitter: f32 }, Instance { count: usize }, Merge,
    Random { name: String, seed: u64, min: f32, max: f32 },
}

impl NodeKind {
    pub fn inputs(&self) -> Vec<Socket> {
        if matches!(self, NodeKind::Input) { Vec::new() }
        else { vec![Socket { name: "geometry", ty: SocketType::Geometry }] }
    }

    pub fn output(&self) -> Socket { Socket { name: "out", ty: SocketType::Geometry } }

    pub fn params(&self) -> Vec<Socket> {
        let s = |name, ty| Socket { name, ty };
        match self {
            NodeKind::Transform { .. } => vec![s("translation", SocketType::Vec3), s("scale", SocketType::Vec3)],
            NodeKind::Scatter { .. } => vec![s("count", SocketType::Float), s("seed", SocketType::Float), s("jitter", SocketType::Float)],
            NodeKind::Instance { .. } => vec![s("count", SocketType::Float)],
            NodeKind::Random { .. } => vec![s("min", SocketType::Float), s("max", SocketType::Float)],
            _ => Vec::new(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub kind: NodeKind,
    /// Base geometry for an Input node.
    pub source: Option<Geometry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub to: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GraphError { Cycle(Vec<usize>), MissingInput(usize), BadGeometry(usize), BadIndex(usize) }

#[derive(Clone, Debug, Default)]
pub struct Graph { pub nodes: Vec<Node>, pub edges: Vec<Edge> }

impl Graph {
    pub fn add(&mut self, name: &str, kind: NodeKind, source: Option<Geometry>) -> usize {
        self.nodes.push(Node { name: name.to_string(), kind, source }); self.nodes.len() - 1
    }
    pub fn connect(&mut self, from: usize, to: usize) { self.edges.push(Edge { from, to }); }

    fn inbound(&self, i: usize) -> Vec<usize> {
        let mut v: Vec<usize> = self.edges.iter().filter(|e| e.to == i).map(|e| e.from).collect();
        v.sort_unstable();
        v
    }

    fn visit(&self, i: usize, state: &mut [u8], order: &mut Vec<usize>) -> Result<(), GraphError> {
        match state.get(i).copied() {
            Some(1) => return Err(GraphError::Cycle(vec![i])),
            Some(2) => return Ok(()),
            None => return Err(GraphError::BadIndex(i)),
            _ => {}
        }
        state[i] = 1;
        for from in self.inbound(i) { self.visit(from, state, order)?; }
        state[i] = 2;
        order.push(i);
        Ok(())
    }

    pub fn topological_order(&self) -> Result<Vec<usize>, GraphError> {
        for e in &self.edges {
            if e.from >= self.nodes.len() || e.to >= self.nodes.len() {
                return Err(GraphError::BadIndex(e.from.max(e.to)));
            }
        }
        let mut state = vec![0u8; self.nodes.len()];
        let mut order = Vec::with_capacity(self.nodes.len());
        for i in 0..self.nodes.len() { self.visit(i, &mut state, &mut order)?; }
        Ok(order)
    }

    pub fn evaluate(&self) -> Result<Geometry, GraphError> {
        let order = self.topological_order()?;
        let mut cache: Vec<Option<Geometry>> = vec![None; self.nodes.len()];
        for i in order {
            let inputs: Vec<Geometry> = self.inbound(i).iter().filter_map(|f| cache[*f].clone()).collect();
            cache[i] = Some(self.eval_node(i, &inputs)?);
        }
        let last = self.nodes.len().saturating_sub(1);
        cache.last().cloned().flatten().ok_or(GraphError::MissingInput(last))
    }

    fn eval_node(&self, i: usize, inputs: &[Geometry]) -> Result<Geometry, GraphError> {
        let node = &self.nodes[i];
        match &node.kind {
            NodeKind::Input => Ok(node.source.clone().unwrap_or_default()),
            NodeKind::Transform { translation, scale } => {
                let mut g = inputs.first().ok_or(GraphError::MissingInput(i))?.clone();
                let t = Transform { translation: *translation, scale: *scale };
                for p in &mut g.positions { *p = t.transform_point(*p); }
                for tr in &mut g.transforms { *tr = t.compose(tr); }
                Ok(g)
            }
            NodeKind::Scatter { count, seed, jitter } => scatter(i, inputs, *count, *seed, *jitter),
            NodeKind::Instance { count } => {
                let src = inputs.first().ok_or(GraphError::MissingInput(i))?;
                let mut out = Geometry::default();
                for k in 0..*count {
                    let mut copy = src.clone();
                    let t = Transform { translation: Vec3::new(k as f32, 0.0, 0.0), scale: Vec3::new(1.0, 1.0, 1.0) };
                    for tr in &mut copy.transforms { *tr = t.compose(tr); }
                    append(&mut out, &copy);
                }
                Ok(out)
            }
            NodeKind::Merge => {
                if inputs.is_empty() { return Err(GraphError::MissingInput(i)); }
                let mut out = Geometry::default();
                for g in inputs { append(&mut out, g); }
                Ok(out)
            }
            NodeKind::Random { name, seed, min, max } => {
                let mut g = inputs.first().ok_or(GraphError::MissingInput(i))?.clone();
                let mut rng = Rng::new(*seed);
                let span = max - min;
                g.attributes.insert(name.clone(), (0..g.positions.len()).map(|_| min + span * rng.next_f32()).collect());
                Ok(g)
            }
        }
    }
}

fn scatter(i: usize, inputs: &[Geometry], count: usize, seed: u64, jitter: f32) -> Result<Geometry, GraphError> {
    let mesh = inputs.first().ok_or(GraphError::MissingInput(i))?;
    if mesh.faces.is_empty() || mesh.positions.is_empty() { return Err(GraphError::BadGeometry(i)); }
    let (mut cumulative, mut total) = (Vec::with_capacity(mesh.faces.len()), 0.0);
    for f in &mesh.faces {
        let (a, b, c) = (mesh.positions[f[0]], mesh.positions[f[1]], mesh.positions[f[2]]);
        total += (b - a).length() * (c - a).length() * 0.5;
        cumulative.push(total);
    }
    if total <= 1e-9 { return Err(GraphError::BadGeometry(i)); }
    let mut rng = Rng::new(seed);
    let mut out = Geometry::default();
    for _ in 0..count {
        let r = rng.next_f32() * total;
        let pick = cumulative.iter().position(|c| r <= *c).unwrap_or(mesh.faces.len() - 1);
        let f = mesh.faces[pick];
        let (a, b, c) = (mesh.positions[f[0]], mesh.positions[f[1]], mesh.positions[f[2]]);
        let (mut u, mut v) = (rng.next_f32(), rng.next_f32());
        if u + v > 1.0 { u = 1.0 - u; v = 1.0 - v; }
        let mut p = a + (b - a) * u + (c - a) * v;
        if jitter > 0.0 { p = p + Vec3::new(rng.next_signed(), rng.next_signed(), rng.next_signed()) * jitter; }
        out.positions.push(p);
        out.transforms.push(Transform::identity());
    }
    Ok(out)
}

/// Attribute weighted by a radial falloff: `attr * clamp(1 - d/radius)`.
pub fn evaluate_field(geometry: &Geometry, name: &str, center: Vec3, radius: f32) -> Vec<f32> {
    let attr = geometry.attributes.get(name);
    geometry.positions.iter().enumerate().map(|(i, p)| {
        let w = (1.0 - p.distance(center) / radius.max(1e-6)).clamp(0.0, 1.0);
        attr.and_then(|v| v.get(i)).copied().unwrap_or(0.0) * w
    }).collect()
}
pub struct NodesFeature;

impl Feature for NodesFeature {
    fn key(&self) -> &'static str { "studio.p1.nodes" }
    fn name(&self) -> &'static str { "Geometry Nodes" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["Graph::evaluate", "Graph::connect", "evaluate_field", "Geometry::quad", "scatter"]
    }
    fn run(&self, c: &mut Checks) {
        let mut g = Graph::default();
        let src = g.add("grid", NodeKind::Input, Some(Geometry::quad(1.0)));
        let sc = g.add("scatter", NodeKind::Scatter { count: 64, seed: 7, jitter: 0.0 }, None);
        g.connect(src, sc);
        let points = g.evaluate().unwrap();
        c.eq_usize("scatter emits the requested count", points.positions.len(), 64);
        c.ok("scatter points land on the source bounds", points.positions.iter().all(|p| p.x.abs() <= 1.0 + 1e-5 && p.z.abs() <= 1.0 + 1e-5));
        c.ok("the same seed reproduces the scatter", g.evaluate().unwrap() == points);
        g.nodes[sc].kind = NodeKind::Scatter { count: 64, seed: 8, jitter: 0.0 };
        c.ok("a different seed changes the points", g.evaluate().unwrap() != points);

        let mut tf = Graph::default();
        let t0 = tf.add("in", NodeKind::Input, Some(Geometry::points(&[Vec3::new(1.0, 0.0, 0.0)])));
        let t1 = tf.add("move", NodeKind::Transform { translation: Vec3::new(0.0, 1.0, 0.0), scale: Vec3::new(2.0, 2.0, 2.0) }, None);
        tf.connect(t0, t1);
        let moved = tf.evaluate().unwrap();
        c.close("transform scales before translating", moved.positions[0].x.into(), 2.0, 1e-6);
        c.close("transform adds its translation", moved.positions[0].y.into(), 1.0, 1e-6);

        let mut mg = Graph::default();
        let m0 = mg.add("a", NodeKind::Input, Some(Geometry::quad(1.0)));
        let m1 = mg.add("b", NodeKind::Input, Some(Geometry::quad(2.0)));
        let m2 = mg.add("merge", NodeKind::Merge, None);
        mg.connect(m0, m2);
        mg.connect(m1, m2);
        let merged = mg.evaluate().unwrap();
        c.eq_usize("merge concatenates point counts", merged.positions.len(), 8);

        let mut rnd = Graph::default();
        let r0 = rnd.add("in", NodeKind::Input, Some(Geometry::quad(1.0)));
        let r1 = rnd.add("random", NodeKind::Random { name: "density".into(), seed: 3, min: 0.25, max: 0.75 }, None);
        rnd.connect(r0, r1);
        let with_attr = rnd.evaluate().unwrap();
        let density = with_attr.attributes.get("density").unwrap();
        c.ok("random values stay inside the requested range", density.iter().all(|v| (0.25..=0.75).contains(v)));
        let field = evaluate_field(&with_attr, "density", Vec3::new(1.0, 0.0, 1.0), 1.0);
        c.ok("the radial field weighs the nearest point most", field[2] > field[0]);
        let mut cyclic = Graph::default();
        let a = cyclic.add("a", NodeKind::Merge, None);
        let b = cyclic.add("b", NodeKind::Merge, None);
        cyclic.connect(a, b);
        cyclic.connect(b, a);
        c.ok("a cycle is rejected", matches!(cyclic.evaluate(), Err(GraphError::Cycle(_))));
        c.ok("a Vec3 cannot fill a geometry socket", accepts(SocketType::Geometry, SocketType::Geometry) && !accepts(SocketType::Vec3, SocketType::Geometry));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&NodesFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 10);
    }

    #[test]
    fn cycle_detection_names_the_node() {
        let mut g = Graph::default();
        let (a, b) = (g.add("a", NodeKind::Merge, None), g.add("b", NodeKind::Merge, None));
        g.connect(a, b);
        g.connect(b, a);
        assert!(matches!(g.topological_order(), Err(GraphError::Cycle(v)) if !v.is_empty()));
    }

    #[test]
    fn scatter_count_and_seed_are_exact() {
        let mut g = Graph::default();
        let s = g.add("src", NodeKind::Input, Some(Geometry::quad(2.0)));
        let p = g.add("scatter", NodeKind::Scatter { count: 100, seed: 42, jitter: 0.05 }, None);
        g.connect(s, p);
        let a = g.evaluate().unwrap();
        assert_eq!(a.positions.len(), 100);
        assert_eq!(a, g.evaluate().unwrap());
        assert!(a.positions.iter().all(|q| q.x.abs() <= 2.06 && q.z.abs() <= 2.06));
    }

    #[test]
    fn transform_composes_and_merge_pads_attributes() {
        let t = Transform { translation: Vec3::new(1.0, 0.0, 0.0), scale: Vec3::new(2.0, 2.0, 2.0) };
        let c = t.compose(&Transform { translation: Vec3::new(0.0, 3.0, 0.0), scale: Vec3::new(0.5, 0.5, 0.5) });
        assert_eq!((c.translation.y, c.scale.x), (6.0, 1.0));
        let mut a = Geometry::quad(1.0);
        a.attributes.insert("d".into(), vec![1.0; 4]);
        let mut out = Geometry::default();
        append(&mut out, &a);
        append(&mut out, &Geometry::quad(1.0));
        assert_eq!(out.positions.len(), 8);
        assert_eq!(out.attributes["d"].len(), 8);
        assert_eq!(out.attributes["d"][7], 0.0);
    }
}
