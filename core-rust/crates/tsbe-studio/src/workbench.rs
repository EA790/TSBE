//! workbench — the state behind the Studio workspace pages.
//!
//! Viewport, Modeling, Animation, Files, Terminal and Code Editor all read and
//! write through this one Rust-owned workbench: a modelling document (mesh,
//! sculpt mask, UV map, paint texture, PBR material), an animation document
//! (timeline, rig, IK, mocap, tilemap, pixel sprite, visual script) and a
//! virtual project filesystem with its terminal.
//!
//! Every operation takes a JSON argument object and returns a JSON reply, the
//! same convention as the scene session. The browser holds view state only.

pub mod anim;
pub mod csg;
pub mod fs;
pub mod model;

pub use anim::AnimState;
pub use fs::FsState;
pub use model::ModelState;

use crate::json::Json;
use crate::studio_session::Session;
use std::collections::BTreeMap;

/* ---------------------------------------------------------------- helpers */

/// Escape a string for inclusion inside a JSON string literal.
pub fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 8);
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Trim a float to four decimals without a trailing dot or zeroes.
pub fn num(value: f32) -> String {
    if !value.is_finite() {
        return "0".into();
    }
    let mut text = format!("{value:.4}");
    while text.contains('.') && (text.ends_with('0') || text.ends_with('.')) {
        text.pop();
    }
    if text.is_empty() || text == "-" || text == "-0" {
        return "0".into();
    }
    text
}

pub fn ok(extra: &str) -> String {
    if extra.is_empty() {
        "{\"ok\":true}".into()
    } else {
        format!("{{\"ok\":true,{extra}}}")
    }
}

pub fn err(message: impl AsRef<str>) -> String {
    format!("{{\"ok\":false,\"error\":\"{}\"}}", esc(message.as_ref()))
}

pub fn arg<'a>(args: &'a Json, key: &str) -> Option<&'a Json> {
    args.as_object().and_then(|map| map.get(key))
}

pub fn arg_f(args: &Json, key: &str, default: f32) -> f32 {
    match arg(args, key) {
        Some(Json::Number(n)) if n.is_finite() => *n as f32,
        _ => default,
    }
}

pub fn arg_i(args: &Json, key: &str, default: i64) -> i64 {
    match arg(args, key) {
        Some(Json::Number(n)) if n.is_finite() => *n as i64,
        _ => default,
    }
}

pub fn arg_b(args: &Json, key: &str, default: bool) -> bool {
    match arg(args, key) {
        Some(Json::Bool(b)) => *b,
        _ => default,
    }
}

pub fn arg_s(args: &Json, key: &str, default: &str) -> String {
    match arg(args, key) {
        Some(Json::Text(t)) => t.clone(),
        _ => default.to_string(),
    }
}

pub fn arg_fs(args: &Json, key: &str) -> Vec<f32> {
    match arg(args, key) {
        Some(Json::Array(items)) => items
            .iter()
            .map(|v| match v {
                Json::Number(n) if n.is_finite() => *n as f32,
                _ => 0.0,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn arg_ints(args: &Json, key: &str) -> Vec<usize> {
    match arg(args, key) {
        Some(Json::Array(items)) => items
            .iter()
            .filter_map(|v| match v {
                Json::Number(n) if n.is_finite() && *n >= 0.0 => Some(*n as usize),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// `#rrggbb` or `#rgb` to sRGB bytes.
pub fn hex_rgb(hex: &str) -> Option<[u8; 3]> {
    let hex = hex.trim().trim_start_matches('#');
    if hex.len() == 3 {
        let mut out = [0u8; 3];
        for i in 0..3 {
            let d = u8::from_str_radix(&hex[i..i + 1], 16).ok()?;
            out[i] = d * 17;
        }
        return Some(out);
    }
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    Some([
        u8::from_str_radix(&hex[0..2], 16).ok()?,
        u8::from_str_radix(&hex[2..4], 16).ok()?,
        u8::from_str_radix(&hex[4..6], 16).ok()?,
    ])
}

pub fn hex3(hex: &str) -> String {
    match hex_rgb(hex) {
        Some(c) => format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
        None => "#000000".into(),
    }
}

/// Parse the JSON argument object the wasm bridge received.
pub fn parse_args(text: &str) -> Json {
    let trimmed = text.trim();
    let source = if trimmed.is_empty() { "{}" } else { trimmed };
    json::parse(source).unwrap_or_else(|_| Json::Object(BTreeMap::new()))
}

use crate::json;

/* -------------------------------------------------------------- workbench */

pub struct Workbench {
    pub model: ModelState,
    pub anim: AnimState,
    pub fs: FsState,
}

impl Default for Workbench {
    fn default() -> Self {
        Workbench::new()
    }
}

impl Workbench {
    pub fn new() -> Workbench {
        Workbench { model: ModelState::new(), anim: AnimState::new(), fs: FsState::new() }
    }

    /// Copy a scene mesh into the modelling document.
    pub fn pull(&mut self, mesh: crate::mesh::Mesh) {
        self.model.pull(mesh);
    }

    /// Copy the modelling mesh onto the selected scene node (creating a mesh
    /// node when the scene has none) and refresh the sculpt target.
    pub fn apply(&mut self, session: &mut Session) -> String {
        let target = session
            .selection
            .filter(|id| session.meshes.contains_key(id))
            .or_else(|| session.meshes.keys().next().copied());
        let id = match target {
            Some(id) => {
                session.selection = Some(id);
                id
            }
            None => session.add_node("mesh"),
        };
        let mesh = self.model.mesh.clone();
        let (verts, faces) = (mesh.positions.len(), mesh.faces.len());
        session.meshes.insert(id, mesh.clone());
        session.sculpt = crate::sculpt::Sculptor::new(mesh);
        session.sculpt_node = id;
        session.dirty = true;
        session.log("info", format!("Applied workbench mesh to node {id}: {verts} verts, {faces} faces"));
        format!(
            "{{\"ok\":true,\"id\":{id},\"state\":{},\"doc\":{}}}",
            session.scene_json(),
            self.model.state_json()
        )
    }

    /// Route one page operation.
    ///
    /// `scene` forwards script lines to the editing session (terminal `run`),
    /// `run_checks` runs the Studio feature suite (terminal `build`).
    pub fn exec(
        &mut self,
        ns: &str,
        op: &str,
        args: &Json,
        scene: &mut dyn FnMut(&str) -> Result<String, String>,
        run_checks: &mut dyn FnMut() -> (usize, usize, usize),
    ) -> String {
        match ns {
            "mesh" | "sculpt" | "uv" | "texture" | "material" => self.model.exec(ns, op, args),
            "timeline" | "rig" | "ik" | "mocap" | "tiles" | "pixel" | "vscript" => {
                self.anim.exec(ns, op, args)
            }
            "fs" | "term" => self.fs.exec(ns, op, args, scene, run_checks),
            _ => err(format!("unknown workbench namespace {ns:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Json {
        parse_args(text)
    }

    #[test]
    fn dispatches_every_namespace() {
        let mut wb = Workbench::new();
        let mut scene = |_cmd: &str| -> Result<String, String> { Ok("ok".into()) };
        let mut checks = || (1usize, 1usize, 0usize);
        let cases: &[(&str, &str, &str)] = &[
            ("mesh", "state", "\"verts\""),
            ("sculpt", "state", "\"masked\""),
            ("uv", "state", "\"corners\""),
            ("texture", "state", "\"width\""),
            ("material", "state", "\"params\""),
            ("timeline", "state", "\"tracks\""),
            ("rig", "state", "\"bones\""),
            ("ik", "two_bone", "\"end\""),
            ("mocap", "demo", "\"frames\""),
            ("tiles", "state", "\"tiles\""),
            ("pixel", "state", "\"size\""),
            ("fs", "state", "\"files\""),
            ("term", "exec", "\"output\""),
            ("vscript", "default", "entry"),
        ];
        for (ns, op, needle) in cases {
            let extra = match *ns {
                "ik" => "{\"root\":[0,0,0],\"target\":[0.6,0.3,0],\"pole\":[0,0,1],\"l1\":0.5,\"l2\":0.5}",
                "term" => "{\"line\":\"help\"}",
                _ => "{}",
            };
            let reply = wb.exec(ns, op, &args(extra), &mut scene, &mut checks);
            assert!(reply.starts_with("{\"ok\":true"), "{ns}.{op} failed: {reply}");
            assert!(reply.contains(needle), "{ns}.{op} reply missing {needle}: {}", &reply[..reply.len().min(200)]);
        }
        let bad = wb.exec("nope", "state", &args("{}"), &mut scene, &mut checks);
        assert!(bad.contains("unknown workbench namespace"));
    }

    #[test]
    fn apply_writes_the_selected_scene_mesh() {
        let mut wb = Workbench::new();
        let mut session = Session::new_project("Apply");
        let id = session.selection.expect("the starter scene selects the cube");
        let mut scene = |_cmd: &str| -> Result<String, String> { Ok(String::new()) };
        let mut checks = || (0usize, 0usize, 0usize);
        let reply = wb.exec(
            "mesh",
            "primitive",
            &args("{\"kind\":\"sphere\",\"size\":1.2,\"segments\":8}"),
            &mut scene,
            &mut checks,
        );
        assert!(reply.contains("\"primitive\":\"sphere\""));
        let applied = wb.apply(&mut session);
        assert!(applied.contains("\"ok\":true"));
        let mesh = session.meshes.get(&id).expect("mesh stays on the cube node");
        assert!(mesh.faces.len() > 20, "the sphere replaced the subdivided cube");
        assert_eq!(session.sculpt_node, id);
        assert!(wb.pull_check());
    }

    impl Workbench {
        fn pull_check(&mut self) -> bool {
            let mesh = crate::mesh::Mesh::cube(1.0);
            self.pull(mesh.clone());
            self.model.mesh.faces.len() == mesh.faces.len() && self.model.mesh.positions.len() == 8
        }
    }

    #[test]
    fn helpers_format_and_escape() {
        assert_eq!(esc("a\"b\n"), "a\\\"b\\n");
        assert_eq!(num(1.5), "1.5");
        assert_eq!(num(-0.00001), "0");
        assert_eq!(hex_rgb("#4a9eff"), Some([0x4a, 0x9e, 0xff]));
        assert_eq!(hex_rgb("abc"), Some([0xaa, 0xbb, 0xcc]));
        assert_eq!(hex3("4A9EFF"), "#4a9eff");
        assert_eq!(hex_rgb("nope"), None);
        assert_eq!(parse_args("not json").as_object().map(|m| m.is_empty()), Some(true));
        assert_eq!(parse_args("").as_object().map(|m| m.is_empty()), Some(true));
    }
}
