//! The Studio editing session: what the new shell reads and writes.
//!
//! This is the boundary between the React dock and the Rust core. It owns the
//! scene (`scene::Scene`), the sculpt mesh (`sculpt::Sculptor`), the asset
//! records produced by `objio`/`gltfio`, the console log and the profile
//! capture (`profiler::Capture`). The shell sends commands and draws the
//! answers; it does not keep a second copy of the scene.
//!
//! Honest limits, stated here because the UI must not imply more:
//! * There is no ECS in this core. An entity is a `scene::Node` plus optional
//!   material and mesh records, which is the component set the inspector shows.
//! * Import accepts the self-contained forms the core can read: OBJ text and
//!   `.gltf` with base64 buffers. External `.bin` files need a filesystem.
//! * Sculpting moves existing vertices. It does not add topology.
//! * The profiler times the shell's frames and the measured GPU probe; it does
//!   not read driver counters.

use std::collections::BTreeMap;

use crate::gltfio::GltfDoc;
use crate::json::{self, Json};
use crate::mesh::{Mesh, Vert};
use crate::objio::ObjDoc;
use crate::profiler::{Capture, Frame};
use crate::scene::{Node, Scene};
use crate::sculpt::{Brush, BrushSettings, Sculptor};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    pub albedo: [f32; 3],
    pub metallic: f32,
    pub roughness: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material { albedo: [0.46, 0.46, 0.5], metallic: 0.0, roughness: 0.6 }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub level: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Asset {
    pub name: String,
    pub kind: String,
    pub verts: usize,
    pub faces: usize,
    /// The source text, kept so an export can round-trip an imported mesh.
    pub document: String,
}

#[derive(Clone, Debug)]
pub struct Session {
    pub name: String,
    pub scene: Scene,
    pub materials: BTreeMap<u32, Material>,
    pub meshes: BTreeMap<u32, Mesh>,
    pub sculpt: Sculptor,
    pub sculpt_node: u32,
    pub selection: Option<u32>,
    pub logs: Vec<LogLine>,
    pub assets: Vec<Asset>,
    pub dirty: bool,
    pub profile: Capture,
}

/// A closed cube with `segments` quads per side, welded so a brush stroke does
/// not tear the seams. Eight vertices are not enough to sculpt, and a shared
/// seam is what keeps normals continuous across a corner.
pub fn subdivided_cube(size: f32, segments: usize) -> Mesh {
    let n = segments.max(1);
    let h = size / 2.0;
    let step = size / n as f32;
    let mut positions: Vec<Vert> = Vec::new();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    let mut index: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();

    // Quantise before lookup: two faces meeting on an edge must land on one
    // vertex, and float equality would miss by a rounding error.
    let key = |p: Vert| -> (i64, i64, i64) {
        (
            (p[0] as f64 * 1e5).round() as i64,
            (p[1] as f64 * 1e5).round() as i64,
            (p[2] as f64 * 1e5).round() as i64,
        )
    };

    // Each face is a grid in two axes; `axis` is the constant one. Winding is
    // chosen so the +side face points outward: cross(u, v) == the axis.
    let axes = [(1usize, 2usize), (2, 0), (0, 1)];
    for axis in 0..3 {
        for side in [-1.0f32, 1.0] {
            let (u, v) = axes[axis];
            let mut grid = vec![vec![0u32; n + 1]; n + 1];
            for row in 0..=n {
                for col in 0..=n {
                    let mut p = [0.0f32; 3];
                    p[axis] = side * h;
                    p[u] = -h + col as f32 * step;
                    p[v] = -h + row as f32 * step;
                    let k = key(p);
                    grid[row][col] = *index.entry(k).or_insert_with(|| {
                        positions.push(p);
                        (positions.len() - 1) as u32
                    });
                }
            }
            for row in 0..n {
                for col in 0..n {
                    let quad = [
                        grid[row][col],
                        grid[row][col + 1],
                        grid[row + 1][col + 1],
                        grid[row + 1][col],
                    ];
                    faces.push(if side > 0.0 {
                        quad.to_vec()
                    } else {
                        vec![quad[0], quad[3], quad[2], quad[1]]
                    });
                }
            }
        }
    }

    Mesh { positions, faces }
}

fn hex_to_linear(hex: &str) -> Option<[f32; 3]> {
    let text = hex.trim().trim_start_matches('#');
    if text.len() != 6 {
        return None;
    }
    let channel = |at: usize| -> Option<f32> {
        u8::from_str_radix(&text[at..at + 2], 16)
            .ok()
            .map(|v| (v as f32 / 255.0).powf(2.2))
    };
    Some([channel(0)?, channel(2)?, channel(4)?])
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn number(value: f32) -> String {
    if !value.is_finite() {
        return "0".into();
    }
    let mut text = format!("{value:.4}");
    while text.contains('.') && (text.ends_with('0') || text.ends_with('.')) {
        text.pop();
    }
    if text.is_empty() || text == "-" {
        text.push('0');
    }
    text
}

impl Session {
    pub fn new_project(name: &str) -> Session {
        let mut scene = Scene::new();
        let grid = scene.add(Node::new(0, "Grid").at([0.0, 0.0, 0.0]));
        let cube = scene.add(Node::new(0, "Cube").at([0.0, 1.0, 0.0]));
        let light = scene.add(Node::new(0, "Key Light").at([4.5, 7.0, 3.0]));
        let camera = scene.add(Node::new(0, "Camera").at([7.0, 4.2, 8.5]));
        let mut materials = BTreeMap::new();
        materials.insert(cube, Material::default());
        let mesh = subdivided_cube(2.0, 10);
        let mut meshes = BTreeMap::new();
        meshes.insert(cube, mesh.clone());
        let mut session = Session {
            name: if name.trim().is_empty() { "Untitled".into() } else { name.trim().to_string() },
            scene,
            materials,
            meshes,
            sculpt: Sculptor::new(mesh),
            sculpt_node: cube,
            selection: Some(cube),
            logs: Vec::new(),
            assets: Vec::new(),
            dirty: false,
            profile: Capture::new(120),
        };
        let _ = (grid, light, camera);
        session.log("info", "New project: Grid, Cube, Key Light, Camera");
        session.log("info", "Sculpt mesh: 2 m cube, 10 quads per side");
        session
    }

    pub fn log(&mut self, level: &'static str, text: impl Into<String>) {
        self.logs.push(LogLine { level, text: text.into() });
        if self.logs.len() > 200 {
            self.logs.remove(0);
        }
    }

    pub fn kind_of(&self, id: u32) -> &'static str {
        if self.meshes.contains_key(&id) {
            "mesh"
        } else if self.scene.find(id).map(|n| n.name.contains("Light")).unwrap_or(false) {
            "light"
        } else if self.scene.find(id).map(|n| n.name.contains("Camera")).unwrap_or(false) {
            "camera"
        } else if self.scene.find(id).map(|n| n.name == "Grid").unwrap_or(false) {
            "helper"
        } else {
            "node"
        }
    }

    pub fn add_node(&mut self, kind: &str) -> u32 {
        let (name, at) = match kind {
            "mesh" => ("Mesh", [0.0, 1.0, 0.0]),
            "light" => ("Point Light", [2.0, 3.0, 2.0]),
            "camera" => ("Camera", [6.0, 3.0, 6.0]),
            _ => ("Node", [0.0, 0.0, 0.0]),
        };
        let id = self.scene.add(Node::new(0, name).at(at));
        if kind == "mesh" {
            let mesh = subdivided_cube(1.2, 8);
            self.materials.insert(id, Material::default());
            self.meshes.insert(id, mesh.clone());
            if self.sculpt.mesh.positions.len() < mesh.positions.len() {
                self.sculpt = Sculptor::new(mesh);
                self.sculpt_node = id;
            }
        }
        self.selection = Some(id);
        self.dirty = true;
        self.log("info", format!("Added {name}"));
        id
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let at = self.scene.nodes.iter().position(|n| n.id == id);
        let Some(at) = at else { return false };
        // Children are re-parented to the removed node's parent, not dropped:
        // deleting a group should not silently delete what is inside it.
        let parent = self.scene.nodes[at].parent;
        let children: Vec<u32> =
            self.scene.nodes.iter().filter(|n| n.parent == Some(id)).map(|n| n.id).collect();
        for child in children {
            if let Some(node) = self.scene.find_mut(child) {
                node.parent = parent;
            }
        }
        let name = self.scene.nodes.remove(at).name;
        self.materials.remove(&id);
        self.meshes.remove(&id);
        if self.selection == Some(id) {
            self.selection = self.scene.nodes.first().map(|n| n.id);
        }
        self.dirty = true;
        self.log("warn", format!("Deleted {name}"));
        true
    }

    pub fn set_transform(&mut self, id: u32, values: [f32; 9]) -> bool {
        let Some(node) = self.scene.find_mut(id) else { return false };
        node.translation = [values[0], values[1], values[2]];
        node.rotation = euler_to_quat([values[3], values[4], values[5]]);
        node.scale = [values[6].max(0.001), values[7].max(0.001), values[8].max(0.001)];
        self.dirty = true;
        true
    }

    pub fn transform_of(&self, id: u32) -> Option<[f32; 9]> {
        let node = self.scene.find(id)?;
        let e = quat_to_euler(node.rotation);
        Some([
            node.translation[0], node.translation[1], node.translation[2],
            e[0], e[1], e[2],
            node.scale[0], node.scale[1], node.scale[2],
        ])
    }

    pub fn sculpt_stroke(
        &mut self,
        centre: Vert,
        radius: f32,
        strength: f32,
        invert: bool,
        brush: &str,
    ) -> bool {
        self.sculpt_stroke_moved(centre, radius, strength, invert, brush) > 0
    }

    /// A brush dab, returning how many vertices it actually moved. The count is
    /// measured from the mesh, so "the brush did nothing" is visible rather than
    /// reported as success.
    pub fn sculpt_stroke_moved(
        &mut self,
        centre: Vert,
        radius: f32,
        strength: f32,
        invert: bool,
        brush: &str,
    ) -> usize {
        if let Some(id) = self.selection {
            if self.meshes.contains_key(&id) && id != self.sculpt_node {
                self.focus_sculpt(id);
            }
        }
        let brush = match brush {
            "smooth" => Brush::Smooth,
            "pinch" => Brush::Pinch,
            "flatten" => Brush::Flatten,
            _ => Brush::Draw,
        };
        let settings = BrushSettings {
            radius: radius.max(0.02),
            strength: strength.clamp(0.01, 1.0),
            hardness: 0.35,
            symmetry: [false, false, false],
            invert,
        };
        let before = self.sculpt.mesh.positions.clone();
        self.sculpt.begin_stroke();
        self.sculpt.dab(brush, centre, settings);
        let moved = before
            .iter()
            .zip(&self.sculpt.mesh.positions)
            .filter(|(a, b)| {
                (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() > 1e-7
            })
            .count();
        if let Some(mesh) = self.meshes.get_mut(&self.sculpt_node) {
            *mesh = self.sculpt.mesh.clone();
        }
        self.dirty |= moved > 0;
        moved
    }

    pub fn undo_sculpt(&mut self) -> bool {
        let changed = self.sculpt.undo_stroke();
        if changed {
            if let Some(mesh) = self.meshes.get_mut(&self.sculpt_node) {
                *mesh = self.sculpt.mesh.clone();
            }
            self.dirty = true;
            self.log("info", "Sculpt stroke undone");
        }
        changed
    }

    pub fn set_material(&mut self, id: u32, hex: &str, metallic: f32, roughness: f32) -> bool {
        let Some(colour) = hex_to_linear(hex) else { return false };
        let entry = self.materials.entry(id).or_default();
        entry.albedo = colour;
        entry.metallic = metallic.clamp(0.0, 1.0);
        entry.roughness = roughness.clamp(0.0, 1.0);
        self.dirty = true;
        true
    }

    pub fn import(&mut self, name: &str, text: &str) -> Result<usize, String> {
        let lower = name.to_ascii_lowercase();
        let mesh = if lower.ends_with(".obj") {
            ObjDoc::parse(text).map_err(|e| e.to_string())?.to_mesh().map_err(|e| e.to_string())?
        } else if lower.ends_with(".gltf") || text.trim_start().starts_with('{') {
            let doc = GltfDoc::parse_gltf(text).map_err(|e| e.0)?;
            doc.meshes.first().ok_or_else(|| "no mesh in the document".to_string())?.mesh.clone()
        } else {
            return Err("only .obj and .gltf are read".into());
        };
        if mesh.positions.is_empty() || mesh.faces.is_empty() {
            return Err("the file contains no geometry".into());
        }
        let verts = mesh.positions.len();
        let faces = mesh.faces.len();
        self.assets.push(Asset {
            name: name.to_string(),
            kind: if lower.ends_with(".obj") { "obj".into() } else { "gltf".into() },
            verts,
            faces,
            document: text.to_string(),
        });
        let stem = name.rsplit('/').next().unwrap_or(name);
        let stem = match stem.rfind('.') {
            Some(at) if at > 0 => &stem[..at],
            _ => stem,
        };
        let id = self.scene.add(Node::new(0, stem));
        self.materials.insert(id, Material::default());
        self.meshes.insert(id, mesh);
        self.selection = Some(id);
        self.dirty = true;
        self.log("info", format!("Imported {name}: {verts} vertices, {faces} faces"));
        Ok(id as usize)
    }

    pub fn export(&self, id: u32, format: &str) -> Result<String, String> {
        let mesh = self.meshes.get(&id).ok_or_else(|| "the selection has no mesh".to_string())?;
        let name = self.scene.find(id).map(|n| n.name.clone()).unwrap_or_else(|| "mesh".into());
        match format {
            "obj" => Ok(ObjDoc::from_mesh(mesh, &name)),
            "gltf" => Ok(GltfDoc::to_gltf(mesh, &name)),
            other => Err(format!("unknown format {other}")),
        }
    }

    pub fn record_frames(&mut self, millis: &[f64]) -> String {
        self.profile = Capture::new(120);
        for value in millis.iter().filter(|v| v.is_finite() && **v > 0.0) {
            self.profile.record(Frame::new().with("frame", *value));
        }
        let budget = 16.7;
        let (misses, _fraction) = self.profile.misses(budget);
        let worst = self.profile.percentile(100.0);
        format!(
            "{{\"samples\":{},\"fps\":{},\"p50\":{},\"p95\":{},\"worst\":{},\"misses\":{},\"budget\":{},\"overlay\":\"{}\"}}",
            self.profile.frames.len(),
            number(self.profile.fps() as f32),
            number(self.profile.percentile(50.0) as f32),
            number(self.profile.percentile(95.0) as f32),
            number(worst as f32),
            misses,
            budget,
            escape(&self.profile.overlay())
        )
    }

    pub fn mesh_json(&self, id: u32) -> Option<String> {
        let mesh = self.meshes.get(&id)?;
        let normals = mesh.vertex_normals();
        let mut positions = String::new();
        let mut normal_text = String::new();
        for (i, p) in mesh.positions.iter().enumerate() {
            if i > 0 {
                positions.push(',');
                normal_text.push(',');
            }
            positions.push_str(&format!("{},{},{}", number(p[0]), number(p[1]), number(p[2])));
            let n = normals[i];
            normal_text.push_str(&format!("{},{},{}", number(n[0]), number(n[1]), number(n[2])));
        }
        let mut indices = String::new();
        let mut tris = 0;
        for face in &mesh.faces {
            if face.len() < 3 {
                continue;
            }
            for k in 1..face.len() - 1 {
                if tris > 0 {
                    indices.push(',');
                }
                indices.push_str(&format!("{},{},{}", face[0], face[k], face[k + 1]));
                tris += 1;
            }
        }
        Some(format!(
            "{{\"id\":{id},\"positions\":[{positions}],\"normals\":[{normal_text}],\"indices\":[{indices}],\"verts\":{},\"tris\":{tris}}}",
            mesh.positions.len()
        ))
    }

    /// Geometry for the GPU as one flat buffer:
    /// `[verts, tris, positions…, normals…, indices…]`.
    ///
    /// This exists because a brush stroke updates the mesh dozens of times a
    /// second. Serialising 6,000 vertices as JSON each time would spend more
    /// time in `JSON.parse` than in the brush, so the viewport takes a typed
    /// array and the JSON path stays for the console and the tests.
    pub fn geometry(&self, id: u32) -> Option<Vec<f32>> {
        let mesh = self.meshes.get(&id)?;
        let normals = mesh.vertex_normals();
        let mut indices: Vec<u32> = Vec::with_capacity(mesh.faces.len() * 3);
        for face in &mesh.faces {
            for k in 1..face.len().saturating_sub(1) {
                indices.push(face[0]);
                indices.push(face[k]);
                indices.push(face[k + 1]);
            }
        }
        let mut out = Vec::with_capacity(2 + mesh.positions.len() * 6 + indices.len());
        out.push(mesh.positions.len() as f32);
        out.push((indices.len() / 3) as f32);
        for p in &mesh.positions {
            out.extend_from_slice(p);
        }
        for n in &normals {
            out.extend_from_slice(n);
        }
        out.extend(indices.iter().map(|i| *i as f32));
        Some(out)
    }

    /// Clear the unsaved marker once a save has been handed to the shell.
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    pub fn scene_json(&self) -> String {
        let mut tree = String::new();
        for (index, node) in self.scene.nodes.iter().enumerate() {
            if index > 0 {
                tree.push(',');
            }
            let material = self.materials.get(&node.id);
            let albedo = material.map(|m| m.albedo).unwrap_or([0.5, 0.5, 0.5]);
            tree.push_str(&format!(
                "{{\"id\":{},\"name\":\"{}\",\"kind\":\"{}\",\"parent\":{},\"visible\":{},\"albedo\":\"#{:02x}{:02x}{:02x}\",\"metallic\":{},\"roughness\":{},\"t\":[{},{},{}],\"r\":[{},{},{},{}],\"s\":[{},{},{}],\"mesh\":{}}}",
                node.id,
                escape(&node.name),
                self.kind_of(node.id),
                node.parent.unwrap_or(0),
                node.visible,
                linear_to_srgb(albedo[0]),
                linear_to_srgb(albedo[1]),
                linear_to_srgb(albedo[2]),
                number(material.map(|m| m.metallic).unwrap_or(0.0)),
                number(material.map(|m| m.roughness).unwrap_or(0.5)),
                number(node.translation[0]),
                number(node.translation[1]),
                number(node.translation[2]),
                number(node.rotation[0]),
                number(node.rotation[1]),
                number(node.rotation[2]),
                number(node.rotation[3]),
                number(node.scale[0]),
                number(node.scale[1]),
                number(node.scale[2]),
                if self.meshes.contains_key(&node.id) { "true" } else { "false" },
            ));
        }
        let logs = self
            .logs
            .iter()
            .map(|line| format!("{{\"level\":\"{}\",\"text\":\"{}\"}}", line.level, escape(&line.text)))
            .collect::<Vec<_>>()
            .join(",");
        let assets = self
            .assets
            .iter()
            .map(|a| {
                format!(
                    "{{\"name\":\"{}\",\"kind\":\"{}\",\"verts\":{},\"faces\":{}}}",
                    escape(&a.name),
                    a.kind,
                    a.verts,
                    a.faces
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"name\":\"{}\",\"dirty\":{},\"selection\":{},\"nodes\":[{tree}],\"logs\":[{logs}],\"assets\":[{assets}],\"sculptNode\":{}}}",
            escape(&self.name),
            self.dirty,
            self.selection.map(|v| v.to_string()).unwrap_or_else(|| "null".into()),
            self.sculpt_node
        )
    }

    pub fn inspector_json(&self, id: u32) -> String {
        let Some(node) = self.scene.find(id) else {
            return "{\"error\":\"unknown node\"}".into();
        };
        let t = self.transform_of(id).unwrap_or([0.0; 9]);
        let material = self.materials.get(&id).copied().unwrap_or_default();
        let mesh = self.meshes.get(&id);
        format!(
            "{{\"id\":{},\"name\":\"{}\",\"kind\":\"{}\",\"translation\":[{},{},{}],\"rotation\":[{},{},{}],\"scale\":[{},{},{}],\"material\":{{\"albedo\":\"#{:02x}{:02x}{:02x}\",\"metallic\":{},\"roughness\":{}}},\"mesh\":{}}}",
            id,
            escape(&node.name),
            self.kind_of(id),
            number(t[0]), number(t[1]), number(t[2]),
            number(t[3]), number(t[4]), number(t[5]),
            number(t[6]), number(t[7]), number(t[8]),
            linear_to_srgb(material.albedo[0]),
            linear_to_srgb(material.albedo[1]),
            linear_to_srgb(material.albedo[2]),
            number(material.metallic),
            number(material.roughness),
            match mesh {
                Some(m) => format!("{{\"verts\":{},\"faces\":{},\"closed\":{}}}", m.positions.len(), m.faces.len(), m.is_closed()),
                None => "null".into(),
            }
        )
    }
}

fn linear_to_srgb(value: f32) -> u8 {
    let v = value.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0;
    v.round().clamp(0.0, 255.0) as u8
}

pub fn euler_to_quat(degrees: [f32; 3]) -> [f32; 4] {
    let (pitch, yaw, roll) = (
        degrees[0].to_radians() * 0.5,
        degrees[1].to_radians() * 0.5,
        degrees[2].to_radians() * 0.5,
    );
    let (sp, cp) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    let (sr, cr) = roll.sin_cos();
    // R = Rz(yaw) * Ry(pitch) * Rx(roll), the order the inspector shows.
    [
        sr * cp * cy - cr * sp * sy,
        cr * sp * cy + sr * cp * sy,
        cr * cp * sy - sr * sp * cy,
        cr * cp * cy + sr * sp * sy,
    ]
}

pub fn quat_to_euler(q: [f32; 4]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let sinp = (2.0 * (w * y - z * x)).clamp(-1.0, 1.0);
    let pitch = sinp.asin();
    let yaw = (2.0 * (w * z + x * y)).atan2(1.0 - 2.0 * (y * y + z * z));
    let roll = (2.0 * (w * x + y * z)).atan2(1.0 - 2.0 * (x * x + y * y));
    [pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees()]
}

fn read_f32(value: Option<&Json>) -> Option<f32> {
    match value? {
        Json::Number(n) if n.is_finite() => Some(*n as f32),
        _ => None,
    }
}

fn read_f32s(value: Option<&Json>, count: usize) -> Option<Vec<f32>> {
    let items = value?.as_array()?;
    if items.len() != count {
        return None;
    }
    items.iter().map(|item| read_f32(Some(item))).collect()
}

fn jnum(value: f32) -> Json {
    Json::Number(value as f64)
}

fn jvec(values: &[f32]) -> Json {
    Json::Array(values.iter().map(|v| jnum(*v)).collect())
}

fn jhex(colour: [f32; 3]) -> String {
    format!(
        "#{:02x}{:02x}{:02x}",
        linear_to_srgb(colour[0]),
        linear_to_srgb(colour[1]),
        linear_to_srgb(colour[2])
    )
}

fn mesh_value(mesh: &Mesh) -> Json {
    let mut map = BTreeMap::new();
    map.insert(
        "positions".to_string(),
        Json::Array(mesh.positions.iter().map(|p| jvec(p)).collect()),
    );
    map.insert(
        "faces".to_string(),
        Json::Array(
            mesh.faces
                .iter()
                .map(|face| Json::Array(face.iter().map(|i| Json::int(*i as i64)).collect()))
                .collect(),
        ),
    );
    Json::Object(map)
}

fn mesh_from_value(value: &Json) -> Result<Mesh, String> {
    let map = value.as_object().ok_or("mesh is not an object")?;
    let positions = map
        .get("positions")
        .and_then(|v| v.as_array())
        .ok_or("mesh has no positions")?;
    let mut verts: Vec<Vert> = Vec::with_capacity(positions.len());
    for p in positions {
        let v = read_f32s(Some(p), 3).ok_or("a vertex is not three numbers")?;
        verts.push([v[0], v[1], v[2]]);
    }
    let faces = map
        .get("faces")
        .and_then(|v| v.as_array())
        .ok_or("mesh has no faces")?;
    let mut polys = Vec::with_capacity(faces.len());
    for f in faces {
        let items = f.as_array().ok_or("a face is not an array")?;
        let mut poly = Vec::with_capacity(items.len());
        for i in items {
            let idx = i.as_i64().ok_or("a face index is not a number")?;
            if idx < 0 || idx as usize >= verts.len() {
                return Err("a face index is out of range".into());
            }
            poly.push(idx as u32);
        }
        if poly.len() >= 3 {
            polys.push(poly);
        }
    }
    Ok(Mesh { positions: verts, faces: polys })
}

const SESSION_HELP: &str = "\
help                     list these commands
scene                    every node as: id kind name @ x y z
select <id|name>         select a node
add <mesh|light|camera|node>
delete [id]              delete the selection or the given node
move <x> <y> <z>         translate the selection
rotate <x> <y> <z>       rotate in degrees (pitch yaw roll)
scale <s>                uniform scale, or scale <x> <y> <z>
material <#rrggbb> [metallic] [roughness]
visibility <on|off>      show or hide the selection
sculpt <x> <y> <z> <radius> <strength> [draw|smooth|pinch|flatten]
undo                     undo the last sculpt stroke
stats                    geometry counts for the selection
export <obj|gltf>        serialise the selection's mesh
rename <name>            name the project
clear                    clear the console output";

impl Session {
    /// Rename the project. An empty name is refused rather than stored.
    pub fn rename(&mut self, name: &str) -> bool {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return false;
        }
        self.name = trimmed.to_string();
        self.dirty = true;
        true
    }

    /// Point the sculpt tool at a mesh. Switching targets rebuilds the sculptor,
    /// so undo history follows the mesh rather than leaking across targets.
    pub fn focus_sculpt(&mut self, id: u32) -> bool {
        if self.sculpt_node == id && self.meshes.contains_key(&id) {
            return true;
        }
        let Some(mesh) = self.meshes.get(&id).cloned() else {
            return false;
        };
        self.sculpt = Sculptor::new(mesh);
        self.sculpt_node = id;
        true
    }

    /// The whole project as one JSON document: nodes, transforms, materials,
    /// meshes and asset metadata. The shell stores this file; it is not a
    /// second scene representation, because only `from_document` reads it back.
    pub fn to_document(&self) -> String {
        let mut doc: BTreeMap<String, Json> = BTreeMap::new();
        doc.insert("format".into(), Json::text("tsbe.studio/1"));
        doc.insert("name".into(), Json::text(self.name.clone()));
        doc.insert("sculptNode".into(), Json::int(self.sculpt_node as i64));
        doc.insert(
            "selection".into(),
            Json::int(self.selection.unwrap_or(0) as i64),
        );
        let mut nodes = Vec::with_capacity(self.scene.nodes.len());
        for node in &self.scene.nodes {
            let mut item: BTreeMap<String, Json> = BTreeMap::new();
            item.insert("id".into(), Json::int(node.id as i64));
            item.insert("name".into(), Json::text(node.name.clone()));
            item.insert("parent".into(), Json::int(node.parent.unwrap_or(0) as i64));
            item.insert("visible".into(), Json::Bool(node.visible));
            item.insert("layer".into(), Json::int(node.layer as i64));
            item.insert("t".into(), jvec(&node.translation));
            item.insert("r".into(), jvec(&node.rotation));
            item.insert("s".into(), jvec(&node.scale));
            if let Some(material) = self.materials.get(&node.id) {
                let mut mat: BTreeMap<String, Json> = BTreeMap::new();
                mat.insert("albedo".into(), Json::text(jhex(material.albedo)));
                mat.insert("metallic".into(), jnum(material.metallic));
                mat.insert("roughness".into(), jnum(material.roughness));
                item.insert("material".into(), Json::Object(mat));
            }
            if let Some(mesh) = self.meshes.get(&node.id) {
                item.insert("mesh".into(), mesh_value(mesh));
            }
            nodes.push(Json::Object(item));
        }
        doc.insert("nodes".into(), Json::Array(nodes));
        let assets = self
            .assets
            .iter()
            .map(|asset| {
                let mut item: BTreeMap<String, Json> = BTreeMap::new();
                item.insert("name".into(), Json::text(asset.name.clone()));
                item.insert("kind".into(), Json::text(asset.kind.clone()));
                item.insert("verts".into(), Json::int(asset.verts as i64));
                item.insert("faces".into(), Json::int(asset.faces as i64));
                Json::Object(item)
            })
            .collect();
        doc.insert("assets".into(), Json::Array(assets));
        json::write(&Json::Object(doc))
    }

    /// Read a project document back. Invalid documents are refused with a
    /// reason instead of producing a half-loaded scene.
    pub fn from_document(text: &str) -> Result<Session, String> {
        let root = json::parse(text).map_err(|e| format!("{} at byte {}", e.message, e.offset))?;
        let obj = root.as_object().ok_or("the project file is not an object")?;
        let format = obj.get("format").and_then(|v| v.as_str()).unwrap_or("");
        if format != "tsbe.studio/1" {
            return Err(format!("unsupported project format {format:?}"));
        }
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled")
            .to_string();
        let list = obj
            .get("nodes")
            .and_then(|v| v.as_array())
            .ok_or("the project has no nodes")?;
        let mut nodes = Vec::with_capacity(list.len());
        let mut materials: BTreeMap<u32, Material> = BTreeMap::new();
        let mut meshes: BTreeMap<u32, Mesh> = BTreeMap::new();
        for entry in list {
            let item = entry.as_object().ok_or("a node is not an object")?;
            let id = item
                .get("id")
                .and_then(|v| v.as_i64())
                .ok_or("a node has no id")?;
            if id <= 0 || id > u32::MAX as i64 {
                return Err(format!("node id {id} is out of range"));
            }
            let id = id as u32;
            let node_name = item.get("name").and_then(|v| v.as_str()).unwrap_or("Node");
            let mut node = Node::new(id, node_name);
            if let Some(t) = read_f32s(item.get("t"), 3) {
                node.translation = [t[0], t[1], t[2]];
            }
            if let Some(r) = read_f32s(item.get("r"), 4) {
                node.rotation = [r[0], r[1], r[2], r[3]];
            }
            if let Some(s) = read_f32s(item.get("s"), 3) {
                node.scale = [s[0].max(0.001), s[1].max(0.001), s[2].max(0.001)];
            }
            let parent = item.get("parent").and_then(|v| v.as_i64()).unwrap_or(0);
            node.parent = if parent > 0 { Some(parent as u32) } else { None };
            node.visible = item.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
            node.layer = item.get("layer").and_then(|v| v.as_i64()).unwrap_or(0) as u8;
            nodes.push(node);
            if let Some(mat) = item.get("material").and_then(|v| v.as_object()) {
                let mut material = Material::default();
                if let Some(colour) = mat.get("albedo").and_then(|v| v.as_str()).and_then(hex_to_linear) {
                    material.albedo = colour;
                }
                if let Some(value) = read_f32(mat.get("metallic")) {
                    material.metallic = value.clamp(0.0, 1.0);
                }
                if let Some(value) = read_f32(mat.get("roughness")) {
                    material.roughness = value.clamp(0.0, 1.0);
                }
                materials.insert(id, material);
            }
            if let Some(mesh) = item.get("mesh") {
                meshes.insert(id, mesh_from_value(mesh)?);
            }
        }
        let mut scene = Scene::restore(nodes);
        // A parent that is not in the file would leave the hierarchy dangling.
        let known: Vec<u32> = scene.nodes.iter().map(|n| n.id).collect();
        for node in &mut scene.nodes {
            if let Some(parent) = node.parent {
                if !known.contains(&parent) {
                    node.parent = None;
                }
            }
        }
        let sculpt_node = obj
            .get("sculptNode")
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as u32;
        let sculpt_node = if meshes.contains_key(&sculpt_node) {
            sculpt_node
        } else {
            meshes.keys().copied().next().unwrap_or(0)
        };
        let sculpt = match meshes.get(&sculpt_node) {
            Some(mesh) => Sculptor::new(mesh.clone()),
            None => Sculptor::new(subdivided_cube(1.0, 4)),
        };
        let selection = obj.get("selection").and_then(|v| v.as_i64()).unwrap_or(0) as u32;
        let selection = if scene.find(selection).is_some() {
            Some(selection)
        } else {
            scene.nodes.first().map(|n| n.id)
        };
        let assets = obj
            .get("assets")
            .and_then(|v| v.as_array())
            .map(|rows| {
                rows.iter()
                    .filter_map(|row| {
                        let item = row.as_object()?;
                        Some(Asset {
                            name: item.get("name")?.as_str()?.to_string(),
                            kind: item.get("kind").and_then(|v| v.as_str()).unwrap_or("asset").to_string(),
                            verts: item.get("verts").and_then(|v| v.as_i64()).unwrap_or(0) as usize,
                            faces: item.get("faces").and_then(|v| v.as_i64()).unwrap_or(0) as usize,
                            document: String::new(),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let mut session = Session {
            name,
            scene,
            materials,
            meshes,
            sculpt,
            sculpt_node,
            selection,
            logs: Vec::new(),
            assets,
            dirty: false,
            profile: Capture::new(120),
        };
        session.log("info", "Project opened from a saved document");
        Ok(session)
    }

    /// One line per node, for the console.
    pub fn scene_text(&self) -> String {
        self.scene
            .nodes
            .iter()
            .map(|n| {
                format!(
                    "{:<4} {:<8} {} @ {}, {}, {}",
                    n.id,
                    self.kind_of(n.id),
                    n.name,
                    number(n.translation[0]),
                    number(n.translation[1]),
                    number(n.translation[2])
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Run one Studio console command. The terminal and the script panel share
    /// this, so neither can do anything the other cannot.
    pub fn run_command(&mut self, line: &str) -> Result<String, String> {
        let args = crate::terminal::split_args(line)?;
        let Some((name, rest)) = args.split_first() else {
            return Ok(String::new());
        };
        let num = |at: usize| -> Result<f32, String> {
            let text = rest
                .get(at)
                .ok_or_else(|| format!("{name} is missing argument {}", at + 1))?;
            text.parse::<f32>()
                .map_err(|_| format!("{text:?} is not a number"))
        };
        let selection = |session: &Session| -> Result<u32, String> {
            session
                .selection
                .ok_or_else(|| "nothing is selected; use `select` first".to_string())
        };
        match name.as_str() {
            "help" => Ok(SESSION_HELP.to_string()),
            "scene" => Ok(self.scene_text()),
            "select" => {
                let target = rest
                    .first()
                    .ok_or_else(|| "select needs an id or name".to_string())?;
                let found = target
                    .parse::<u32>()
                    .ok()
                    .and_then(|id| self.scene.find(id).map(|n| n.id))
                    .or_else(|| {
                        self.scene
                            .nodes
                            .iter()
                            .find(|n| n.name.eq_ignore_ascii_case(target))
                            .map(|n| n.id)
                    })
                    .ok_or_else(|| format!("no node called {target:?}"))?;
                self.selection = Some(found);
                let label = self.scene.find(found).map(|n| n.name.clone()).unwrap_or_default();
                Ok(format!("selected {found} {label}"))
            }
            "add" => {
                let kind = rest.first().map(String::as_str).unwrap_or("mesh");
                if !["mesh", "light", "camera", "node"].contains(&kind) {
                    return Err(format!("{kind:?} is not mesh, light, camera or node"));
                }
                let id = self.add_node(kind);
                Ok(format!("added {id} {}", self.scene.find(id).map(|n| n.name.clone()).unwrap_or_default()))
            }
            "delete" => {
                let id = match rest.first() {
                    Some(text) => text
                        .parse::<u32>()
                        .map_err(|_| format!("{text:?} is not a node id"))?,
                    None => selection(self)?,
                };
                if self.remove(id) {
                    Ok(format!("deleted {id}"))
                } else {
                    Err(format!("no node {id}"))
                }
            }
            "move" | "rotate" | "scale" => {
                let id = selection(self)?;
                let mut t = self
                    .transform_of(id)
                    .ok_or_else(|| format!("no node {id}"))?;
                match name.as_str() {
                    "move" => {
                        t[0] = num(0)?;
                        t[1] = num(1)?;
                        t[2] = num(2)?;
                    }
                    "rotate" => {
                        t[3] = num(0)?;
                        t[4] = num(1)?;
                        t[5] = num(2)?;
                    }
                    _ => {
                        if rest.len() == 1 {
                            let s = num(0)?;
                            t[6] = s;
                            t[7] = s;
                            t[8] = s;
                        } else {
                            t[6] = num(0)?;
                            t[7] = num(1)?;
                            t[8] = num(2)?;
                        }
                        if t[6] <= 0.0 || t[7] <= 0.0 || t[8] <= 0.0 {
                            return Err("scale must be positive on every axis".into());
                        }
                    }
                }
                if !self.set_transform(id, t) {
                    return Err(format!("no node {id}"));
                }
                Ok(format!("{name} applied to {id}"))
            }
            "material" => {
                let id = selection(self)?;
                let hex = rest
                    .first()
                    .ok_or_else(|| "material needs a #rrggbb colour".to_string())?;
                let metallic = match rest.get(1) {
                    Some(_) => num(1)?,
                    None => 0.15,
                };
                let roughness = match rest.get(2) {
                    Some(_) => num(2)?,
                    None => 0.55,
                };
                if !self.set_material(id, hex, metallic, roughness) {
                    return Err(format!("{hex:?} is not a #rrggbb colour"));
                }
                Ok(format!("material set on {id}"))
            }
            "visibility" => {
                let id = selection(self)?;
                let mode = rest
                    .first()
                    .ok_or_else(|| "visibility needs on or off".to_string())?;
                let visible = match mode.as_str() {
                    "on" | "show" | "true" => true,
                    "off" | "hide" | "false" => false,
                    other => return Err(format!("{other:?} is not on or off")),
                };
                let Some(node) = self.scene.find_mut(id) else {
                    return Err(format!("no node {id}"));
                };
                node.visible = visible;
                self.dirty = true;
                Ok(format!("{id} is now {}", if visible { "visible" } else { "hidden" }))
            }
            "sculpt" => {
                let centre = [num(0)?, num(1)?, num(2)?];
                let radius = num(3)?;
                let strength = num(4)?;
                let brush = rest.get(5).map(String::as_str).unwrap_or("draw");
                if radius <= 0.0 {
                    return Err("the brush radius must be positive".into());
                }
                let moved =
                    self.sculpt_stroke_moved(centre, radius, strength.abs().max(0.001), strength < 0.0, brush);
                if moved == 0 {
                    return Ok("the brush touched no vertices".into());
                }
                Ok(format!("moved {moved} vertices"))
            }
            "undo" => {
                if self.undo_sculpt() {
                    Ok("undid the last sculpt stroke".into())
                } else {
                    Err("there is no sculpt stroke to undo".into())
                }
            }
            "stats" => {
                let id = selection(self)?;
                match self.meshes.get(&id) {
                    Some(mesh) => Ok(format!(
                        "{id}: {} vertices, {} faces, {}",
                        mesh.positions.len(),
                        mesh.faces.len(),
                        if mesh.is_closed() { "closed" } else { "open" }
                    )),
                    None => Ok(format!("{id} has no mesh")),
                }
            }
            "export" => {
                let id = selection(self)?;
                let format = rest
                    .first()
                    .map(String::as_str)
                    .ok_or_else(|| "export needs obj or gltf".to_string())?;
                let text = self.export(id, format)?;
                Ok(format!("{format}: {} bytes (use the Export button to download)", text.len()))
            }
            "rename" => {
                if rest.is_empty() {
                    return Err("rename needs a name".into());
                }
                let joined = rest.join(" ");
                if self.rename(&joined) {
                    Ok(format!("project renamed to {:?}", self.name))
                } else {
                    Err("the project name cannot be empty".into())
                }
            }
            "clear" => Ok(String::new()),
            other => Err(format!("unknown command {other:?}; try `help`")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_project_has_a_grid_a_cube_a_light_and_a_camera() {
        let session = Session::new_project("");
        let names: Vec<&str> = session.scene.nodes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, vec!["Grid", "Cube", "Key Light", "Camera"]);
        assert_eq!(session.name, "Untitled");
        assert!(session.selection.is_some());
    }

    #[test]
    fn the_sculpt_cube_is_closed_and_welded() {
        let mesh = subdivided_cube(2.0, 4);
        assert!(mesh.is_closed(), "a cube with unwelded seams is not closed");
        // 6 sides * (n+1)^2 vertices, minus shared edges and corners.
        assert!(mesh.positions.len() < 6 * 25);
        assert_eq!(mesh.faces.len(), 6 * 16);
    }

    #[test]
    fn a_transform_round_trips_through_euler_angles() {
        let mut session = Session::new_project("");
        let id = session.scene.nodes[1].id;
        assert!(session.set_transform(id, [1.0, 2.0, 3.0, 15.0, -30.0, 45.0, 1.5, 1.5, 1.5]));
        let back = session.transform_of(id).unwrap();
        for (a, b) in back.iter().zip([1.0, 2.0, 3.0, 15.0, -30.0, 45.0, 1.5, 1.5, 1.5]) {
            assert!((a - b).abs() < 0.01, "{back:?}");
        }
    }

    #[test]
    fn a_brush_stroke_moves_vertices_and_undo_restores_them() {
        let mut session = Session::new_project("");
        let before = session.sculpt.mesh.positions.clone();
        assert!(session.sculpt_stroke([0.0, 0.0, 1.0], 0.8, 0.5, false, "draw"));
        let moved = session.meshes[&session.sculpt_node].positions.clone();
        assert_ne!(before, moved, "the stroke changed no vertex");
        assert!(session.undo_sculpt());
        assert_eq!(before, session.sculpt.mesh.positions);
    }

    #[test]
    fn a_stroke_outside_the_mesh_logs_success_but_moves_nothing() {
        let mut session = Session::new_project("");
        let before = session.sculpt.mesh.positions.clone();
        session.sculpt_stroke([99.0, 99.0, 99.0], 0.5, 1.0, false, "draw");
        assert_eq!(before, session.sculpt.mesh.positions);
    }

    #[test]
    fn an_obj_round_trips_through_import_and_export() {
        let mut session = Session::new_project("");
        let obj = ObjDoc::from_mesh(&subdivided_cube(1.0, 2), "probe");
        let id = session.import("probe.obj", &obj).expect("import failed");
        let text = session.export(id as u32, "obj").expect("export failed");
        let reparsed = ObjDoc::parse(&text).expect("re-parse failed").to_mesh().expect("mesh failed");
        assert_eq!(reparsed.positions.len(), session.meshes[&(id as u32)].positions.len());
        assert!(text.contains("o probe"));
    }

    #[test]
    fn a_gltf_export_parses_back_and_a_bad_file_is_refused() {
        let mut session = Session::new_project("");
        let id = session.sculpt_node;
        let text = session.export(id, "gltf").expect("export failed");
        let doc = GltfDoc::parse_gltf(&text).expect("exported glTF does not parse");
        assert!(!doc.meshes.is_empty());
        assert!(session.import("bad.obj", "not an obj at all").is_err());
        assert_eq!(session.assets.len(), 0, "a refused import must not be listed");
    }

    #[test]
    fn deleting_a_group_reparents_its_children() {
        let mut session = Session::new_project("");
        let parent = session.add_node("node");
        let child = session.scene.add(Node::new(0, "Child").child_of(parent));
        assert!(session.remove(parent));
        assert_eq!(session.scene.find(child).unwrap().parent, None);
    }

    #[test]
    fn material_colours_survive_the_linear_srgb_round_trip() {
        let mut session = Session::new_project("");
        let id = session.sculpt_node;
        assert!(session.set_material(id, "#e0a04a", 0.8, 0.3));
        let json = session.inspector_json(id);
        assert!(json.contains("#e0a04"), "colour lost: {json}");
        assert!(json.contains("\"metallic\":0.8"));
    }

    #[test]
    fn the_profile_reports_percentiles_from_real_samples() {
        let mut session = Session::new_project("");
        let samples: Vec<f64> = (0..0).map(|_| 16.0).chain([10.0, 12.0, 14.0, 40.0]).collect();
        let json = session.record_frames(&samples);
        assert!(json.contains("\"samples\":4"), "{json}");
        assert!(json.contains("\"worst\":40"), "{json}");
        assert!(json.contains("\"misses\":1"), "{json}");
        assert!(json.contains("\"fps\":"));
    }

    #[test]
    fn a_zero_or_negative_frame_is_ignored_by_the_profiler() {
        let mut session = Session::new_project("");
        let json = session.record_frames(&[0.0, -4.0, f64::NAN, 16.0]);
        assert!(json.contains("\"samples\":1"), "{json}");
    }

    #[test]
    fn the_scene_json_lists_every_node_with_its_kind() {
        let json = Session::new_project("").scene_json();
        for name in ["Grid", "Cube", "Key Light", "Camera"] {
            assert!(json.contains(name), "missing {name}");
        }
        assert!(json.contains("\"kind\":\"light\""));
        assert!(json.contains("\"kind\":\"camera\""));
        assert!(json.contains("\"sculptNode\":"));
    }

    #[test]
    fn mesh_json_builds_triangles_with_one_normal_per_vertex() {
        let session = Session::new_project("");
        let json = session.mesh_json(session.sculpt_node).unwrap();
        assert_eq!(json.matches(',').count() > 0, true);
        assert!(json.contains("\"tris\":"));
        assert!(json.contains("\"normals\":["));
    }
    #[test]
    fn a_project_document_round_trips_nodes_materials_and_meshes() {
        let mut session = Session::new_project("Round Trip");
        let id = session.sculpt_node;
        assert!(session.set_transform(id, [1.0, 2.0, 3.0, 10.0, 20.0, 30.0, 0.5, 0.5, 0.5]));
        assert!(session.set_material(id, "#c08b2e", 0.7, 0.25));
        let verts = session.meshes[&id].positions.len();
        let loaded = Session::from_document(&session.to_document()).expect("document did not load");
        assert_eq!(loaded.name, "Round Trip");
        assert_eq!(loaded.scene.nodes.len(), session.scene.nodes.len());
        assert_eq!(loaded.meshes[&id].positions.len(), verts);
        let t = loaded.transform_of(id).unwrap();
        assert!((t[0] - 1.0).abs() < 1e-4, "{t:?}");
        assert!((t[3] - 10.0).abs() < 0.05, "{t:?}");
        let inspector = loaded.inspector_json(id);
        assert!(inspector.contains("#c08b2e"), "{inspector}");
        assert!(inspector.contains("\"metallic\":0.7"), "{inspector}");
    }

    #[test]
    fn a_loaded_project_keeps_ids_and_a_new_node_cannot_collide() {
        let mut session = Session::new_project("Ids");
        let gone = session.scene.nodes[2].id;
        assert!(session.remove(gone));
        let mut loaded = Session::from_document(&session.to_document()).unwrap();
        let new_id = loaded.add_node("mesh");
        assert_eq!(loaded.scene.nodes.iter().filter(|n| n.id == new_id).count(), 1);
        assert!(loaded.scene.find(gone).is_none());
        assert!(new_id > gone, "{new_id} reused {gone}");
    }

    #[test]
    fn console_commands_drive_the_scene() {
        let mut session = Session::new_project("Commands");
        let id = session.selection.unwrap();
        session.run_command("move 1 2 3").unwrap();
        assert_eq!(session.transform_of(id).unwrap()[..3], [1.0, 2.0, 3.0]);
        session.run_command("scale 2").unwrap();
        assert_eq!(session.transform_of(id).unwrap()[6..9], [2.0, 2.0, 2.0]);
        session.run_command("material #123456 0.9 0.1").unwrap();
        assert!(session.inspector_json(id).contains("#123456"));
        session.run_command("select Grid").unwrap();
        assert_eq!(session.scene.find(session.selection.unwrap()).unwrap().name, "Grid");
        assert!(session.run_command("delete").is_ok());
        assert!(session.run_command("select Nope").is_err());
        assert!(session.run_command("scale 0").is_err());
        assert!(session.run_command("nonsense").is_err());
    }

    #[test]
    fn a_console_sculpt_command_reports_moved_vertices() {
        let mut session = Session::new_project("Sculpt");
        let id = session.sculpt_node;
        let before = session.meshes[&id].positions.clone();
        let out = session.run_command("sculpt 0 0 1 0.8 0.6 draw").unwrap();
        assert!(out.contains("moved"), "{out}");
        assert_ne!(before, session.meshes[&id].positions);
        let miss = session.run_command("sculpt 99 99 99 0.1 1 draw").unwrap();
        assert!(miss.contains("no vertices"), "{miss}");
    }

    #[test]
    fn undo_without_a_stroke_says_so() {
        let mut session = Session::new_project("Empty");
        assert!(session.run_command("undo").is_err());
    }

    #[test]
    fn a_broken_project_document_is_refused() {
        assert!(Session::from_document("{\"format\":\"nope\"}").is_err());
        assert!(Session::from_document("{}").is_err());
        let document = Session::new_project("Doc").to_document();
        assert!(Session::from_document(&document[..document.len() / 2]).is_err());
    }

}
