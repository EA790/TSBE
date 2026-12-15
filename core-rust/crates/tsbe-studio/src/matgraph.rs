//! Typed material graph.
//!
//! Real here: typed pins (float, vec3, colour), nodes for constants, multiply, lerp,
//! Fresnel, a procedural checker "texture sample" and normal encode/decode, a
//! deterministic topological evaluation with cycle detection, and material instances
//! that override named constants of a parent graph. A pin type mismatch or a cycle is
//! rejected with an error instead of producing a wrong shader.
//!
//! Simplified: evaluation is on the CPU and each node has one output; there is no
//! shader codegen, texture object or sampler. The checker is a function of vec3
//! coordinates, not a sampled image. Fresnel uses a fixed view direction and the
//! normal round-trip uses the plain [0,1] encode.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinType {
    Float,
    Vec3,
    Color,
}
/// A runtime value. `Color` is RGB in [0,1]; `Vec3` is unbounded.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Float(f64),
    Vec3(Vec3),
    Color(Vec3),
}


impl Value {
    pub fn pin_type(self) -> PinType {
        match self {
            Value::Float(_) => PinType::Float,
            Value::Vec3(_) => PinType::Vec3,
            Value::Color(_) => PinType::Color,
        }
    }
    pub fn as_float(self) -> Option<f64> {
        if let Value::Float(v) = self { Some(v) } else { None }
    }
    pub fn as_vec3(self) -> Option<Vec3> {
        match self {
            Value::Vec3(v) | Value::Color(v) => Some(v),
            _ => None,
        }
    }
    fn lerp(self, other: Value, t: f64) -> Option<Value> {
        let t = t.clamp(0.0, 1.0);
        match (self, other) {
            (Value::Float(a), Value::Float(b)) => Some(Value::Float(a + (b - a) * t)),
            (Value::Vec3(a), Value::Vec3(b)) => Some(Value::Vec3(a.lerp(b, t))),
            (Value::Color(a), Value::Color(b)) => Some(Value::Color(a.lerp(b, t))),
            _ => None,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub name: String,
    pub ty: PinType,
}

impl Pin {
    fn new(name: &str, ty: PinType) -> Self {
        Pin { name: name.to_string(), ty }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum NodeKind {
    Constant(Value),
    Multiply(PinType),
    Lerp(PinType),
    Fresnel { power: f64 },
    TextureSample { scale: f64 },
    NormalEncode,
    NormalDecode,
}

impl NodeKind {
    pub fn inputs(&self) -> Vec<Pin> {
        match self {
            NodeKind::Constant(_) => Vec::new(),
            NodeKind::Multiply(ty) => vec![Pin::new("a", *ty), Pin::new("b", *ty)],
            NodeKind::Lerp(ty) => vec![Pin::new("a", *ty), Pin::new("b", *ty), Pin::new("t", PinType::Float)],
            NodeKind::Fresnel { .. } | NodeKind::NormalEncode => vec![Pin::new("normal", PinType::Vec3)],
            NodeKind::TextureSample { .. } => vec![Pin::new("uv", PinType::Vec3)],
            NodeKind::NormalDecode => vec![Pin::new("color", PinType::Color)],
        }
    }
    pub fn outputs(&self) -> Vec<Pin> {
        let ty = match self {
            NodeKind::Constant(value) => value.pin_type(),
            NodeKind::Multiply(ty) | NodeKind::Lerp(ty) => *ty,
            NodeKind::Fresnel { .. } => PinType::Float,
            NodeKind::TextureSample { .. } | NodeKind::NormalEncode => PinType::Color,
            NodeKind::NormalDecode => PinType::Vec3,
        };
        vec![Pin::new("out", ty)]
    }
}
#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub kind: NodeKind,
    pub inputs: Vec<Pin>,
    pub outputs: Vec<Pin>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    pub from: usize,
    pub from_pin: usize,
    pub to: usize,
    pub to_pin: usize,
}
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
}

impl Graph {
    pub fn new() -> Self { Graph::default() }

    pub fn add_node(&mut self, name: &str, kind: NodeKind) -> usize {
        let id = self.nodes.len();
        self.nodes.push(Node {
            name: name.to_string(),
            inputs: kind.inputs(),
            outputs: kind.outputs(),
            kind,
        });
        id
    }
    pub fn node_named(&self, name: &str) -> Option<&Node> { self.nodes.iter().find(|node| node.name == name) }

    /// True when `start` can reach `end` through consumer edges.
    fn reaches(&self, start: usize, end: usize) -> bool {
        let mut seen = vec![false; self.nodes.len()];
        let mut stack = vec![start];
        while let Some(node) = stack.pop() {
            if node == end {
                return true;
            }
            if !seen[node] {
                seen[node] = true;
                stack.extend(self.edges.iter().filter(|e| e.from == node).map(|e| e.to));
            }
        }
        false
    }
    /// Connect two pins, rejecting missing pins, type mismatches and cycles.
    pub fn connect(&mut self, from: usize, from_pin: usize, to: usize, to_pin: usize) -> Result<(), String> {
        if from >= self.nodes.len() || to >= self.nodes.len() {
            return Err("edge references a missing node".into());
        }
        let out = self.nodes[from]
            .outputs
            .get(from_pin)
            .ok_or_else(|| format!("node {from} has no output {from_pin}"))?;
        let input = self.nodes[to]
            .inputs
            .get(to_pin)
            .ok_or_else(|| format!("node {to} has no input {to_pin}"))?;
        if out.ty != input.ty {
            return Err(format!("type mismatch at {from}.{from_pin} -> {to}.{to_pin}: {:?} vs {:?}", out.ty, input.ty));
        }
        if from == to || self.reaches(to, from) {
            return Err("cycle rejected".into());
        }
        self.edges.push(Edge { from, from_pin, to, to_pin });
        Ok(())
    }
    /// Depth-first topological order: dependencies first, insertion order stable.
    pub fn topological_order(&self) -> Result<Vec<usize>, String> {
        fn visit(graph: &Graph, id: usize, state: &mut [u8], out: &mut Vec<usize>) -> Result<(), String> {
            match state[id] {
                1 => return Err("cycle detected".into()),
                2 => return Ok(()),
                _ => {}
            }
            state[id] = 1;
            for edge in graph.edges.iter().filter(|e| e.to == id) {
                visit(graph, edge.from, state, out)?;
            }
            state[id] = 2;
            out.push(id);
            Ok(())
        }
        let mut state = vec![0u8; self.nodes.len()];
        let mut order = Vec::with_capacity(self.nodes.len());
        for id in 0..self.nodes.len() {
            visit(self, id, &mut state, &mut order)?;
        }
        Ok(order)
    }
    /// Evaluate every node. The result is indexed by node id.
    pub fn evaluate_with(&self, overrides: &BTreeMap<String, Value>) -> Result<Vec<Value>, String> {
        let mut values = vec![Value::Float(0.0); self.nodes.len()];
        for id in self.topological_order()? {
            let node = &self.nodes[id];
            let mut inputs: Vec<Option<Value>> = vec![None; node.inputs.len()];
            for edge in self.edges.iter().filter(|e| e.to == id) {
                inputs[edge.to_pin] = Some(values[edge.from]);
            }
            values[id] = apply(node, &inputs, overrides)?;
        }
        Ok(values)
    }
    pub fn evaluate(&self) -> Result<Vec<Value>, String> { self.evaluate_with(&BTreeMap::new()) }

    pub fn output_named(&self, name: &str) -> Result<Value, String> {
        let index = self.nodes.iter().position(|n| n.name == name).ok_or_else(|| format!("no node named {name}"))?;
        Ok(self.evaluate()?[index])
    }
}
fn apply(node: &Node, inputs: &[Option<Value>], overrides: &BTreeMap<String, Value>) -> Result<Value, String> {
    let need = |i: usize| {
        inputs
            .get(i)
            .and_then(|v| *v)
            .ok_or_else(|| format!("{}: input {i} is not connected", node.name))
    };
    let as_float = |i: usize| need(i)?.as_float().ok_or_else(|| format!("{}: input {i} must be float", node.name));
    let as_vec3 = |i: usize| need(i)?.as_vec3().ok_or_else(|| format!("{}: input {i} must be vec3", node.name));
    Ok(match &node.kind {
        NodeKind::Constant(default) => {
            let value = overrides.get(&node.name).copied().unwrap_or(*default);
            if value.pin_type() != default.pin_type() {
                return Err(format!("override for {} changes type", node.name));
            }
            value
        }
        NodeKind::Multiply(_) => match (need(0)?, need(1)?) {
            (Value::Float(x), Value::Float(y)) => Value::Float(x * y),
            (Value::Vec3(x), Value::Vec3(y)) => Value::Vec3(mul3(x, y)),
            (Value::Color(x), Value::Color(y)) => Value::Color(mul3(x, y)),
            _ => return Err(format!("{}: multiply type mismatch", node.name)),
        },
        NodeKind::Lerp(_) => need(0)?
            .lerp(need(1)?, as_float(2)?)
            .ok_or_else(|| format!("{}: lerp type mismatch", node.name))?,
        NodeKind::Fresnel { power } => {
            let facing = as_vec3(0)?.normalized().dot(Vec3::new(0.0, 0.0, 1.0)).abs().min(1.0);
            Value::Float((1.0 - facing).powf(power.max(0.0)))
        }
        NodeKind::TextureSample { scale } => Value::Color(checker(as_vec3(0)?, *scale)),
        NodeKind::NormalEncode => {
            let n = as_vec3(0)?.normalized();
            let encode = |v: f64| (v * 0.5 + 0.5).clamp(0.0, 1.0);
            Value::Color(Vec3::new(encode(n.x), encode(n.y), encode(n.z)))
        }
        NodeKind::NormalDecode => {
            let c = as_vec3(0)?;
            Value::Vec3(Vec3::new(c.x * 2.0 - 1.0, c.y * 2.0 - 1.0, c.z * 2.0 - 1.0).normalized())
        }
    })
}
fn mul3(a: Vec3, b: Vec3) -> Vec3 { Vec3::new(a.x * b.x, a.y * b.y, a.z * b.z) }

/// Procedural checker from UV coordinates: two-tone squares.
pub fn checker(uv: Vec3, scale: f64) -> Vec3 {
    let parity = ((uv.x * scale).floor() as i64 + (uv.y * scale).floor() as i64).rem_euclid(2);
    if parity == 0 { Vec3::new(0.9, 0.9, 0.9) } else { Vec3::new(0.1, 0.1, 0.1) }
}
/// A parent graph instance with named constant overrides.
#[derive(Clone, Debug)]
pub struct MaterialInstance {
    pub name: String,
    pub parent: Graph,
    pub overrides: BTreeMap<String, Value>,
}

impl MaterialInstance {
    pub fn new(name: &str, parent: Graph) -> Self {
        MaterialInstance { name: name.to_string(), parent, overrides: BTreeMap::new() }
    }
    /// Override a named constant; unknown names or type changes are rejected.
    pub fn set_override(&mut self, param: &str, value: Value) -> Result<(), String> {
        let node = self.parent.node_named(param).ok_or_else(|| format!("no parameter named {param}"))?;
        match node.kind {
            NodeKind::Constant(default) if default.pin_type() == value.pin_type() => {
                self.overrides.insert(param.to_string(), value);
                Ok(())
            }
            NodeKind::Constant(_) => Err(format!("override for {param} changes type")),
            _ => Err(format!("{param} is not a constant parameter")),
        }
    }
    pub fn evaluate(&self) -> Result<Vec<Value>, String> { self.parent.evaluate_with(&self.overrides) }
}
/// Two constants into a multiply, then a third drives a lerp.
pub fn demo_graph() -> Graph {
    let mut g = Graph::new();
    let a = g.add_node("a", NodeKind::Constant(Value::Float(2.0)));
    let b = g.add_node("b", NodeKind::Constant(Value::Float(3.0)));
    let mul = g.add_node("mul", NodeKind::Multiply(PinType::Float));
    g.connect(a, 0, mul, 0).unwrap();
    g.connect(b, 0, mul, 1).unwrap();
    let t = g.add_node("t", NodeKind::Constant(Value::Float(0.0)));
    let mix = g.add_node("mix", NodeKind::Lerp(PinType::Float));
    g.connect(mul, 0, mix, 0).unwrap();
    g.connect(b, 0, mix, 1).unwrap();
    g.connect(t, 0, mix, 2).unwrap();
    g
}
pub struct MatGraphFeature;
impl Feature for MatGraphFeature {
    fn key(&self) -> &'static str { "studio.p3.matgraph" }
    fn name(&self) -> &'static str { "Material graph" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["Graph::connect", "Graph::topological_order", "Graph::evaluate", "MaterialInstance::set_override"]
    }
    fn run(&self, c: &mut Checks) {
        let graph = demo_graph();
        let values = graph.evaluate().expect("demo graph evaluates");
        let node = |name: &str| graph.nodes.iter().position(|n| n.name == name).unwrap();
        let (a_id, mul, mix) = (node("a"), node("mul"), node("mix"));
        c.close("multiply result", values[mul].as_float().unwrap(), 6.0, 1.0e-12);
        c.close("lerp at zero", values[mix].as_float().unwrap(), 6.0, 1.0e-12);
        let order = graph.topological_order().unwrap();
        let pos = |id: usize| order.iter().position(|&x| x == id).unwrap();
        c.ok("dependency evaluated first", pos(a_id) < pos(mul));
        c.ok("multiply evaluated before lerp", pos(mul) < pos(mix));
        c.eq_usize("all nodes ordered", order.len(), graph.nodes.len());
        // Overriding the lerp parameter to 1 must return the second input.
        let mut over = BTreeMap::new();
        over.insert("t".to_string(), Value::Float(1.0));
        c.close("lerp at one", graph.evaluate_with(&over).unwrap()[mix].as_float().unwrap(), 3.0, 1.0e-12);
        let mut cyclic = Graph::new();
        let one = cyclic.add_node("one", NodeKind::Constant(Value::Float(1.0)));
        let prod = cyclic.add_node("mul", NodeKind::Multiply(PinType::Float));
        cyclic.connect(one, 0, prod, 0).unwrap();
        c.ok("self cycle rejected", cyclic.connect(prod, 0, prod, 1).is_err());
        c.ok("back edge rejected", cyclic.connect(prod, 0, one, 0).is_err());
        // A cycle injected past `connect` must still be seen by evaluation.
        let mut bad = Graph::new();
        bad.add_node("a", NodeKind::Multiply(PinType::Float));
        bad.add_node("b", NodeKind::Multiply(PinType::Float));
        bad.edges.push(Edge { from: 0, from_pin: 0, to: 1, to_pin: 0 });
        bad.edges.push(Edge { from: 1, from_pin: 0, to: 0, to_pin: 0 });
        c.ok("cycle detected at evaluation", bad.evaluate().is_err());
        let mut normals = Graph::new();
        let normal = Vec3::new(0.0, 0.6, 0.8);
        let src = normals.add_node("normal", NodeKind::Constant(Value::Vec3(normal)));
        let enc = normals.add_node("encode", NodeKind::NormalEncode);
        let dec = normals.add_node("decode", NodeKind::NormalDecode);
        normals.connect(src, 0, enc, 0).unwrap();
        normals.connect(enc, 0, dec, 0).unwrap();
        let out = normals.output_named("decode").unwrap().as_vec3().unwrap();
        c.close("normal roundtrip x", out.x, normal.x, 1.0e-3);
        c.close("normal roundtrip y", out.y, normal.y, 1.0e-3);
        c.close("normal roundtrip z", out.z, normal.z, 1.0e-3);
        let mut instance = MaterialInstance::new("custom", demo_graph());
        instance.set_override("a", Value::Float(10.0)).unwrap();
        c.close("instance override wins", instance.parent.evaluate_with(&instance.overrides).unwrap()[a_id].as_float().unwrap(), 10.0, 1.0e-12);
        c.ok("override type checked", instance.set_override("a", Value::Vec3(normal)).is_err());
        let mut mismatch = Graph::new();
        let f = mismatch.add_node("f", NodeKind::Constant(Value::Float(1.0)));
        let m = mismatch.add_node("m", NodeKind::Multiply(PinType::Vec3));
        c.ok("pin type mismatch rejected", mismatch.connect(f, 0, m, 0).is_err());
        c.ok("checker alternates", checker(Vec3::new(0.2, 0.2, 0.0), 1.0).x > checker(Vec3::new(1.2, 0.2, 0.0), 1.0).x);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        MatGraphFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }
    #[test]
    fn order_respects_dependencies_and_cycles_fail() {
        let graph = demo_graph();
        let order = graph.topological_order().unwrap();
        let at = |name: &str| {
            let id = graph.nodes.iter().position(|n| n.name == name).unwrap();
            order.iter().position(|&x| x == id).unwrap()
        };
        assert!(at("a") < at("mul") && at("mul") < at("mix") && at("t") < at("mix"));
        let mut cyclic = Graph::new();
        let a = cyclic.add_node("a", NodeKind::Multiply(PinType::Float));
        let b = cyclic.add_node("b", NodeKind::Multiply(PinType::Float));
        cyclic.edges.push(Edge { from: a, from_pin: 0, to: b, to_pin: 0 });
        cyclic.edges.push(Edge { from: b, from_pin: 0, to: a, to_pin: 0 });
        assert!(cyclic.topological_order().is_err());
        assert!(cyclic.evaluate().is_err());
    }
    #[test]
    fn lerp_endpoints_instance_override_and_normals() {
        let mut graph = Graph::new();
        let a = graph.add_node("a", NodeKind::Constant(Value::Float(2.0)));
        let b = graph.add_node("b", NodeKind::Constant(Value::Float(8.0)));
        let t = graph.add_node("t", NodeKind::Constant(Value::Float(0.25)));
        let l = graph.add_node("l", NodeKind::Lerp(PinType::Float));
        graph.connect(a, 0, l, 0).unwrap();
        graph.connect(b, 0, l, 1).unwrap();
        graph.connect(t, 0, l, 2).unwrap();
        assert!((graph.output_named("l").unwrap().as_float().unwrap() - 3.5).abs() < 1.0e-12);
        let mut instance = MaterialInstance::new("i", graph);
        instance.set_override("a", Value::Float(6.0)).unwrap();
        let values = instance.parent.evaluate_with(&instance.overrides).unwrap();
        assert_eq!(values[a], Value::Float(6.0));
        assert!((values[l].as_float().unwrap() - 6.5).abs() < 1.0e-12);
        assert!(instance.set_override("missing", Value::Float(1.0)).is_err());
        let normal = Vec3::new(0.36, -0.48, 0.8).normalized();
        let encoded = Vec3::new(normal.x * 0.5 + 0.5, normal.y * 0.5 + 0.5, normal.z * 0.5 + 0.5);
        let decoded = Vec3::new(encoded.x * 2.0 - 1.0, encoded.y * 2.0 - 1.0, encoded.z * 2.0 - 1.0).normalized();
        assert!((decoded.sub(normal)).length() < 1.0e-3);
    }
}
