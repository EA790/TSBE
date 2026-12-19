//! The modelling document: mesh operations, sculpt brushes, UV maps, a paint
//! texture and the PBR material preview.
//!
//! All of it lives in Rust so the Modeling page can redraw from one
//! authoritative state. Each mutating operation snapshots the mesh first, so
//! undo is one stack for every tool.

use super::csg;
use super::{
    arg, arg_b, arg_f, arg_fs, arg_i, arg_ints, arg_s, err, esc, hex3, hex_rgb, num, ok,
};
use crate::json::Json;
use crate::material::{self, Material, Surface, Vec3 as MatVec};
use crate::mesh::Mesh;
use crate::sculpt::{falloff, Brush, BrushSettings, Sculptor};
use crate::studio_session::subdivided_cube;
use crate::texture::{self, Brush as TexBrush, Image, Stroke};
use crate::uv::UvMap;
use std::collections::BTreeMap;

const UNDO_DEPTH: usize = 24;
const PREVIEW_SIZE: usize = 96;
const MAX_FACES: usize = 6000;

/* --------------------------------------------------------------- material */

#[derive(Clone, Debug)]
pub struct MatParams {
    pub albedo: String,
    pub metallic: f32,
    pub roughness: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub transmission: f32,
    pub ior: f32,
    pub emissive: String,
    pub preset: String,
}

impl Default for MatParams {
    fn default() -> MatParams {
        MatParams {
            albedo: "#9aa0aa".into(),
            metallic: 0.0,
            roughness: 0.45,
            clearcoat: 0.0,
            clearcoat_roughness: 0.1,
            transmission: 0.0,
            ior: 1.5,
            emissive: "#000000".into(),
            preset: "matte".into(),
        }
    }
}

impl MatParams {
    fn linear(hex: &str) -> MatVec {
        let c = hex_rgb(hex).unwrap_or([0, 0, 0]);
        MatVec::new(
            texture::srgb_to_linear(c[0] as f32 / 255.0),
            texture::srgb_to_linear(c[1] as f32 / 255.0),
            texture::srgb_to_linear(c[2] as f32 / 255.0),
        )
    }

    pub fn to_material(&self) -> Material {
        Material {
            albedo: Self::linear(&self.albedo),
            metallic: self.metallic,
            roughness: self.roughness,
            emissive: Self::linear(&self.emissive),
            alpha: 1.0,
            ior: self.ior,
            clearcoat: self.clearcoat,
            clearcoat_roughness: self.clearcoat_roughness,
            transmission: self.transmission,
        }
    }

    fn preset(name: &str) -> Option<MatParams> {
        let base = MatParams { preset: name.into(), ..MatParams::default() };
        Some(match name {
            "matte" => base,
            "plastic" => MatParams {
                albedo: "#4a9eff".into(),
                roughness: 0.32,
                clearcoat: 0.6,
                clearcoat_roughness: 0.08,
                ..base
            },
            "brushed" => MatParams { albedo: "#c8ccd2".into(), metallic: 0.9, roughness: 0.3, ..base },
            "chrome" => MatParams { albedo: "#e8ecf2".into(), metallic: 1.0, roughness: 0.06, ..base },
            "glass" => MatParams {
                albedo: "#eef4f8".into(),
                roughness: 0.04,
                transmission: 0.92,
                ior: 1.5,
                ..base
            },
            "clay" => MatParams { albedo: "#b9b6b0".into(), roughness: 0.85, ..base },
            "emissive" => MatParams {
                albedo: "#0a0a0b".into(),
                roughness: 0.6,
                emissive: "#4a9eff".into(),
                ..base
            },
            _ => return None,
        })
    }
}

/// Shaded sphere, 96 px, rendered with the crate's GGX evaluator.
fn render_preview(m: &MatParams, size: usize) -> Vec<u8> {
    let mat = m.to_material();
    let key_dir = MatVec::new(0.45, 0.65, 0.62).normalized();
    let fill_dir = MatVec::new(-0.6, 0.15, 0.6).normalized();
    let view = MatVec::new(0.0, 0.0, 1.0);
    let mut out = vec![0u8; size * size * 4];
    let encode = |v: f32| -> u8 {
        let v = v.max(0.0);
        let mapped = v / (1.0 + v);
        (texture::linear_to_srgb(mapped.clamp(0.0, 1.0)) * 255.0).round().clamp(0.0, 255.0) as u8
    };
    for y in 0..size {
        for x in 0..size {
            let nx = ((x as f32 + 0.5) / size as f32) * 2.0 - 1.0;
            let ny = 1.0 - ((y as f32 + 0.5) / size as f32) * 2.0;
            let r2 = nx * nx + ny * ny;
            if r2 >= 1.0 {
                continue;
            }
            let nz = (1.0 - r2).sqrt();
            let normal = MatVec::new(nx, ny, nz);
            let surf = Surface::new(&mat, normal);
            let mut c = material::evaluate(&surf, key_dir, view) * 5.0
                + material::evaluate(&surf, fill_dir, view) * 1.6;
            // Ambient plus a lift through the sphere for transmission so glass
            // does not read as black when the scene behind it is empty.
            c = c + mat.albedo * 0.05 + mat.albedo * (0.14 * mat.transmission);
            let i = (y * size + x) * 4;
            out[i] = encode(c.x);
            out[i + 1] = encode(c.y);
            out[i + 2] = encode(c.z);
            out[i + 3] = 255;
        }
    }
    out
}

/* ------------------------------------------------------------------- state */

pub struct ModelState {
    pub mesh: Mesh,
    pub primitive: String,
    pub mask: Vec<f32>,
    pub uv: UvMap,
    pub uv_mode: String,
    pub tex: Image,
    pub tex_rev: u32,
    pub mat: MatParams,
    pub preview: Vec<u8>,
    pub preview_rev: u32,
    undo: Vec<(Mesh, Vec<f32>)>,
    history: Vec<String>,
}

impl Default for ModelState {
    fn default() -> Self {
        Self::new()
    }
}

impl ModelState {
    pub fn new() -> ModelState {
        let mesh = subdivided_cube(2.0, 10);
        let uv = UvMap::planar(&mesh, 2);
        let mut state = ModelState {
            mask: vec![0.0; mesh.positions.len()],
            mesh,
            primitive: "subdivided".into(),
            uv,
            uv_mode: "Planar Z".into(),
            tex: checker_image(256, [58, 58, 66, 255], [74, 74, 86, 255], 16),
            tex_rev: 1,
            mat: MatParams::default(),
            preview: Vec::new(),
            preview_rev: 1,
            undo: Vec::new(),
            history: Vec::new(),
        };
        state.preview = render_preview(&state.mat, PREVIEW_SIZE);
        state
    }

    pub fn pull(&mut self, mesh: Mesh) {
        self.push_undo("Pull from scene");
        self.mask = vec![0.0; mesh.positions.len()];
        self.mesh = mesh;
        self.primitive = "scene".into();
        self.uv = UvMap::planar(&self.mesh, 2);
        self.uv_mode = "Planar Z".into();
    }

    fn push_undo(&mut self, label: &str) {
        self.undo.push((self.mesh.clone(), self.mask.clone()));
        if self.undo.len() > UNDO_DEPTH {
            self.undo.remove(0);
        }
        self.history.push(label.to_string());
        if self.history.len() > UNDO_DEPTH {
            self.history.remove(0);
        }
    }

    fn normals_guard(&mut self) {
        if self.mask.len() != self.mesh.positions.len() {
            self.mask.resize(self.mesh.positions.len(), 0.0);
        }
    }

    fn mask_count(&self) -> usize {
        self.mask.iter().filter(|m| **m >= 0.5).count()
    }

    fn list3(items: &[[f32; 3]]) -> String {
        let parts: Vec<String> = items
            .iter()
            .map(|p| format!("[{},{},{}]", num(p[0]), num(p[1]), num(p[2])))
            .collect();
        format!("[{}]", parts.join(","))
    }

    fn hist_json(&self) -> String {
        self.history
            .iter()
            .map(|h| format!("\"{}\"", esc(h)))
            .collect::<Vec<_>>()
            .join(",")
    }

    fn fields(&self, extra: &str) -> String {
        let normals = self.mesh.vertex_normals();
        let tris = self.mesh.triangles();
        let polygons: Vec<String> = self
            .mesh
            .faces
            .iter()
            .map(|f| format!("[{}]", f.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(",")))
            .collect();
        format!(
            "{extra}\"primitive\":\"{}\",\"verts\":{},\"faces\":{},\"tris\":{},\"edges\":{},\"closed\":{},\"euler\":{},\"masked\":{},\"can_undo\":{},\"history\":[{}],\"uv_mode\":\"{}\",\"positions\":{},\"normals\":{},\"indices\":{},\"polygons\":[{}],\"mask\":{}",
            esc(&self.primitive),
            self.mesh.positions.len(),
            self.mesh.faces.len(),
            tris.len(),
            self.mesh.edge_counts().len(),
            self.mesh.is_closed(),
            self.mesh.euler(),
            self.mask_count(),
            !self.undo.is_empty(),
            self.hist_json(),
            esc(&self.uv_mode),
            Self::list3(&self.mesh.positions),
            Self::list3(&normals),
            tris.iter().map(|t| format!("{},{},{}", t[0], t[1], t[2])).collect::<Vec<_>>().join(","),
            polygons.join(","),
            self.mask.iter().map(|m| num(*m)).collect::<Vec<_>>().join(","),
        )
    }

    pub fn state_json(&self) -> String {
        ok(&self.fields(""))
    }

    fn geo_fields(&self) -> String {
        let normals = self.mesh.vertex_normals();
        format!(
            "\"verts\":{},\"positions\":{},\"normals\":{},\"masked\":{},\"can_undo\":{}",
            self.mesh.positions.len(),
            Self::list3(&self.mesh.positions),
            Self::list3(&normals),
            self.mask_count(),
            !self.undo.is_empty()
        )
    }

    fn uv_fields(&self) -> String {
        let corners: Vec<String> = self
            .uv
            .corners
            .iter()
            .map(|face| {
                format!(
                    "[{}]",
                    face.iter()
                        .map(|uv| format!("[{},{}]", num(uv[0]), num(uv[1])))
                        .collect::<Vec<_>>()
                        .join(",")
                )
            })
            .collect();
        let islands = self.uv.islands(&self.mesh);
        format!(
            "\"uv_mode\":\"{}\",\"corners\":[{}],\"islands\":{},\"overlaps\":{}",
            esc(&self.uv_mode),
            corners.join(","),
            islands.len(),
            self.uv.overlap_count()
        )
    }

    fn tex_fields(&self, extra: &str) -> String {
        format!(
            "{extra}\"width\":{},\"height\":{},\"revision\":{}",
            self.tex.width, self.tex.height, self.tex_rev
        )
    }

    fn params_json(m: &MatParams) -> String {
        format!(
            "\"albedo\":\"{}\",\"metallic\":{},\"roughness\":{},\"clearcoat\":{},\"clearcoat_roughness\":{},\"transmission\":{},\"ior\":{},\"emissive\":\"{}\",\"preset\":\"{}\"",
            esc(&m.albedo),
            num(m.metallic),
            num(m.roughness),
            num(m.clearcoat),
            num(m.clearcoat_roughness),
            num(m.transmission),
            num(m.ior),
            esc(&m.emissive),
            esc(&m.preset)
        )
    }

    fn mat_reply(&self, extra: &str) -> String {
        ok(&format!(
            "{extra}\"params\":{{{}}},\"size\":{},\"revision\":{}",
            Self::params_json(&self.mat),
            PREVIEW_SIZE,
            self.preview_rev
        ))
    }


    /// PBR preview sphere as raw RGBA (`PREVIEW_SIZE` square).
    pub fn preview_pixels(&self) -> Vec<u8> {
        self.preview.clone()
    }

    /// Flat geometry buffer for the viewport: `[verts, tris, positions 3v, normals 3v, mask v]`.
    pub fn geometry_buffer(&self) -> Vec<f32> {
        let verts = self.mesh.positions.len();
        let tris = self.mesh.triangles();
        let normals = self.mesh.vertex_normals();
        let mut out = Vec::with_capacity(2 + verts * 7 + tris.len() * 3);
        out.push(verts as f32);
        out.push(tris.len() as f32);
        for p in &self.mesh.positions {
            out.extend_from_slice(p);
        }
        for i in 0..verts {
            out.extend_from_slice(normals.get(i).unwrap_or(&[0.0, 1.0, 0.0]));
        }
        for i in 0..verts {
            out.push(self.mask.get(i).copied().unwrap_or(0.0));
        }
        for t in &tris {
            out.extend_from_slice(&[t[0] as f32, t[1] as f32, t[2] as f32]);
        }
        out
    }

    pub fn texture_pixels(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.tex.pixels.len() * 4);
        for p in &self.tex.pixels {
            out.extend_from_slice(p);
        }
        out
    }

    /* -------------------------------------------------------------- dispatch */

    pub fn exec(&mut self, ns: &str, op: &str, args: &Json) -> String {
        match ns {
            "mesh" => self.exec_mesh(op, args),
            "sculpt" => self.exec_sculpt(op, args),
            "uv" => self.exec_uv(op, args),
            "texture" => self.exec_texture(op, args),
            "material" => self.exec_material(op, args),
            _ => err(format!("unknown modelling namespace {ns:?}")),
        }
    }

    fn exec_mesh(&mut self, op: &str, args: &Json) -> String {
        self.normals_guard();
        match op {
            "state" => self.state_json(),
            "primitive" => {
                let kind = arg_s(args, "kind", "subdivided");
                let size = arg_f(args, "size", 2.0);
                let segments = arg_i(args, "segments", 10).clamp(2, 32) as usize;
                let mesh = primitive_mesh(&kind, size, segments);
                if mesh.faces.is_empty() {
                    return err(format!("{kind:?} is not a primitive"));
                }
                self.push_undo(&format!("primitive {kind}"));
                self.mesh = mesh;
                self.mask = vec![0.0; self.mesh.positions.len()];
                self.uv = UvMap::planar(&self.mesh, 2);
                self.uv_mode = "Planar Z".into();
                self.primitive = kind;
                self.state_json()
            }
            "extrude" | "bevel" | "inset" => {
                let faces = arg_ints(args, "faces");
                if faces.is_empty() {
                    return err("select at least one face first");
                }
                if faces.iter().any(|f| *f >= self.mesh.faces.len()) {
                    return err("a selected face is outside the mesh");
                }
                let stats = match op {
                    "extrude" => {
                        let offset = arg_f(args, "offset", 0.25);
                        self.push_undo("Extrude");
                        self.mesh.extrude(&faces, offset)
                    }
                    "bevel" => {
                        let inset = arg_f(args, "inset", 0.12);
                        let lift = arg_f(args, "lift", 0.08);
                        self.push_undo("Bevel");
                        self.mesh.bevel_faces(&faces, inset, lift)
                    }
                    _ => {
                        let amount = arg_f(args, "amount", 0.15);
                        self.push_undo("Inset");
                        self.mesh.bevel_faces(&faces, amount, 0.0)
                    }
                };
                self.normals_guard();
                ok(&format!(
                    "\"moved\":{},\"stats\":{{\"new_verts\":{},\"new_faces\":{},\"walls\":{}}},{}",
                    stats.new_vertices + stats.walls,
                    stats.new_vertices,
                    stats.faces,
                    stats.walls,
                    self.fields("")
                ))
            }
            "subdivide" => {
                let levels = arg_i(args, "levels", 1).clamp(1, 3) as usize;
                let mut faces = self.mesh.faces.len();
                for _ in 0..levels {
                    faces *= 4;
                }
                if faces > MAX_FACES {
                    return err(format!(
                        "subdividing {levels} level(s) would exceed {MAX_FACES} faces; start from a coarser primitive"
                    ));
                }
                self.push_undo("Subdivide");
                for _ in 0..levels {
                    self.mesh = self.mesh.subdivide();
                }
                self.normals_guard();
                self.state_json()
            }
            "loop_cut" => {
                let axis = arg_i(args, "axis", 0).clamp(0, 2) as usize;
                let position = arg_f(args, "position", 0.5);
                let before = self.mesh.positions.len();
                let cut = loop_cut(&self.mesh, axis, position);
                if cut.positions.len() == before {
                    return err("the cut plane did not cross any edge; try another axis or position");
                }
                self.push_undo("Loop cut");
                self.mesh = cut;
                self.normals_guard();
                self.state_json()
            }
            "move_verts" => {
                let indices = arg_ints(args, "indices");
                let delta = arg_fs(args, "delta");
                if indices.is_empty() || delta.len() < 3 {
                    return err("move_verts needs vertex indices and a delta");
                }
                if indices.iter().any(|i| *i >= self.mesh.positions.len()) {
                    return err("a vertex index is outside the mesh");
                }
                self.push_undo("Move vertices");
                for i in indices {
                    for k in 0..3 {
                        self.mesh.positions[i][k] += delta[k];
                    }
                }
                self.state_json()
            }
            "merge" => {
                let indices = arg_ints(args, "indices");
                if indices.len() < 2 {
                    return err("select at least two vertices to merge");
                }
                if indices.iter().any(|i| *i >= self.mesh.positions.len()) {
                    return err("a vertex index is outside the mesh");
                }
                self.push_undo("Merge vertices");
                merge_verts(&mut self.mesh, &indices);
                self.normals_guard();
                self.state_json()
            }
            "weld" => {
                let distance = arg_f(args, "distance", 0.001).clamp(1e-5, 1.0);
                let before = self.mesh.positions.len();
                let mut merged = self.mesh.clone();
                weld_mesh(&mut merged, distance);
                let removed = before.saturating_sub(merged.positions.len());
                if removed == 0 {
                    return err(format!("no vertices are within {distance} of each other"));
                }
                self.push_undo("Weld by distance");
                self.mesh = merged;
                self.normals_guard();
                ok(&format!("\"removed\":{removed},{}", self.fields("")))
            }
            "boolean" => {
                let kind = arg_s(args, "op", "subtract");
                if !["union", "subtract", "intersect"].contains(&kind.as_str()) {
                    return err("boolean op must be union, subtract or intersect");
                }
                let operand_kind = arg_s(args, "primitive", "cube");
                let size = arg_f(args, "size", 1.3);
                let segments = arg_i(args, "segments", 8).clamp(4, 24) as usize;
                let mut operand = primitive_mesh(&operand_kind, size, segments);
                let off = arg_fs(args, "offset");
                let offset = if off.len() >= 3 { [off[0], off[1], off[2]] } else { [1.0, 0.0, 0.0] };
                operand.translate(offset);
                self.push_undo("Boolean");
                let result = csg::boolean(&self.mesh, &operand, &kind);
                if result.faces.is_empty() {
                    return err("the boolean left an empty mesh; check the two solids overlap");
                }
                self.mesh = result;
                self.primitive = "boolean".into();
                self.mask = vec![0.0; self.mesh.positions.len()];
                self.uv = UvMap::planar(&self.mesh, 2);
                self.uv_mode = "Planar Z".into();
                self.normals_guard();
                ok(&format!("\"op\":\"{}\",{}", esc(&kind), self.fields("")))
            }
            "undo" => match self.undo.pop() {
                Some((mesh, mask)) => {
                    self.mesh = mesh;
                    self.mask = mask;
                    self.history.pop();
                    self.normals_guard();
                    self.state_json()
                }
                None => err("nothing to undo"),
            },
            "reset" => {
                self.push_undo("Reset");
                self.mesh = subdivided_cube(2.0, 10);
                self.mask = vec![0.0; self.mesh.positions.len()];
                self.primitive = "subdivided".into();
                self.uv = UvMap::planar(&self.mesh, 2);
                self.uv_mode = "Planar Z".into();
                self.state_json()
            }
            _ => err(format!("mesh has no operation {op:?}")),
        }
    }

    fn exec_sculpt(&mut self, op: &str, args: &Json) -> String {
        self.normals_guard();
        match op {
            "state" => self.state_json(),
            "dab" => self.dab(args),
            "invert_mask" => {
                for m in self.mask.iter_mut() {
                    *m = 1.0 - *m;
                }
                ok(&format!("\"moved\":{0},{1}", self.mask_count(), self.fields("")))
            }
            "clear_mask" => {
                for m in self.mask.iter_mut() {
                    *m = 0.0;
                }
                self.state_json()
            }
            "undo" => self.exec_mesh("undo", args),
            _ => err(format!("sculpt has no operation {op:?}")),
        }
    }

    fn dab(&mut self, args: &Json) -> String {
        let c = arg_fs(args, "centre");
        if c.len() < 3 {
            return err("a brush dab needs a centre [x, y, z]");
        }
        let centre = [c[0], c[1], c[2]];
        let radius = arg_f(args, "radius", 0.45).max(0.02);
        let strength = arg_f(args, "strength", 0.25).clamp(0.01, 1.0);
        let hardness = arg_f(args, "hardness", 0.35).clamp(0.0, 1.0);
        let brush = arg_s(args, "brush", "clay");
        let invert = arg_b(args, "invert", false);
        let sign = if invert { -1.0f32 } else { 1.0f32 };
        let delta = arg_fs(args, "delta");
        let n = self.mesh.positions.len();
        if self.mask.len() != n {
            self.mask.resize(n, 0.0);
        }

        if brush == "mask" {
            let mut changed = 0;
            let rim = radius * 0.2;
            for i in 0..n {
                let d = dist(self.mesh.positions[i], centre);
                if d >= radius {
                    continue;
                }
                // Masking is a paint brush, not a sculpt dab: full strength
                // inside 80% of the radius, smoothstep over the outer rim.
                let t = ((radius - d) / rim).clamp(0.0, 1.0);
                let w = t * t * (3.0 - 2.0 * t);
                let next = (self.mask[i] + sign * w * strength).clamp(0.0, 1.0);
                if (next - self.mask[i]).abs() > 1e-6 {
                    self.mask[i] = next;
                    changed += 1;
                }
            }
            return ok(&format!("\"moved\":{changed},{}", self.geo_fields()));
        }

        if brush == "grab" && delta.len() < 3 {
            return err("the grab brush needs a delta [dx, dy, dz]");
        }

        self.push_undo(&format!("{brush} dab"));
        let previous = self.mesh.positions.clone();
        match brush.as_str() {
            "clay" => {
                let normals = self.mesh.vertex_normals();
                let mut plane = [0.0f32; 3];
                for i in 0..n {
                    let w = falloff(dist(previous[i], centre), radius, hardness);
                    if w <= 0.0 || self.mask[i] >= 0.5 {
                        continue;
                    }
                    for (slot, normal) in plane.iter_mut().zip(normals[i]) {
                        *slot += normal * w;
                    }
                }
                let len = (plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2]).sqrt();
                if len > 1e-6 {
                    // Lay clay along the averaged normal of the dab, flattening
                    // the patch toward the brush plane first.
                    for slot in &mut plane {
                        *slot /= len;
                    }
                    for i in 0..n {
                        let p = previous[i];
                        let w = falloff(dist(p, centre), radius, hardness);
                        if w <= 0.0 || self.mask[i] >= 0.5 {
                            continue;
                        }
                        let h = (p[0] - centre[0]) * plane[0]
                            + (p[1] - centre[1]) * plane[1]
                            + (p[2] - centre[2]) * plane[2];
                        let flat = (0.6 * w).clamp(0.0, 1.0);
                        let step = strength * w * sign * 0.55;
                        for k in 0..3 {
                            self.mesh.positions[i][k] = p[k] - plane[k] * h * flat + plane[k] * step;
                        }
                    }
                }
            }
            "grab" => {
                for i in 0..n {
                    let p = previous[i];
                    let w = falloff(dist(p, centre), radius, hardness);
                    if w <= 0.0 || self.mask[i] >= 0.5 {
                        continue;
                    }
                    for k in 0..3 {
                        self.mesh.positions[i][k] = p[k] + delta[k] * w;
                    }
                }
            }
            "smooth" | "pinch" | "flatten" | "draw" | "inflate" => {
                let kind = match brush.as_str() {
                    "smooth" => Brush::Smooth,
                    "pinch" => Brush::Pinch,
                    "flatten" => Brush::Flatten,
                    _ => Brush::Draw,
                };
                let mesh = std::mem::take(&mut self.mesh);
                let mut sculptor = Sculptor::new(mesh);
                sculptor.begin_stroke();
                sculptor.dab(
                    kind,
                    centre,
                    BrushSettings { radius, strength, hardness, symmetry: [false; 3], invert },
                );
                sculptor.end_stroke();
                self.mesh = sculptor.mesh;
                // A masked vertex is protected from every deforming brush.
                for i in 0..n {
                    if self.mask.get(i).copied().unwrap_or(0.0) >= 0.5 {
                        self.mesh.positions[i] = previous[i];
                    }
                }
            }
            other => return err(format!("unknown brush {other:?}")),
        }

        let moved = (0..n)
            .filter(|&i| {
                (0..3).any(|k| (self.mesh.positions[i][k] - previous[i][k]).abs() > 1e-6)
            })
            .count();
        ok(&format!("\"moved\":{moved},{}", self.geo_fields()))
    }

    fn exec_uv(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => ok(&self.uv_fields()),
            "planar" => {
                let axis = arg_i(args, "axis", 2).clamp(0, 2) as usize;
                self.uv = UvMap::planar(&self.mesh, axis);
                self.uv.normalize();
                self.uv_mode = format!("Planar {}", ["X", "Y", "Z"][axis]);
                ok(&self.uv_fields())
            }
            "cylindrical" => {
                self.uv = UvMap::cylindrical(&self.mesh);
                self.uv.normalize();
                self.uv_mode = "Cylindrical".into();
                ok(&self.uv_fields())
            }
            "unwrap" => {
                let padding = arg_f(args, "padding", 0.02).clamp(0.0, 0.2);
                // Project each face along its dominant axis first: packing a
                // flat planar map would collapse the side faces to zero area.
                self.uv = box_project(&self.mesh);
                let islands = self.uv.islands(&self.mesh);
                let utilisation = self.uv.pack(&islands, padding);
                self.uv_mode = "Unwrapped".into();
                ok(&format!("\"utilisation\":{},{}", num(utilisation), self.uv_fields()))
            }
            _ => err(format!("uv has no operation {op:?}")),
        }
    }

    fn exec_texture(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => ok(&self.tex_fields("")),
            "resize" => {
                let size = arg_i(args, "size", 256).clamp(32, 512) as usize;
                let fill = hex_rgb(&arg_s(args, "fill", "#3a3a42")).unwrap_or([58, 58, 66]);
                self.tex = checker_image(size, [fill[0], fill[1], fill[2], 255], [74, 74, 86, 255], 16);
                self.tex_rev += 1;
                ok(&self.tex_fields(""))
            }
            "fill" => {
                let Some(c) = hex_rgb(&arg_s(args, "color", "#ffffff")) else {
                    return err("fill colour must be #rrggbb");
                };
                let (w, h) = (self.tex.width, self.tex.height);
                self.tex = Image::filled(w, h, [c[0], c[1], c[2], 255]);
                self.tex_rev += 1;
                ok(&self.tex_fields(""))
            }
            "clear" => {
                let (w, h) = (self.tex.width, self.tex.height);
                let cell = 16; let count = self.tex.width.min(self.tex.height);
                self.tex = checker_image(count, [58, 58, 66, 255], [74, 74, 86, 255], cell);
                let _ = (w, h);
                self.tex_rev += 1;
                ok(&self.tex_fields(""))
            }
            "stroke" | "stamp" => {
                let Some(color) = hex_rgb(&arg_s(args, "color", "#4a9eff")) else {
                    return err("stroke colour must be #rrggbb");
                };
                let from = arg_fs(args, "from");
                let to = arg_fs(args, "to");
                let at = arg_fs(args, "at");
                let (w, h) = (self.tex.width as f32, self.tex.height as f32);
                let radius = arg_f(args, "radius", 14.0).clamp(1.0, 128.0);
                let hardness = arg_f(args, "hardness", 0.4).clamp(0.0, 1.0);
                let flow = arg_f(args, "flow", 0.85).clamp(0.02, 1.0);
                let erase = arg_b(args, "erase", false);
                let brush = TexBrush::new(radius, hardness, flow);
                let painted = if erase {
                    let (a, b) = if op == "stamp" || at.len() >= 2 {
                        let p = if at.len() >= 2 { at } else { to };
                        ([p[0] * w, p[1] * h], [p[0] * w, p[1] * h])
                    } else {
                        if from.len() < 2 || to.len() < 2 {
                            return err("a stroke needs from and to ([u, v] pairs)");
                        }
                        ([from[0] * w, from[1] * h], [to[0] * w, to[1] * h])
                    };
                    erase_stroke(&mut self.tex, a, b, &brush)
                } else if op == "stamp" || at.len() >= 2 {
                    if at.len() < 2 {
                        return err("a stamp needs an at [u, v] pair");
                    }
                    let centre = [at[0] * w, at[1] * h];
                    let stroke = Stroke::dab(centre, color, brush);
                    self.tex.paint(&stroke)
                } else {
                    if from.len() < 2 || to.len() < 2 {
                        return err("a stroke needs from and to ([u, v] pairs)");
                    }
                    let stroke = Stroke {
                        from: [from[0] * w, from[1] * h],
                        to: [to[0] * w, to[1] * h],
                        color,
                        brush,
                        stamp: false,
                    };
                    self.tex.paint(&stroke)
                };
                if painted > 0 {
                    self.tex_rev += 1;
                }
                ok(&self.tex_fields(&format!("\"painted\":{painted},")))
            }
            "blur" => {
                let radius = arg_i(args, "radius", 2).clamp(1, 12) as usize;
                self.tex.box_blur(radius);
                self.tex_rev += 1;
                ok(&self.tex_fields(""))
            }
            "pick" => {
                let at = arg_fs(args, "at");
                if at.len() < 2 {
                    return err("pick needs an at [u, v] pair");
                }
                let x = ((at[0] * self.tex.width as f32).floor() as i64)
                    .clamp(0, self.tex.width as i64 - 1) as usize;
                let y = ((at[1] * self.tex.height as f32).floor() as i64)
                    .clamp(0, self.tex.height as i64 - 1) as usize;
                let p = self.tex.get(x, y);
                ok(&format!("\"color\":\"#{:02x}{:02x}{:02x}\",\"alpha\":{},{}", p[0], p[1], p[2], p[3], self.tex_fields("")))
            }
            _ => err(format!("texture has no operation {op:?}")),
        }
    }

    fn exec_material(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => self.mat_reply(""),
            "render" => {
                self.preview = render_preview(&self.mat, PREVIEW_SIZE);
                self.preview_rev += 1;
                self.mat_reply("")
            }
            "set" => {
                let mut m = self.mat.clone();
                if arg(args, "albedo").is_some() {
                    let hex = arg_s(args, "albedo", "#9aa0aa");
                    if hex_rgb(&hex).is_none() {
                        return err("albedo must be #rrggbb");
                    }
                    m.albedo = hex3(&hex);
                }
                if arg(args, "emissive").is_some() {
                    let hex = arg_s(args, "emissive", "#000000");
                    if hex_rgb(&hex).is_none() {
                        return err("emissive must be #rrggbb");
                    }
                    m.emissive = hex3(&hex);
                }
                if arg(args, "metallic").is_some() {
                    m.metallic = arg_f(args, "metallic", 0.0).clamp(0.0, 1.0);
                }
                if arg(args, "roughness").is_some() {
                    m.roughness = arg_f(args, "roughness", 0.5).clamp(0.01, 1.0);
                }
                if arg(args, "clearcoat").is_some() {
                    m.clearcoat = arg_f(args, "clearcoat", 0.0).clamp(0.0, 1.0);
                }
                if arg(args, "clearcoat_roughness").is_some() {
                    m.clearcoat_roughness =
                        arg_f(args, "clearcoat_roughness", 0.1).clamp(0.01, 1.0);
                }
                if arg(args, "transmission").is_some() {
                    m.transmission = arg_f(args, "transmission", 0.0).clamp(0.0, 1.0);
                }
                if arg(args, "ior").is_some() {
                    m.ior = arg_f(args, "ior", 1.5).clamp(1.0, 2.5);
                }
                m.preset = "custom".into();
                self.mat = m;
                self.preview = render_preview(&self.mat, PREVIEW_SIZE);
                self.preview_rev += 1;
                self.mat_reply("")
            }
            "preset" => {
                let name = arg_s(args, "name", "matte");
                match MatParams::preset(&name) {
                    Some(m) => {
                        self.mat = m;
                        self.preview = render_preview(&self.mat, PREVIEW_SIZE);
                        self.preview_rev += 1;
                        self.mat_reply("")
                    }
                    None => err(format!("no material preset called {name:?}")),
                }
            }
            _ => err(format!("material has no operation {op:?}")),
        }
    }
}

/* -------------------------------------------------------------- primitives */

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    let (dx, dy, dz) = (a[0] - b[0], a[1] - b[1], a[2] - b[2]);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn checker_image(size: usize, a: [u8; 4], b: [u8; 4], cell: usize) -> Image {
    let mut pixels = Vec::with_capacity(size * size);
    for y in 0..size {
        for x in 0..size {
            let dark = ((x / cell) + (y / cell)).is_multiple_of(2);
            pixels.push(if dark { a } else { b });
        }
    }
    Image { width: size, height: size, pixels }
}

fn erase_stroke(img: &mut Image, a: [f32; 2], b: [f32; 2], brush: &TexBrush) -> usize {
    let (w, h) = (img.width as f32, img.height as f32);
    let rad = brush.radius;
    let min_x = ((a[0].min(b[0]) - rad).floor().max(0.0)) as usize;
    let max_x = ((a[0].max(b[0]) + rad).ceil().min(w)) as usize;
    let min_y = ((a[1].min(b[1]) - rad).floor().max(0.0)) as usize;
    let max_y = ((a[1].max(b[1]) + rad).ceil().min(h)) as usize;
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len2 = dx * dx + dy * dy;
    let mut touched = 0;
    for y in min_y..max_y.min(img.height) {
        for x in min_x..max_x.min(img.width) {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if len2 <= 1e-9 {
                0.0
            } else {
                (((px - a[0]) * dx + (py - a[1]) * dy) / len2).clamp(0.0, 1.0)
            };
            let cx = a[0] + dx * t;
            let cy = a[1] + dy * t;
            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
            let cov = brush.coverage(d);
            if cov <= 0.0 {
                continue;
            }
            let effect = (cov * brush.flow).clamp(0.0, 1.0);
            let p = &mut img.pixels[y * img.width + x];
            let alpha = (p[3] as f32 * (1.0 - effect)).round().clamp(0.0, 255.0) as u8;
            p[3] = alpha;
            touched += 1;
        }
    }
    touched
}

fn grid_plane(size: f32, seg: usize) -> Mesh {
    let n = seg.clamp(2, 32);
    let spacing = size / (n as f32 - 1.0);
    let mut mesh = Mesh::grid(n, n, spacing);
    mesh.translate([-size / 2.0, -size / 2.0, 0.0]);
    mesh
}

fn sphere(size: f32, seg: usize) -> Mesh {
    let seg = seg.clamp(6, 48);
    let rings = (seg / 2).clamp(3, 24);
    let r = size / 2.0;
    let mut positions = vec![[0.0, r, 0.0]];
    for i in 1..rings {
        let theta = std::f32::consts::PI * i as f32 / rings as f32;
        for j in 0..seg {
            let phi = std::f32::consts::TAU * j as f32 / seg as f32;
            positions.push([r * theta.sin() * phi.cos(), r * theta.cos(), r * theta.sin() * phi.sin()]);
        }
    }
    positions.push([0.0, -r, 0.0]);
    let south = positions.len() as u32 - 1;
    let ring = |i: usize, j: usize| -> u32 { 1 + (i as u32 - 1) * seg as u32 + (j % seg) as u32 };
    let mut faces = Vec::new();
    for j in 0..seg {
        faces.push(vec![0, ring(1, j + 1), ring(1, j)]);
    }
    for i in 1..rings - 1 {
        for j in 0..seg {
            faces.push(vec![ring(i, j), ring(i, j + 1), ring(i + 1, j + 1), ring(i + 1, j)]);
        }
    }
    for j in 0..seg {
        faces.push(vec![south, ring(rings - 1, j), ring(rings - 1, j + 1)]);
    }
    let mut mesh = Mesh { positions, faces };
    orient_outward(&mut mesh);
    mesh
}

fn cylinder(size: f32, seg: usize) -> Mesh {
    let seg = seg.clamp(6, 48);
    let r = size / 2.0;
    let mut positions = Vec::with_capacity(seg * 2);
    for j in 0..seg {
        let phi = std::f32::consts::TAU * j as f32 / seg as f32;
        positions.push([r * phi.cos(), -r, r * phi.sin()]);
    }
    for j in 0..seg {
        let phi = std::f32::consts::TAU * j as f32 / seg as f32;
        positions.push([r * phi.cos(), r, r * phi.sin()]);
    }
    let s = seg as u32;
    let mut faces = Vec::new();
    for j in 0..seg {
        let j1 = (j + 1) % seg;
        faces.push(vec![j as u32, j1 as u32, s + j1 as u32, s + j as u32]);
    }
    faces.push((0..seg).map(|j| s + j as u32).collect());
    faces.push((0..seg).rev().map(|j| j as u32).collect());
    let mut mesh = Mesh { positions, faces };
    orient_outward(&mut mesh);
    mesh
}

fn torus(size: f32, seg: usize) -> Mesh {
    let major = seg.clamp(8, 48);
    let minor = (seg / 2).clamp(4, 24);
    let big = size * 0.36;
    let small = size * 0.15;
    let mut positions = Vec::with_capacity(major * minor);
    for i in 0..major {
        let u = std::f32::consts::TAU * i as f32 / major as f32;
        for j in 0..minor {
            let v = std::f32::consts::TAU * j as f32 / minor as f32;
            let rr = big + small * v.cos();
            positions.push([rr * u.cos(), small * v.sin(), rr * u.sin()]);
        }
    }
    let idx = |i: usize, j: usize| -> u32 { ((i % major) * minor + (j % minor)) as u32 };
    let mut faces = Vec::new();
    for i in 0..major {
        for j in 0..minor {
            faces.push(vec![idx(i, j), idx(i + 1, j), idx(i + 1, j + 1), idx(i, j + 1)]);
        }
    }
    let mut mesh = Mesh { positions, faces };
    orient_outward(&mut mesh);
    mesh
}

/// Flip any face whose normal points toward the origin. Every primitive here
/// is star-shaped about the origin, so one pass is enough to guarantee outward
/// winding before the viewport or CSG sees it.
fn orient_outward(mesh: &mut Mesh) {
    for face in mesh.faces.iter_mut() {
        if face.len() < 3 {
            continue;
        }
        let mut centroid = [0.0f32; 3];
        for &i in face.iter() {
            for k in 0..3 {
                centroid[k] += mesh.positions[i as usize][k];
            }
        }
        let inv = 1.0 / face.len() as f32;
        for c in centroid.iter_mut() {
            *c *= inv;
        }
        let mut n = [0.0f32; 3];
        for k in 0..face.len() {
            let p = mesh.positions[face[k] as usize];
            let q = mesh.positions[face[(k + 1) % face.len()] as usize];
            n[0] += (p[1] - q[1]) * (p[2] + q[2]);
            n[1] += (p[2] - q[2]) * (p[0] + q[0]);
            n[2] += (p[0] - q[0]) * (p[1] + q[1]);
        }
        let dot = n[0] * centroid[0] + n[1] * centroid[1] + n[2] * centroid[2];
        if dot < 0.0 {
            face.reverse();
        }
    }
}

/// A named primitive. Unknown kinds fall back to an empty mesh so the caller
/// can report them.
pub fn primitive_mesh(kind: &str, size: f32, segments: usize) -> Mesh {
    let size = if size.is_finite() && size > 0.01 { size } else { 2.0 };
    let seg = segments.clamp(4, 48);
    match kind {
        "cube" => Mesh::cube(size),
        "subdivided" => subdivided_cube(size, segments.clamp(2, 24)),
        "sphere" => sphere(size, seg),
        "cylinder" => cylinder(size, seg),
        "torus" => torus(size, seg),
        "plane" | "grid" => grid_plane(size, seg),
        _ => Mesh::new(),
    }
}

/// Split every face that crosses the plane `axis = position` (0..1 across the
/// mesh bounds). Shared edges reuse one intersection vertex, so the cut is a
/// connected loop rather than a seam of doubled points.
pub fn loop_cut(mesh: &Mesh, axis: usize, position: f32) -> Mesh {
    let axis = axis.min(2);
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    for p in &mesh.positions {
        lo = lo.min(p[axis]);
        hi = hi.max(p[axis]);
    }
    if !lo.is_finite() || !hi.is_finite() {
        return mesh.clone();
    }
    let span = (hi - lo).max(1e-6);
    let plane = lo + span * position.clamp(0.02, 0.98);
    let eps = span * 1e-4;
    let mut out = mesh.clone();
    let mut dists: Vec<f32> = out
        .positions
        .iter()
        .map(|p| {
            let d = p[axis] - plane;
            if d.abs() < eps {
                0.0
            } else {
                d
            }
        })
        .collect();
    let mut edge_verts: BTreeMap<(u32, u32), u32> = BTreeMap::new();
    let mut next_faces: Vec<Vec<u32>> = Vec::with_capacity(mesh.faces.len() + 8);
    for face in &mesh.faces {
        let n = face.len();
        if n < 3 {
            next_faces.push(face.clone());
            continue;
        }
        let ds: Vec<f32> = face.iter().map(|&i| dists[i as usize]).collect();
        let has_front = ds.iter().any(|d| *d > 0.0);
        let has_back = ds.iter().any(|d| *d < 0.0);
        if !(has_front && has_back) {
            next_faces.push(face.clone());
            continue;
        }
        let mut a: Vec<u32> = Vec::new();
        let mut b: Vec<u32> = Vec::new();
        for k in 0..n {
            let i = face[k];
            let j = face[(k + 1) % n];
            let di = ds[k];
            let dj = ds[(k + 1) % n];
            if di <= 0.0 {
                a.push(i);
            }
            if di >= 0.0 {
                b.push(i);
            }
            if (di > 0.0 && dj < 0.0) || (di < 0.0 && dj > 0.0) {
                let key = if i < j { (i, j) } else { (j, i) };
                let vi = *edge_verts.entry(key).or_insert_with(|| {
                    let t = di / (di - dj);
                    let pi = out.positions[i as usize];
                    let pj = out.positions[j as usize];
                    let mut np = [0.0f32; 3];
                    for c in 0..3 {
                        np[c] = pi[c] + (pj[c] - pi[c]) * t;
                    }
                    np[axis] = plane;
                    out.positions.push(np);
                    dists.push(0.0);
                    (out.positions.len() - 1) as u32
                });
                a.push(vi);
                b.push(vi);
            }
        }
        let clean = |f: Vec<u32>| -> Vec<u32> {
            let mut out: Vec<u32> = Vec::with_capacity(f.len());
            for v in f {
                if out.last() != Some(&v) {
                    out.push(v);
                }
            }
            if out.len() > 1 && out.first() == out.last() {
                out.pop();
            }
            out
        };
        let ca = clean(a);
        let cb = clean(b);
        if ca.len() >= 3 && cb.len() >= 3 {
            next_faces.push(ca);
            next_faces.push(cb);
        } else {
            next_faces.push(face.clone());
        }
    }
    out.faces = next_faces;
    out
}

/// Box projection by flat region: faces that share an edge and have the same
/// normal form one flat patch, the patch is projected along its dominant axis
/// and every patch gets its own UV offset so islands never weld by accident.
fn box_project(mesh: &Mesh) -> UvMap {
    let mut map = UvMap::for_mesh(mesh);
    let n_faces = mesh.faces.len();
    let normals: Vec<[f32; 3]> = mesh
        .faces
        .iter()
        .map(|face| {
            let m = face.len();
            let mut n = [0.0f32; 3];
            for i in 0..m {
                let a = mesh.positions[face[i] as usize];
                let b = mesh.positions[face[(i + 1) % m] as usize];
                n[0] += (a[1] - b[1]) * (a[2] + b[2]);
                n[1] += (a[2] - b[2]) * (a[0] + b[0]);
                n[2] += (a[0] - b[0]) * (a[1] + b[1]);
            }
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-12);
            [n[0] / len, n[1] / len, n[2] / len]
        })
        .collect();

    // Union faces across shared edges when their normals agree.
    let mut parent: Vec<usize> = (0..n_faces).collect();
    fn find(parent: &mut [usize], x: usize) -> usize {
        let mut x = x;
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        for i in 0..face.len() {
            let a = face[i];
            let b = face[(i + 1) % face.len()];
            if a == b {
                continue;
            }
            edges.entry((a.min(b), a.max(b))).or_default().push(fi);
        }
    }
    for owners in edges.values() {
        for i in 0..owners.len() {
            for j in (i + 1)..owners.len() {
                let (fa, fb) = (owners[i], owners[j]);
                let na = normals[fa];
                let nb = normals[fb];
                let agree = na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2] > 0.999;
                if agree {
                    let (ra, rb) = (find(&mut parent, fa), find(&mut parent, fb));
                    if ra != rb {
                        parent[ra] = rb;
                    }
                }
            }
        }
    }

    let mut group_ids: BTreeMap<usize, usize> = BTreeMap::new();
    for fi in 0..n_faces {
        let root = find(&mut parent, fi);
        let next = group_ids.len();
        let gid = *group_ids.entry(root).or_insert(next);
        let n = normals[fi];
        let (ax, ay, az) = (n[0].abs(), n[1].abs(), n[2].abs());
        let (ua, va) = if ax >= ay && ax >= az {
            (1, 2)
        } else if ay >= az {
            (0, 2)
        } else {
            (0, 1)
        };
        let offset = gid as f32 * 100.0;
        for (ci, &vi) in mesh.faces[fi].iter().enumerate() {
            let p = mesh.positions[vi as usize];
            if ci < map.corners[fi].len() {
                map.corners[fi][ci] = [p[ua] + offset, p[va] + offset];
            }
        }
    }
    map
}

fn rebuild_faces(faces: Vec<Vec<u32>>) -> Vec<Vec<u32>> {
    let mut out = Vec::with_capacity(faces.len());
    for f in faces {
        let mut clean: Vec<u32> = Vec::with_capacity(f.len());
        for v in f {
            if !clean.contains(&v) {
                clean.push(v);
            }
        }
        if clean.len() >= 3 {
            out.push(clean);
        }
    }
    out
}

fn merge_verts(mesh: &mut Mesh, verts: &[usize]) {
    let mut uniq: Vec<usize> = Vec::new();
    for &v in verts {
        if !uniq.contains(&v) {
            uniq.push(v);
        }
    }
    if uniq.len() < 2 {
        return;
    }
    let mut c = [0.0f32; 3];
    for &i in &uniq {
        for (slot, value) in c.iter_mut().zip(mesh.positions[i]) {
            *slot += value;
        }
    }
    let count = uniq.len() as f32;
    c = c.map(|value| value / count);
    // Every selected vertex moves to the centroid; faces keep only the first
    // one, and the leftovers are coincident so `weld` can drop them.
    for &i in &uniq {
        mesh.positions[i] = c;
    }
    let keep = uniq[0] as u32;
    let faces = mesh
        .faces
        .iter()
        .map(|f| {
            f.iter()
                .map(|v| if uniq.iter().any(|&u| u as u32 == *v) { keep } else { *v })
                .collect::<Vec<u32>>()
        })
        .collect();
    mesh.faces = rebuild_faces(faces);
}

fn weld_mesh(mesh: &mut Mesh, distance: f32) {
    let count = mesh.positions.len();
    // target[i] is the kept vertex (old index) that vertex i collapses onto.
    let mut target: Vec<u32> = vec![0; count];
    let mut kept: Vec<usize> = Vec::new();
    for i in 0..count {
        let p = mesh.positions[i];
        let found = kept.iter().position(|&k| dist(mesh.positions[k], p) <= distance);
        match found {
            Some(pos) => target[i] = kept[pos] as u32,
            None => {
                kept.push(i);
                target[i] = i as u32;
            }
        }
    }
    if kept.len() == count {
        return;
    }
    // Kept vertices move to the front, so old indices need remapping too.
    let mut old_to_new = vec![0u32; count];
    for (new_i, &old_i) in kept.iter().enumerate() {
        old_to_new[old_i] = new_i as u32;
    }
    let positions: Vec<[f32; 3]> = kept.iter().map(|&i| mesh.positions[i]).collect();
    let faces = mesh
        .faces
        .iter()
        .map(|f| {
            f.iter()
                .map(|v| old_to_new[target[*v as usize] as usize])
                .collect::<Vec<u32>>()
        })
        .collect();
    mesh.positions = positions;
    mesh.faces = rebuild_faces(faces);
}

/* ------------------------------------------------------------------- tests */

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Json {
        super::super::parse_args(text)
    }

    #[test]
    fn primitives_are_outward_and_closed() {
        for kind in ["cube", "subdivided", "sphere", "cylinder", "torus"] {
            let mesh = primitive_mesh(kind, 2.0, 8);
            assert!(!mesh.faces.is_empty(), "{kind} has faces");
            assert!(mesh.is_closed(), "{kind} is closed");
            assert!(mesh.area() > 1.0, "{kind} has area: {}", mesh.area());
            // Outward: the signed volume from face normals is positive.
            let mut volume = 0.0f32;
            for tri in mesh.triangles() {
                let a = mesh.positions[tri[0] as usize];
                let b = mesh.positions[tri[1] as usize];
                let c = mesh.positions[tri[2] as usize];
                volume += (a[0] * (b[1] * c[2] - b[2] * c[1])
                    - a[1] * (b[0] * c[2] - b[2] * c[0])
                    + a[2] * (b[0] * c[1] - b[1] * c[0]))
                    / 6.0;
            }
            assert!(volume > 0.0, "{kind} winding points inward: volume {volume}");
        }
        assert!(primitive_mesh("nope", 1.0, 8).faces.is_empty());
    }

    #[test]
    fn mesh_operations_reshape_and_undo() {
        let mut m = ModelState::new();
        let cube = m.exec("mesh", "primitive", &args("{\"kind\":\"cube\",\"size\":2}"));
        assert!(cube.contains("\"faces\":6") && cube.contains("\"verts\":8"), "{cube}");
        let ex = m.exec("mesh", "extrude", &args("{\"faces\":[0],\"offset\":0.5}"));
        assert!(ex.contains("\"ok\":true") && m.mesh.faces.len() > 6, "{ex}");
        let before = m.mesh.faces.len();
        let bev = m.exec("mesh", "bevel", &args("{\"faces\":[0],\"inset\":0.15,\"lift\":0.05}"));
        assert!(bev.contains("\"ok\":true"), "{bev}");
        assert_ne!(m.mesh.faces.len(), before);
        let sub = m.exec("mesh", "subdivide", &args("{\"levels\":1}"));
        assert!(sub.contains("\"ok\":true"));
        assert!(m.mesh.faces.len() >= 24);
        assert!(m.exec("mesh", "extrude", &args("{\"faces\":[99]}")).contains("outside the mesh"));
        assert!(m.exec("mesh", "extrude", &args("{\"faces\":[]}")).contains("select at least one face"));
    }

    #[test]
    fn loop_cut_splits_a_cube_into_a_ring() {
        let cube = Mesh::cube(2.0);
        let cut = loop_cut(&cube, 0, 0.5);
        assert_eq!(cut.positions.len(), 12, "four new vertices on the cut plane");
        assert_eq!(cut.faces.len(), 10, "four side faces become eight, caps stay");
        assert!(cut.is_closed());
        let verts: Vec<_> = cut.positions.iter().filter(|p| p[0].abs() < 1e-5).collect();
        assert_eq!(verts.len(), 4);
        // A single triangle is split too: the cut plane always spans the mesh
        // bounds, so the two edges that cross it gain one shared vertex each.
        let tri = Mesh { positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], faces: vec![vec![0, 1, 2]] };
        let split = loop_cut(&tri, 0, 0.5);
        assert_eq!(split.positions.len(), 5, "two edges cross the plane");
        assert_eq!(split.faces.len(), 2, "one triangle becomes a triangle and a quad");
        assert!(split.positions.iter().all(|p| p[0].is_finite()));
    }

    #[test]
    fn merge_and_weld_remove_vertices() {
        let mut m = ModelState::new();
        m.exec("mesh", "primitive", &args("{\"kind\":\"cube\",\"size\":2}"));
        let merged = m.exec("mesh", "merge", &args("{\"indices\":[0,1]}"));
        assert!(merged.contains("\"ok\":true"), "{merged}");
        assert_eq!(m.mesh.positions.len(), 8, "merge keeps the first vertex");
        let welded = m.exec("mesh", "weld", &args("{\"distance\":0.01}"));
        // Two vertices now coincide, so weld removes one.
        assert!(welded.contains("\"ok\":true"), "{welded}");
        assert_eq!(m.mesh.positions.len(), 7);
        assert!(m.exec("mesh", "merge", &args("{\"indices\":[0]}")).contains("at least two"));
    }

    #[test]
    fn boolean_changes_topology_and_uv_tools_work() {
        let mut m = ModelState::new();
        m.exec("mesh", "primitive", &args("{\"kind\":\"cube\",\"size\":2}"));
        let reply = m.exec("mesh", "boolean", &args("{\"op\":\"subtract\",\"primitive\":\"cube\",\"size\":1.0,\"offset\":[1.0,0,0]}"));
        assert!(reply.contains("\"ok\":true"), "{}", &reply[..reply.len().min(300)]);
        assert!(m.mesh.faces.len() > 12);
        let uv = m.exec("uv", "planar", &args("{\"axis\":2}"));
        assert!(uv.contains("\"corners\""), "{}", &uv[uv.len().saturating_sub(160)..]);
        let unwrapped = m.exec("uv", "unwrap", &args("{\"padding\":0.02}"));
        assert!(unwrapped.contains("\"utilisation\""));
        assert!(unwrapped.contains("\"overlaps\":0"), "{}", &unwrapped[unwrapped.len().saturating_sub(160)..]);
        let cyl = m.exec("uv", "cylindrical", &args("{}"));
        assert!(cyl.contains("Cylindrical"));
    }

    #[test]
    fn sculpt_brushes_move_vertices_and_mask_protects() {
        let mut m = ModelState::new();
        m.exec("mesh", "primitive", &args("{\"kind\":\"sphere\",\"size\":1.6,\"segments\":10}"));
        let before = m.mesh.positions.clone();
        let clay = m.exec("sculpt", "dab", &args("{\"brush\":\"clay\",\"centre\":[0,0.8,0],\"radius\":0.5,\"strength\":0.4}"));
        assert!(clay.contains("\"ok\":true"), "{clay}");
        let moved: usize = clay.split("\"moved\":").nth(1).and_then(|s| s.split(',').next()).and_then(|s| s.parse().ok()).unwrap_or(0);
        assert!(moved > 0, "clay moved vertices");
        let after_clay = m.mesh.positions.clone();
        assert!(m.mesh.positions.iter().zip(before.iter()).any(|(a, b)| (a[1] - b[1]).abs() > 1e-4));

        // Mask the top, then try to grab it: nothing moves up there.
        let mask = m.exec("sculpt", "dab", &args("{\"brush\":\"mask\",\"centre\":[0,0.8,0],\"radius\":0.6,\"strength\":1.0,\"invert\":false}"));
        assert!(mask.contains("\"masked\":"));
        assert!(m.mask_count() > 0);
        let masked_before = m.mesh.positions.clone();
        let grab = m.exec("sculpt", "dab", &args("{\"brush\":\"grab\",\"centre\":[0,0.8,0],\"radius\":0.6,\"delta\":[0.5,0,0]}"));
        assert!(grab.contains("\"moved\":0"), "{grab}");
        assert_eq!(m.mesh.positions, masked_before);
        m.exec("sculpt", "clear_mask", &args("{}"));
        let grab2 = m.exec("sculpt", "dab", &args("{\"brush\":\"grab\",\"centre\":[0,0.8,0],\"radius\":0.6,\"delta\":[0.5,0,0]}"));
        assert!(!grab2.contains("\"moved\":0"), "unmasked grab moves");
        assert_ne!(m.mesh.positions, masked_before);

        for brush in ["smooth", "inflate", "pinch", "flatten", "draw"] {
            let r = m.exec("sculpt", "dab", &args(&format!("{{\"brush\":\"{brush}\",\"centre\":[0,0.8,0],\"radius\":0.6,\"strength\":0.3}}")));
            assert!(r.starts_with("{\"ok\":true"), "{brush}: {r}");
        }
        let _ = after_clay;
        assert!(m.exec("sculpt", "dab", &args("{\"brush\":\"grab\",\"centre\":[0,0,0],\"radius\":0.5}")).contains("needs a delta"));
        assert!(m.exec("sculpt", "dab", &args("{\"brush\":\"nope\",\"centre\":[0,0,0]}")).contains("unknown brush"));
        assert!(m.exec("mesh", "undo", &args("{}")).starts_with("{\"ok\":true"));
    }

    #[test]
    fn texture_paint_and_material_preview_are_real() {
        let mut m = ModelState::new();
        let px = m.texture_pixels();
        assert_eq!(px.len(), 256 * 256 * 4);
        let paint = m.exec("texture", "stroke", &args("{\"from\":[0.2,0.2],\"to\":[0.8,0.8],\"color\":\"#4a9eff\",\"radius\":18,\"hardness\":1.0,\"flow\":1.0}"));
        assert!(paint.contains("\"painted\":"), "{paint}");
        assert!(!paint.contains("\"painted\":0"));
        let at = 0.5f32 * 256.0;
        let p = m.tex.get(at as usize, at as usize);
        assert_eq!(&p[..3], &[0x4a, 0x9e, 0xff], "the stroke painted the line colour");
        let pick = m.exec("texture", "pick", &args("{\"at\":[0.5,0.5]}"));
        assert!(pick.contains("\"color\":\"#4a9eff\""), "{pick}");
        let erase = m.exec("texture", "stroke", &args("{\"from\":[0.5,0.5],\"to\":[0.5,0.5],\"radius\":8,\"hardness\":1.0,\"flow\":1.0,\"erase\":true}"));
        assert!(erase.contains("\"ok\":true"));
        assert_eq!(m.tex.get(at as usize, at as usize)[3], 0, "eraser cleared alpha");
        assert!(m.exec("texture", "fill", &args("{\"color\":\"#123456\"}")).contains("\"ok\":true"));
        assert_eq!(m.tex.get(0, 0), [0x12, 0x34, 0x56, 255]);
        assert!(m.exec("texture", "fill", &args("{\"color\":\"nope\"}")).contains("must be #rrggbb"));

        let state = m.exec("material", "state", &args("{}"));
        assert!(state.contains("\"preset\":\"matte\""));
        let plastic = m.exec("material", "preset", &args("{\"name\":\"plastic\"}"));
        assert!(plastic.contains("\"albedo\":\"#4a9eff\""), "{plastic}");
        let chrome = m.exec("material", "preset", &args("{\"name\":\"chrome\"}"));
        assert!(chrome.contains("\"metallic\":1"));
        let set = m.exec("material", "set", &args("{\"roughness\":0.8,\"metallic\":0.2}"));
        assert!(set.contains("\"roughness\":0.8") && set.contains("\"preset\":\"custom\""), "{set}");
        assert!(m.exec("material", "preset", &args("{\"name\":\"gold\"}")).contains("no material preset"));
        // The preview has opaque pixels inside the sphere and transparent corners.
        assert_eq!(m.preview.len(), PREVIEW_SIZE * PREVIEW_SIZE * 4);
        let centre = (PREVIEW_SIZE / 2 * PREVIEW_SIZE + PREVIEW_SIZE / 2) * 4;
        assert_eq!(m.preview[centre + 3], 255);
        assert!(m.preview[centre] > 0 || m.preview[centre + 1] > 0 || m.preview[centre + 2] > 0);
        assert_eq!(m.preview[3], 0, "corner stays transparent");
        // Two different presets must shade differently.
        let matte_preview = m.preview.clone();
        m.exec("material", "preset", &args("{\"name\":\"chrome\"}"));
        assert_ne!(matte_preview[(PREVIEW_SIZE / 2 * PREVIEW_SIZE + PREVIEW_SIZE / 2 - 10) * 4..][..3], m.preview[(PREVIEW_SIZE / 2 * PREVIEW_SIZE + PREVIEW_SIZE / 2 - 10) * 4..][..3]);
    }

    #[test]
    fn subdividing_a_dense_mesh_is_refused() {
        let mut m = ModelState::new();
        // The starter sculpt mesh has 600 faces; two levels would be 9,600.
        let reply = m.exec("mesh", "subdivide", &args("{\"levels\":2}"));
        assert!(reply.contains("exceed"), "{reply}");
        assert_eq!(m.mesh.faces.len(), 600);
    }
}
