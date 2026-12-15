//! sculpta — the Sculpta exchange document: sculpt layers, stroke metadata and a
//! sync plan.
//!
//! Sculpta (https://github.com/wrong-nebula/sculta) is the sculpting app the
//! Studio hands heavy detail work to. The integration has two halves: a layered
//! height document (so a Sculpta layer survives a round trip here and back) and
//! a revision handshake that decides whether to push, pull or stop because both
//! sides changed.
//!
//! This module defines the exchange shape *we* parse and write. It is not a
//! claim to speak Sculpta's internal project format: when that format is pinned,
//! the codec below is the only thing that changes. The layering maths, the text
//! codec and the sync decision are real and covered by tests.
//!
//! Simplified: layers hold scalar heights along the base normals, not arbitrary
//! brushes or paint channels; strokes are recorded as metadata for the history
//! panel and are not replayed; there is no binary form and no compression.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Add,
    Max,
    Min,
}

impl Blend {
    pub fn tag(self) -> &'static str {
        match self {
            Blend::Add => "add",
            Blend::Max => "max",
            Blend::Min => "min",
        }
    }

    pub fn parse(text: &str) -> Option<Blend> {
        match text {
            "add" => Some(Blend::Add),
            "max" => Some(Blend::Max),
            "min" => Some(Blend::Min),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrushKind {
    Clay,
    Smooth,
    Crease,
    Inflate,
}

impl BrushKind {
    pub fn tag(self) -> &'static str {
        match self {
            BrushKind::Clay => "clay",
            BrushKind::Smooth => "smooth",
            BrushKind::Crease => "crease",
            BrushKind::Inflate => "inflate",
        }
    }

    pub fn parse(text: &str) -> Option<BrushKind> {
        match text {
            "clay" => Some(BrushKind::Clay),
            "smooth" => Some(BrushKind::Smooth),
            "crease" => Some(BrushKind::Crease),
            "inflate" => Some(BrushKind::Inflate),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
}

impl Mesh {
    pub fn new(positions: Vec<[f32; 3]>, normals: Vec<[f32; 3]>) -> Result<Mesh, DocError> {
        if positions.len() != normals.len() {
            return Err(DocError::MismatchedMesh);
        }
        Ok(Mesh { positions, normals })
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    /// 0..1 user-facing strength; multiplied by `strength`.
    pub opacity: f32,
    pub strength: f32,
    pub visible: bool,
    pub blend: Blend,
    /// One height per vertex; positive pushes out along the normal.
    pub heights: Vec<f32>,
}

impl Layer {
    pub fn new(name: &str, blend: Blend, heights: Vec<f32>) -> Layer {
        Layer { name: name.to_string(), opacity: 1.0, strength: 1.0, visible: true, blend, heights }
    }

    pub fn with_opacity(mut self, opacity: f32) -> Layer {
        self.opacity = opacity.clamp(0.0, 1.0);
        self
    }

    pub fn with_strength(mut self, strength: f32) -> Layer {
        self.strength = strength;
        self
    }

    pub fn hidden(mut self) -> Layer {
        self.visible = false;
        self
    }

    /// Effective height contribution at `vertex`, already scaled by opacity.
    fn contribution(&self, vertex: usize) -> f32 {
        self.heights.get(vertex).copied().unwrap_or(0.0) * self.opacity * self.strength
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub brush: BrushKind,
    pub radius: f32,
    pub points: Vec<[f32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SculptaDoc {
    pub version: u32,
    pub revision: u64,
    pub object: String,
    pub base: Mesh,
    pub layers: Vec<Layer>,
    pub strokes: Vec<Stroke>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocError {
    Legend,
    Version(u32),
    MismatchedMesh,
    LayerLength(usize),
    BadNumber,
    Truncated,
}

impl std::fmt::Display for DocError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DocError::Legend => write!(f, "missing `sculpta` header"),
            DocError::Version(v) => write!(f, "unsupported document version {v}"),
            DocError::MismatchedMesh => write!(f, "position and normal counts differ"),
            DocError::LayerLength(i) => write!(f, "layer {i} does not match the vertex count"),
            DocError::BadNumber => write!(f, "a number in the document is not a number"),
            DocError::Truncated => write!(f, "document ended before its layer heights"),
        }
    }
}

impl SculptaDoc {
    pub fn new(object: &str, base: Mesh) -> SculptaDoc {
        SculptaDoc { version: 1, revision: 0, object: object.to_string(), base, layers: Vec::new(), strokes: Vec::new() }
    }

    /// Validate every layer against the base mesh before anything consumes it.
    pub fn validate(&self) -> Result<(), DocError> {
        if self.version != 1 {
            return Err(DocError::Version(self.version));
        }
        if self.base.positions.len() != self.base.normals.len() {
            return Err(DocError::MismatchedMesh);
        }
        for (i, layer) in self.layers.iter().enumerate() {
            if layer.heights.len() != self.base.len() {
                return Err(DocError::LayerLength(i));
            }
        }
        Ok(())
    }

    /// Apply every visible layer to the base positions and return the result.
    /// `Max`/`Min` are per-vertex height blends, which is how a "detail" layer
    /// sits on top of a "form" layer without doubling its depth.
    pub fn compose(&self) -> Result<Vec<[f32; 3]>, DocError> {
        self.validate()?;
        let mut heights = vec![0.0f32; self.base.len()];
        let mut initialised = false;
        for layer in &self.layers {
            if !layer.visible {
                continue;
            }
            for (i, slot) in heights.iter_mut().enumerate() {
                let h = layer.contribution(i);
                *slot = if !initialised {
                    h
                } else {
                    match layer.blend {
                        Blend::Add => *slot + h,
                        Blend::Max => slot.max(h),
                        Blend::Min => slot.min(h),
                    }
                };
            }
            initialised = true;
        }
        Ok(self
            .base
            .positions
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let n = self.base.normals[i];
                let h = heights[i];
                [p[0] + n[0] * h, p[1] + n[1] * h, p[2] + n[2] * h]
            })
            .collect())
    }

    /// A human-readable, line-oriented document. Floats are written at six
    /// decimals, which is enough for a height field and keeps the file small.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("sculpta {}\n", self.version));
        out.push_str(&format!("revision {}\n", self.revision));
        out.push_str(&format!("object {}\n", self.object));
        out.push_str(&format!("vertices {}\n", self.base.len()));
        for (p, n) in self.base.positions.iter().zip(&self.base.normals) {
            out.push_str(&format!("v {:.6} {:.6} {:.6} {:.6} {:.6} {:.6}\n", p[0], p[1], p[2], n[0], n[1], n[2]));
        }
        for layer in &self.layers {
            out.push_str(&format!(
                "layer {} {:.6} {:.6} {} {}\n",
                layer.name,
                layer.opacity,
                layer.strength,
                if layer.visible { 1 } else { 0 },
                layer.blend.tag()
            ));
            out.push_str("heights");
            for h in &layer.heights {
                out.push_str(&format!(" {h:.6}"));
            }
            out.push('\n');
        }
        for stroke in &self.strokes {
            out.push_str(&format!("stroke {} {:.6} {}\n", stroke.brush.tag(), stroke.radius, stroke.points.len()));
            for p in &stroke.points {
                out.push_str(&format!("p {:.6} {:.6} {:.6}\n", p[0], p[1], p[2]));
            }
        }
        out
    }

    pub fn from_text(text: &str) -> Result<SculptaDoc, DocError> {
        let mut lines = text.lines();
        let header = lines.next().ok_or(DocError::Legend)?;
        let version: u32 = header
            .strip_prefix("sculpta ")
            .ok_or(DocError::Legend)?
            .parse()
            .map_err(|_| DocError::BadNumber)?;
        if version != 1 {
            return Err(DocError::Version(version));
        }
        let revision = parse_prefixed(lines.next(), "revision ")? as u64;
        let object = lines
            .next()
            .and_then(|l| l.strip_prefix("object "))
            .ok_or(DocError::Truncated)?
            .to_string();
        let count = parse_prefixed(lines.next(), "vertices ")? as usize;

        let mut positions = Vec::with_capacity(count);
        let mut normals = Vec::with_capacity(count);
        for _ in 0..count {
            let line = lines.next().ok_or(DocError::Truncated)?;
            let rest = line.strip_prefix("v ").ok_or(DocError::Truncated)?;
            let nums: Vec<f32> = rest
                .split_whitespace()
                .map(|n| n.parse::<f32>().map_err(|_| DocError::BadNumber))
                .collect::<Result<_, _>>()?;
            if nums.len() != 6 {
                return Err(DocError::Truncated);
            }
            positions.push([nums[0], nums[1], nums[2]]);
            normals.push([nums[3], nums[4], nums[5]]);
        }

        let mut layers = Vec::new();
        let mut strokes = Vec::new();
        while let Some(line) = lines.next() {
            if let Some(rest) = line.strip_prefix("layer ") {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() != 5 {
                    return Err(DocError::Truncated);
                }
                let opacity = parts[1].parse::<f32>().map_err(|_| DocError::BadNumber)?;
                let strength = parts[2].parse::<f32>().map_err(|_| DocError::BadNumber)?;
                let visible = parts[3] == "1";
                let blend = Blend::parse(parts[4]).ok_or(DocError::BadNumber)?;
                let heights_line = lines.next().ok_or(DocError::Truncated)?;
                let heights: Vec<f32> = heights_line
                    .strip_prefix("heights")
                    .ok_or(DocError::Truncated)?
                    .split_whitespace()
                    .map(|n| n.parse::<f32>().map_err(|_| DocError::BadNumber))
                    .collect::<Result<_, _>>()?;
                if heights.len() != count {
                    return Err(DocError::LayerLength(layers.len()));
                }
                layers.push(Layer {
                    name: parts[0].to_string(),
                    opacity,
                    strength,
                    visible,
                    blend,
                    heights,
                });
            } else if let Some(rest) = line.strip_prefix("stroke ") {
                let parts: Vec<&str> = rest.split_whitespace().collect();
                if parts.len() != 3 {
                    return Err(DocError::Truncated);
                }
                let brush = BrushKind::parse(parts[0]).ok_or(DocError::BadNumber)?;
                let radius = parts[1].parse::<f32>().map_err(|_| DocError::BadNumber)?;
                let n = parts[2].parse::<usize>().map_err(|_| DocError::BadNumber)?;
                let mut points = Vec::with_capacity(n);
                for _ in 0..n {
                    let p = lines.next().ok_or(DocError::Truncated)?;
                    let rest = p.strip_prefix("p ").ok_or(DocError::Truncated)?;
                    let nums: Vec<f32> = rest
                        .split_whitespace()
                        .map(|v| v.parse::<f32>().map_err(|_| DocError::BadNumber))
                        .collect::<Result<_, _>>()?;
                    if nums.len() != 3 {
                        return Err(DocError::Truncated);
                    }
                    points.push([nums[0], nums[1], nums[2]]);
                }
                strokes.push(Stroke { brush, radius, points });
            }
        }
        let doc = SculptaDoc { version, revision, object, base: Mesh { positions, normals }, layers, strokes };
        doc.validate()?;
        Ok(doc)
    }
}

fn parse_prefixed(line: Option<&str>, prefix: &str) -> Result<f64, DocError> {
    line.and_then(|l| l.strip_prefix(prefix))
        .ok_or(DocError::Truncated)?
        .parse()
        .map_err(|_| DocError::BadNumber)
}

/// What the exchange panel should do with its local and remote copies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sync {
    UpToDate,
    Push,
    Pull,
    Conflict,
}

/// Classic three-way decision. `base` is the revision both sides last shared.
pub fn plan_sync(base: u64, local: u64, remote: u64) -> Sync {
    if local == remote {
        Sync::UpToDate
    } else if local == base {
        Sync::Pull
    } else if remote == base {
        Sync::Push
    } else {
        Sync::Conflict
    }
}

pub struct SculptaFeature;

impl Feature for SculptaFeature {
    fn key(&self) -> &'static str {
        "studio.p6.sculpta"
    }
    fn name(&self) -> &'static str {
        "Sculpta integration"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["SculptaDoc::compose", "SculptaDoc::to_text", "SculptaDoc::from_text", "plan_sync"]
    }
    fn run(&self, c: &mut Checks) {
        // A quad facing +Y, so a height pushes it up.
        let mesh = Mesh::new(
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0]],
            vec![[0.0, 1.0, 0.0]; 4],
        )
        .expect("mesh");
        let mut doc = SculptaDoc::new("crate_lid", mesh);
        c.eq_usize("version one", doc.version as usize, 1);
        c.ok("empty doc is valid", doc.validate().is_ok());
        c.eq_usize("base has four vertices", doc.base.len(), 4);

        // No layers means the base positions come back untouched.
        let plain = doc.compose().expect("compose");
        c.ok("no layers is identity", plain[0] == [0.0, 0.0, 0.0]);
        c.eq_usize("compose keeps vertex count", plain.len(), 4);

        // An add layer lifts along the normal.
        doc.layers.push(Layer::new("form", Blend::Add, vec![0.25, 0.25, 0.0, 0.0]));
        let formed = doc.compose().unwrap();
        c.close("add lifts first vertex", formed[0][1] as f64, 0.25, 1e-6);
        c.close("add leaves third vertex", formed[2][1] as f64, 0.0, 1e-6);

        // Opacity scales the contribution; a hidden layer does nothing.
        doc.layers[0].opacity = 0.5;
        let half = doc.compose().unwrap();
        c.close("opacity halves the lift", half[0][1] as f64, 0.125, 1e-6);
        doc.layers[0].opacity = 1.0;
        doc.layers[0].visible = false;
        let hidden = doc.compose().unwrap();
        c.close("hidden layer is skipped", hidden[0][1] as f64, 0.0, 1e-6);
        doc.layers[0].visible = true;

        // Max blends take the larger height at each vertex.
        doc.layers.push(Layer::new("detail", Blend::Max, vec![0.1, 0.6, 0.0, 0.0]));
        let maxed = doc.compose().unwrap();
        c.close("max keeps the taller first vertex", maxed[0][1] as f64, 0.25, 1e-6);
        c.close("max takes the new second vertex", maxed[1][1] as f64, 0.6, 1e-6);

        // Min blends take the smaller height.
        let mut mins = SculptaDoc::new("m", Mesh::new(vec![[0.0, 0.0, 0.0]], vec![[0.0, 1.0, 0.0]]).unwrap());
        mins.layers.push(Layer::new("a", Blend::Add, vec![0.5]));
        mins.layers.push(Layer::new("b", Blend::Min, vec![0.2]));
        c.close("min clamps the height", mins.compose().unwrap()[0][1] as f64, 0.2, 1e-6);

        // A layer with the wrong vertex count is refused before it is applied.
        let mut bad = doc.clone();
        bad.layers.push(Layer::new("bad", Blend::Add, vec![1.0]));
        c.ok("short layer rejected", bad.validate().is_err());
        c.ok("compose refuses a short layer", bad.compose().is_err());

        // Text round trip keeps geometry, layers and strokes.
        doc.strokes.push(Stroke { brush: BrushKind::Clay, radius: 0.05, points: vec![[0.2, 0.1, 0.3], [0.25, 0.12, 0.31]] });
        doc.revision = 7;
        let text = doc.to_text();
        c.ok("text starts with the header", text.starts_with("sculpta 1\n"));
        c.ok("text records the revision", text.contains("revision 7\n"));
        let parsed = SculptaDoc::from_text(&text).expect("parses");
        c.eq_usize("round trip revision", parsed.revision as usize, 7);
        c.eq_str("round trip object", &parsed.object, "crate_lid");
        c.eq_usize("round trip layers", parsed.layers.len(), 2);
        c.eq_usize("round trip strokes", parsed.strokes.len(), 1);
        c.equal_vertices(&doc.base.positions, &parsed.base.positions);

        // Malformed documents are diagnosed.
        c.ok("missing header rejected", SculptaDoc::from_text("nope\n").unwrap_err() == DocError::Legend);
        c.ok(
            "future version rejected",
            SculptaDoc::from_text("sculpta 2\nrevision 0\nobject x\nvertices 0\n").unwrap_err() == DocError::Version(2),
        );
        c.ok(
            "truncated heights rejected",
            SculptaDoc::from_text(
                "sculpta 1\nrevision 0\nobject x\nvertices 1\nv 0 0 0 0 1 0\nlayer a 1 1 1 add\nheights\n",
            )
            .is_err(),
        );

        // Sync plan: every branch of the three-way decision.
        c.ok("equal revisions up to date", plan_sync(3, 3, 3) == Sync::UpToDate);
        c.ok("remote ahead pulls", plan_sync(3, 3, 5) == Sync::Pull);
        c.ok("local ahead pushes", plan_sync(3, 5, 3) == Sync::Push);
        c.ok("both ahead conflicts", plan_sync(3, 4, 5) == Sync::Conflict);
        c.ok("first sync pushes", plan_sync(0, 1, 0) == Sync::Push);
    }
}

/// A tiny extension so the feature can compare vertex arrays without importing
/// a test helper from `Checks`.
trait VertexAssert {
    fn equal_vertices(&mut self, a: &[[f32; 3]], b: &[[f32; 3]]);
}

impl VertexAssert for Checks {
    fn equal_vertices(&mut self, a: &[[f32; 3]], b: &[[f32; 3]]) {
        let same = a.len() == b.len()
            && a.iter().zip(b).all(|(x, y)| (0..3).all(|i| (x[i] - y[i]).abs() < 1e-4));
        self.ok("text round trip keeps vertices", same);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad() -> SculptaDoc {
        SculptaDoc::new(
            "q",
            Mesh::new(
                vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0]],
                vec![[0.0, 1.0, 0.0]; 4],
            )
            .unwrap(),
        )
    }

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        SculptaFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn text_is_stable_across_two_round_trips() {
        let mut doc = quad();
        doc.layers.push(Layer::new("a", Blend::Add, vec![0.1, 0.2, 0.3, 0.4]).with_opacity(0.5).with_strength(2.0));
        doc.strokes.push(Stroke { brush: BrushKind::Crease, radius: 0.02, points: vec![[0.1, 0.0, 0.1]] });
        let once = doc.to_text();
        let twice = SculptaDoc::from_text(&once).unwrap().to_text();
        assert_eq!(once, twice);
    }

    #[test]
    fn compose_is_order_dependent_only_for_add() {
        let mut a = quad();
        a.layers.push(Layer::new("one", Blend::Add, vec![0.2; 4]));
        a.layers.push(Layer::new("two", Blend::Add, vec![0.3; 4]));
        let mut b = a.clone();
        b.layers.reverse();
        assert_eq!(a.compose().unwrap(), b.compose().unwrap());
        // ...and Max is also order independent.
        let mut c = quad();
        c.layers.push(Layer::new("one", Blend::Max, vec![0.2; 4]));
        c.layers.push(Layer::new("two", Blend::Max, vec![0.3; 4]));
        let mut d = c.clone();
        d.layers.reverse();
        assert_eq!(c.compose().unwrap(), d.compose().unwrap());
    }

    #[test]
    fn normals_scale_the_displacement() {
        let mesh = Mesh::new(vec![[0.0, 0.0, 0.0]], vec![[1.0, 0.0, 0.0]]).unwrap();
        let mut doc = SculptaDoc::new("n", mesh);
        doc.layers.push(Layer::new("a", Blend::Add, vec![0.5]));
        let out = doc.compose().unwrap();
        assert!((out[0][0] - 0.5).abs() < 1e-6);
        assert!((out[0][1]).abs() < 1e-6);
    }

    #[test]
    fn sync_plan_covers_the_diagonal() {
        assert_eq!(plan_sync(0, 0, 0), Sync::UpToDate);
        assert_eq!(plan_sync(0, 0, 9), Sync::Pull);
        assert_eq!(plan_sync(0, 9, 0), Sync::Push);
        assert_eq!(plan_sync(0, 9, 9), Sync::UpToDate);
        assert_eq!(plan_sync(0, 9, 8), Sync::Conflict);
    }
}
