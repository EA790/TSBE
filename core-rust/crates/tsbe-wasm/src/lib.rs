//! The wasm bridge.
//!
//! Everything crosses as a string of JSON. That keeps the boundary debuggable
//! (you can log exactly what Rust returned), avoids `serde` in the wasm bundle,
//! and means React needs no generated type declarations to stay in step.
//!
//! The host calls `run_all_json()` to gate the core and the individual functions
//! for real work. `run_all` comes from `tsbe-engine`, so the wasm module and the
//! native library necessarily report the same four subsystems.

use std::cell::RefCell;
use std::collections::BTreeMap;

use tsbe_core::ai;
use tsbe_core::ui::UiState;
use tsbe_engine as engine;
use tsbe_nav::{build_navmesh, find_path, navmesh_path, smooth_path, Grid, NavConfig};
use tsbe_physics::World;
use tsbe_studio::budget::DeviceSpecs;
use tsbe_studio::audio_backends;
use tsbe_studio::editor::{check_device, check_measured, main_menu, Measurement};
use tsbe_studio::json::{self, Json};
use tsbe_studio::settings::{
    EditorSettings, ProjectSettings, RecentProjects, EDITOR_SETTINGS_FILE, PROJECT_FILE,
};
use wasm_bindgen::prelude::*;

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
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

fn json_string(text: &str) -> String {
    format!("\"{}\"", escape(text))
}

/// Core version, so a stale artefact is visible from the browser console.
#[wasm_bindgen]
pub fn core_version() -> String {
    tsbe_core::VERSION.to_string()
}

/// Runs every subsystem's checks and returns
/// `[{"key":"physics","name":"…","checks":12,"ok":true,"failures":[]}, …]`.
#[wasm_bindgen]
pub fn run_all_json() -> String {
    tsbe_core::feature::reports_json(&engine::run_all())
}

thread_local! {
    /// One surface per browser tab. Commands mutate it; the view never does.
    static UI_STATE: RefCell<UiState> = RefCell::new(UiState::new());
}

/// The realm surface: turn, treasury, provinces and recent log.
#[wasm_bindgen]
pub fn ui_surface_json() -> String {
    UI_STATE.with(|state| state.borrow().surface_json())
}

/// Applies one interface command and returns the new surface, or `{"error":…}`.
#[wasm_bindgen]
pub fn ui_command_json(command: &str, arg: &str) -> String {
    UI_STATE.with(|state| {
        let mut state = state.borrow_mut();
        match state.apply(command, arg) {
            Ok(()) => state.surface_json(),
            Err(error) => format!("{{\"error\":{}}}", json_string(&error)),
        }
    })
}

#[wasm_bindgen]
pub fn feature_keys_json() -> String {
    let keys = engine::feature_keys();
    let quoted: Vec<String> = keys.iter().map(|key| json_string(key)).collect();
    format!("[{}]", quoted.join(","))
}

/// Drops a sphere from `height` and returns the settled state as JSON.
#[wasm_bindgen]
pub fn drop_sphere_json(height: f64, radius: f64) -> String {
    if !height.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return "{\"error\":\"height and radius must be finite, radius positive\"}".to_string();
    }
    let mut world = World::new();
    world.add_ground(0.0, 20.0);
    let ball = world.add_sphere([0.0, height, 0.0], radius, 1.0);
    for _ in 0..900 {
        world.step();
    }
    let y = world.position(ball)[1];
    format!(
        "{{\"y\":{:.9},\"sleeping\":{},\"steps\":{}}}",
        y,
        world.is_sleeping(ball),
        world.steps()
    )
}

/// Path between two cells of a map given as rows of `.` and `#`.
#[wasm_bindgen]
pub fn find_path_json(rows: &str, start_x: i32, start_y: i32, goal_x: i32, goal_y: i32) -> String {
    let lines: Vec<&str> = rows.split('\n').filter(|line| !line.is_empty()).collect();
    if lines.is_empty() {
        return "{\"error\":\"the map is empty\"}".to_string();
    }
    let width = lines[0].len();
    if lines.iter().any(|line| line.len() != width) {
        return "{\"error\":\"every map row must be the same width\"}".to_string();
    }
    let grid = Grid::from_rows(&lines);
    match find_path(&grid, (start_x, start_y), (goal_x, goal_y)) {
        None => "{\"path\":null,\"length\":0}".to_string(),
        Some(path) => {
            let smoothed = smooth_path(&grid, &path);
            let cells: Vec<String> = smoothed
                .iter()
                .map(|(x, y)| format!("[{x},{y}]"))
                .collect();
            format!(
                "{{\"path\":[{}],\"length\":{},\"raw\":{}}}",
                cells.join(","),
                smoothed.len(),
                path.len()
            )
        }
    }
}

/// Builds a Recast navmesh and paths across it.
///
/// Returns polygon count plus the centroid chain, so the UI can draw the route
/// it will actually steer along rather than a grid approximation.
#[wasm_bindgen]
pub fn navmesh_path_json(rows: &str, from_x: f32, from_z: f32, to_x: f32, to_z: f32) -> String {
    let lines: Vec<&str> = rows.split('\n').filter(|line| !line.is_empty()).collect();
    if lines.is_empty() {
        return "{\"error\":\"the map is empty\"}".to_string();
    }
    let width = lines[0].len();
    if lines.iter().any(|line| line.len() != width) {
        return "{\"error\":\"every map row must be the same width\"}".to_string();
    }
    if !(from_x.is_finite() && from_z.is_finite() && to_x.is_finite() && to_z.is_finite()) {
        return "{\"error\":\"coordinates must be finite\"}".to_string();
    }
    let grid = Grid::from_rows(&lines);
    let config = NavConfig::default();
    let Some(mesh) = build_navmesh(&grid, config) else {
        return "{\"error\":\"the level has no walkable cell\"}".to_string();
    };
    let reach = config.game_cell * 3.0;
    match navmesh_path(&mesh, [from_x, from_z], [to_x, to_z], reach) {
        None => format!("{{\"polygons\":{},\"path\":null}}", mesh.polygon_count()),
        Some(points) => {
            let list: Vec<String> = points
                .iter()
                .map(|p| format!("[{:.4},{:.4},{:.4}]", p[0], p[1], p[2]))
                .collect();
            format!(
                "{{\"polygons\":{},\"path\":[{}],\"length\":{}}}",
                mesh.polygon_count(),
                list.join(","),
                points.len()
            )
        }
    }
}

/// The AI's choice for two named considerations, as JSON.
#[wasm_bindgen]
pub fn decide_json(attack_pressure: f64, threat: f64) -> String {
    let attack = ai::Action::new("attack", 0.1)
        .with(ai::Consideration::new("weakness", 0.9, attack_pressure))
        .with(ai::Consideration::new("supply", 0.5, 0.6));
    let fortify =
        ai::Action::new("fortify", 0.1).with(ai::Consideration::new("threat", 0.8, threat));
    match ai::decide(&[attack, fortify]) {
        None => "{\"choice\":null}".to_string(),
        Some(decision) => format!(
            "{{\"choice\":{},\"score\":{:.9}}}",
            json_string(decision.name),
            decision.score
        ),
    }
}

/// Number of assertions the core runs, so the UI gate can compare totals.
#[wasm_bindgen]
pub fn total_checks() -> usize {
    engine::total_checks()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_is_json_with_every_feature() {
        let json = run_all_json();
        assert!(json.starts_with('['));
        assert!(json.ends_with(']'));
        for key in ["physics", "navigation", "render", "ai"] {
            assert!(json.contains(&format!("\"{key}\"")), "missing {key} in {json}");
        }
        assert!(!json.contains("\"ok\":false"), "a feature failed: {json}");
    }

    #[test]
    fn a_dropped_sphere_reports_its_resting_height() {
        // Rapier settles a ball within a fraction of a millimetre of the radius.
        let json = drop_sphere_json(4.0, 0.5);
        let y: f64 = json
            .split("\"y\":")
            .nth(1)
            .and_then(|rest| rest.split(',').next())
            .and_then(|value| value.parse().ok())
            .unwrap_or(-1.0);
        assert!((y - 0.5).abs() < 1e-3, "unexpected: {json}");
    }

    #[test]
    fn a_navmesh_query_reports_polygons_and_a_path() {
        let room = "............\n............\n............\n............\n............\n............\n............\n............";
        let json = navmesh_path_json(room, 0.5, 0.5, 11.5, 7.5);
        assert!(json.contains("\"polygons\":") && !json.contains("\"polygons\":0"), "{json}");
        assert!(json.contains("\"path\":[["), "{json}");
        assert!(!json.contains("null"), "{json}");
    }

    #[test]
    fn bad_input_returns_an_error_field() {
        assert!(drop_sphere_json(f64::NAN, 1.0).contains("error"));
        assert!(find_path_json("", 0, 0, 1, 1).contains("error"));
        assert!(find_path_json("..\n.", 0, 0, 1, 0).contains("error"));
    }

    #[test]
    fn a_wall_is_walked_around() {
        let json = find_path_json("...\n.#.\n...", 0, 1, 2, 1);
        assert!(json.contains("\"path\":[["), "unexpected: {json}");
        assert!(!json.contains("null"));
    }

    #[test]
    fn escaping_keeps_json_valid() {
        assert_eq!(escape("a\"b\\c"), "a\\\"b\\\\c");
        assert_eq!(escape("line\nbreak"), "line\\nbreak");
    }
}

/* ------------------------------------------------------------------ studio */

fn json_object(pairs: Vec<(&str, Json)>) -> Json {
    let mut map = BTreeMap::new();
    for (key, value) in pairs {
        map.insert(key.to_string(), value);
    }
    Json::Object(map)
}

fn device_specs(profile: &str) -> DeviceSpecs {
    match profile.trim().to_lowercase().as_str() {
        "mobile" | "target" => DeviceSpecs::target_mobile(),
        "low" => DeviceSpecs::low_end(),
        _ => DeviceSpecs::high_end(),
    }
}

/// The Device Specs Check for one of the three profiles the shell can infer.
///
/// The browser cannot measure triangle throughput, so this is honest about the
/// profile it used: the panel shows the profile name beside the numbers instead
/// of presenting a guess as a reading.
#[wasm_bindgen]
pub fn studio_device_json(profile: &str) -> String {
    let specs = device_specs(profile);
    let report = check_device(&specs);
    let reasons = Json::Array(report.reasons.iter().map(|r| Json::text(r.clone())).collect());
    json::write(&json_object(vec![
        ("profile", Json::text(profile.trim().to_lowercase())),
        ("device", Json::text(specs.name.clone())),
        ("ram_mb", Json::int(specs.ram_mb as i64)),
        ("triangles", Json::int(report.triangles as i64)),
        ("models", Json::int(report.models as i64)),
        ("quality", Json::text(report.quality.as_str())),
        ("quality_title", Json::text(report.quality.title())),
        ("meets_floor", Json::Bool(report.meets_floor)),
        ("summary", Json::text(report.summary())),
        ("gi_allowed", Json::Bool(report.gi_allowed)),
        ("virtual_geometry_allowed", Json::Bool(report.virtual_geometry_allowed)),
        ("volumetric_fog_allowed", Json::Bool(report.volumetric_fog_allowed)),
        ("reasons", reasons),
    ]))
}

/// The Device Specs Check from numbers the browser measured itself.
///
/// The caller supplies the WebGL renderer string, the triangles sustained in a
/// 60 fps frame, the frame time, the fill rate and `deviceMemory`. Rust decides
/// the tier, so the browser cannot award itself a quality level. `measured`
/// in the reply is what the panel uses to distinguish a reading from a guess.
#[wasm_bindgen]
pub fn studio_device_measured_json(
    renderer: &str,
    vendor: &str,
    triangles_per_frame: f64,
    frame_ms: f64,
    fill_mpps: f64,
    ram_mb: f64,
) -> String {
    let sane = |value: f64| if value.is_finite() && value >= 0.0 { value } else { 0.0 };
    let measurement = Measurement {
        renderer: renderer.chars().take(160).collect(),
        vendor: vendor.chars().take(120).collect(),
        triangles_per_frame: sane(triangles_per_frame).min(1e9) as u64,
        frame_ms: sane(frame_ms),
        fill_mpps: sane(fill_mpps),
        ram_mb: sane(ram_mb).min(1e6) as u32,
    };
    let report = check_measured(&measurement);
    let reasons = Json::Array(report.reasons.iter().map(|r| Json::text(r.clone())).collect());
    json::write(&json_object(vec![
        ("profile", Json::text("measured")),
        ("device", Json::text(if measurement.renderer.trim().is_empty() {
            "WebGL2 (renderer masked)".to_string()
        } else {
            measurement.renderer.clone()
        })),
        ("vendor", Json::text(measurement.vendor.clone())),
        ("measured", Json::Bool(true)),
        ("ram_mb", Json::int(measurement.ram_mb as i64)),
        ("triangles", Json::int(report.triangles as i64)),
        ("models", Json::int(report.models as i64)),
        ("frame_ms", Json::Number(measurement.frame_ms)),
        ("fill_mpps", Json::Number(measurement.fill_mpps)),
        ("quality", Json::text(report.quality.as_str())),
        ("quality_title", Json::text(report.quality.title())),
        ("meets_floor", Json::Bool(report.meets_floor)),
        ("summary", Json::text(report.summary())),
        ("gi_allowed", Json::Bool(report.gi_allowed)),
        ("virtual_geometry_allowed", Json::Bool(report.virtual_geometry_allowed)),
        ("volumetric_fog_allowed", Json::Bool(report.volumetric_fog_allowed)),
        ("reasons", reasons),
    ]))
}

/// The 100 platform audio backends, grouped by platform with the routing order.
///
/// This is the audio panel's whole source of truth: name, kind, status, latency
/// class, channels, resampling, hotplug and the Rust processor for implemented
/// rows. The panel does not carry a second copy of the list.
#[wasm_bindgen]
pub fn studio_audio_json() -> String {
    let platforms = audio_backends::Platform::ALL
        .iter()
        .map(|platform| {
            let rows = audio_backends::for_platform(*platform);
            let chain = audio_backends::preference(*platform)
                .iter()
                .map(|id| Json::text(*id))
                .collect();
            json_object(vec![
                ("id", Json::text(platform.tag())),
                ("label", Json::text(platform.label())),
                ("count", Json::int(rows.len() as i64)),
                ("implemented", Json::int(rows.iter().filter(|row| row.status == audio_backends::Status::Impl).count() as i64)),
                ("preference", Json::Array(chain)),
                (
                    "rows",
                    Json::Array(
                        rows.iter()
                            .map(|row| {
                                json_object(vec![
                                    ("id", Json::text(row.id)),
                                    ("name", Json::text(row.name)),
                                    ("kind", Json::text(row.kind.label())),
                                    ("status", Json::text(row.status.letter().to_string())),
                                    ("latency", Json::text(row.latency.label())),
                                    ("channels", Json::int(row.channels as i64)),
                                    ("resamples", Json::Bool(row.resamples)),
                                    ("hotplug", Json::Bool(row.hotplug)),
                                    ("dsp", Json::text(row.dsp.unwrap_or(""))),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ])
        })
        .collect();
    json::write(&json_object(vec![
        ("total", Json::int(audio_backends::all().len() as i64)),
        ("platforms", Json::Array(platforms)),
    ]))
}

/// The start screen's rows, with the recent list the browser persisted.
#[wasm_bindgen]
pub fn studio_menus_json(recent_json: &str) -> String {
    let recent = RecentProjects::from_json(recent_json).unwrap_or_default();
    let rows = main_menu(!recent.items.is_empty())
        .iter()
        .map(|entry| {
            json_object(vec![
                ("id", Json::text(entry.action.id())),
                ("title", Json::text(entry.action.title())),
                ("shortcut", Json::text(entry.action.shortcut())),
                ("enabled", Json::Bool(entry.enabled)),
                ("note", Json::text(entry.note)),
            ])
        })
        .collect();
    let items = recent
        .items
        .iter()
        .map(|item| {
            json_object(vec![
                ("name", Json::text(item.name.clone())),
                ("path", Json::text(item.path.clone())),
            ])
        })
        .collect();
    json::write(&json_object(vec![
        ("main", Json::Array(rows)),
        ("recent", Json::Array(items)),
        ("file", Json::text("recent_projects.json")),
    ]))
}

/// Validate a `project.json` document and return the canonical form. The shell
/// keeps its own copy in localStorage, but Rust decides whether it is legal.
#[wasm_bindgen]
pub fn studio_project_json(document: &str) -> String {
    match ProjectSettings::from_json(document) {
        Ok(settings) => json::write(&json_object(vec![
            ("ok", Json::Bool(true)),
            ("file", Json::text(PROJECT_FILE)),
            ("document", Json::text(settings.to_json())),
        ])),
        Err(error) => json::write(&json_object(vec![
            ("ok", Json::Bool(false)),
            ("error", Json::text(error.0)),
        ])),
    }
}

/// Validate an `editor_settings.json` document, and derive the text direction
/// here so the shell never re-implements the RTL language list.
#[wasm_bindgen]
pub fn studio_editor_json(document: &str) -> String {
    match EditorSettings::from_json(document) {
        Ok(settings) => json::write(&json_object(vec![
            ("ok", Json::Bool(true)),
            ("file", Json::text(EDITOR_SETTINGS_FILE)),
            ("document", Json::text(settings.to_json())),
            ("direction", Json::text(settings.direction())),
            ("rtl", Json::Bool(settings.is_rtl())),
        ])),
        Err(error) => json::write(&json_object(vec![
            ("ok", Json::Bool(false)),
            ("error", Json::text(error.0)),
        ])),
    }
}

// ---------------------------------------------------------------------------
// Studio editing session
//
// One session per browser tab, owned by Rust. Every export below mutates that
// session and returns the new view of it, so React never keeps a second scene.
// ---------------------------------------------------------------------------

thread_local! {
    static STUDIO_SESSION: RefCell<Option<tsbe_studio::studio_session::Session>> =
        RefCell::new(None);
}

fn with_session<T>(f: impl FnOnce(&mut tsbe_studio::studio_session::Session) -> T) -> T {
    STUDIO_SESSION.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(tsbe_studio::studio_session::Session::new_project("Untitled"));
        }
        f(slot.as_mut().expect("session was just created"))
    })
}

fn session_error(message: impl Into<String>) -> String {
    format!("{{\"ok\":false,\"error\":{}}}", json_string(&message.into()))
}

fn session_reply(error: &str, state: &str) -> String {
    format!(
        "{{\"ok\":{},\"error\":{},\"state\":{state}}}",
        error.is_empty(),
        json_string(error)
    )
}

fn parse_numbers(text: &str) -> Vec<f32> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f32>().ok())
        .collect()
}

/// Start a project. Returns the scene the editor should draw.
#[wasm_bindgen]
pub fn studio_session_new(name: &str) -> String {
    let state = STUDIO_SESSION.with(|slot| {
        let session = tsbe_studio::studio_session::Session::new_project(name);
        let state = session.scene_json();
        *slot.borrow_mut() = Some(session);
        state
    });
    format!("{{\"ok\":true,\"state\":{state}}}")
}

/// The scene, selection, console log and asset list.
#[wasm_bindgen]
pub fn studio_session_state() -> String {
    with_session(|session| session.scene_json())
}

#[wasm_bindgen]
pub fn studio_session_select(id: u32) -> String {
    with_session(|session| {
        if session.scene.find(id).is_none() {
            return session_error(format!("no node {id}"));
        }
        session.selection = Some(id);
        format!(
            "{{\"ok\":true,\"state\":{},\"inspector\":{}}}",
            session.scene_json(),
            session.inspector_json(id)
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_inspector(id: u32) -> String {
    with_session(|session| session.inspector_json(id))
}

#[wasm_bindgen]
pub fn studio_session_add(kind: &str) -> String {
    with_session(|session| {
        let id = session.add_node(kind);
        format!(
            "{{\"ok\":true,\"state\":{},\"inspector\":{}}}",
            session.scene_json(),
            session.inspector_json(id)
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_remove(id: u32) -> String {
    with_session(|session| {
        let removed = session.remove(id);
        let error = if removed { String::new() } else { format!("no node {id}") };
        session_reply(&error, &session.scene_json())
    })
}

#[wasm_bindgen]
pub fn studio_session_visible(id: u32, visible: bool) -> String {
    with_session(|session| {
        let Some(node) = session.scene.find_mut(id) else {
            return session_error(format!("no node {id}"));
        };
        node.visible = visible;
        session.dirty = true;
        session_reply("", &session.scene_json())
    })
}

#[wasm_bindgen]
pub fn studio_session_transform(id: u32, values: &str) -> String {
    with_session(|session| {
        let numbers = parse_numbers(values);
        if numbers.len() != 9 {
            return session_error("a transform needs nine numbers");
        }
        if !session.set_transform(id, [numbers[0], numbers[1], numbers[2], numbers[3], numbers[4], numbers[5], numbers[6], numbers[7], numbers[8]]) {
            return session_error(format!("no node {id}"));
        }
        format!(
            "{{\"ok\":true,\"state\":{},\"inspector\":{}}}",
            session.scene_json(),
            session.inspector_json(id)
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_material(id: u32, hex: &str, metallic: f64, roughness: f64) -> String {
    with_session(|session| {
        if !session.set_material(id, hex, metallic as f32, roughness as f32) {
            return session_error(format!("{hex:?} is not a #rrggbb colour"));
        }
        format!(
            "{{\"ok\":true,\"state\":{},\"inspector\":{}}}",
            session.scene_json(),
            session.inspector_json(id)
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_mesh(id: u32) -> String {
    with_session(|session| match session.mesh_json(id) {
        Some(mesh) => format!("{{\"ok\":true,\"mesh\":{mesh}}}"),
        None => session_error(format!("node {id} has no mesh")),
    })
}

#[wasm_bindgen]
pub fn studio_session_sculpt(
    x: f64,
    y: f64,
    z: f64,
    radius: f64,
    strength: f64,
    invert: bool,
    brush: &str,
) -> String {
    with_session(|session| {
        if radius <= 0.0 {
            return session_error("the brush radius must be positive");
        }
        let moved = session.sculpt_stroke_moved(
            [x as f32, y as f32, z as f32],
            radius as f32,
            strength as f32,
            invert,
            brush,
        );
        let mesh = session
            .mesh_json(session.sculpt_node)
            .unwrap_or_else(|| "null".into());
        format!(
            "{{\"ok\":true,\"moved\":{moved},\"mesh\":{mesh},\"state\":{}}}",
            session.scene_json()
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_undo() -> String {
    with_session(|session| {
        if !session.undo_sculpt() {
            return session_error("there is no sculpt stroke to undo");
        }
        let mesh = session
            .mesh_json(session.sculpt_node)
            .unwrap_or_else(|| "null".into());
        format!(
            "{{\"ok\":true,\"mesh\":{mesh},\"state\":{}}}",
            session.scene_json()
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_import(name: &str, text: &str) -> String {
    with_session(|session| match session.import(name, text) {
        Ok(id) => format!(
            "{{\"ok\":true,\"id\":{id},\"state\":{},\"inspector\":{}}}",
            session.scene_json(),
            session.inspector_json(id as u32)
        ),
        Err(error) => session_error(error),
    })
}

#[wasm_bindgen]
pub fn studio_session_export(id: u32, format: &str) -> String {
    with_session(|session| match session.export(id, format) {
        Ok(document) => {
            let name = session
                .scene
                .find(id)
                .map(|n| n.name.clone())
                .unwrap_or_else(|| "mesh".into());
            let extension = if format == "gltf" { "gltf" } else { "obj" };
            let filename: String = name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            format!(
                "{{\"ok\":true,\"filename\":{},\"document\":{}}}",
                json_string(&format!("{filename}.{extension}")),
                json_string(&document)
            )
        }
        Err(error) => session_error(error),
    })
}

#[wasm_bindgen]
pub fn studio_session_command(line: &str) -> String {
    with_session(|session| match session.run_command(line) {
        Ok(output) => format!(
            "{{\"ok\":true,\"output\":{},\"state\":{}}}",
            json_string(&output),
            session.scene_json()
        ),
        Err(error) => format!(
            "{{\"ok\":false,\"error\":{},\"state\":{}}}",
            json_string(&error),
            session.scene_json()
        ),
    })
}

#[wasm_bindgen]
pub fn studio_session_profile(samples: &str) -> String {
    with_session(|session| {
        let values: Vec<f64> = samples
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse::<f64>().ok())
            .collect();
        format!(
            "{{\"ok\":true,\"profile\":{}}}",
            session.record_frames(&values)
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_log(level: &str, text: &str) -> String {
    with_session(|session| {
        let level = match level {
            "warn" => "warn",
            "error" => "error",
            _ => "info",
        };
        session.log(level, text);
        session.scene_json()
    })
}

#[wasm_bindgen]
pub fn studio_session_rename(name: &str) -> String {
    with_session(|session| {
        if !session.rename(name) {
            return session_error("the project name cannot be empty");
        }
        session_reply("", &session.scene_json())
    })
}

#[wasm_bindgen]
pub fn studio_session_save() -> String {
    with_session(|session| {
        let name: String = session
            .name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        format!(
            "{{\"ok\":true,\"filename\":{},\"document\":{}}}",
            json_string(&format!("{name}.tsbe.json")),
            json_string(&session.to_document())
        )
    })
}

#[wasm_bindgen]
pub fn studio_session_open(text: &str) -> String {
    match tsbe_studio::studio_session::Session::from_document(text) {
        Ok(session) => {
            let state = session.scene_json();
            let inspector = session
                .selection
                .map(|id| session.inspector_json(id))
                .unwrap_or_else(|| "null".into());
            STUDIO_SESSION.with(|slot| *slot.borrow_mut() = Some(session));
            format!("{{\"ok\":true,\"state\":{state},\"inspector\":{inspector}}}")
        }
        Err(error) => session_error(error),
    }
}

/// Interleaved geometry: `[verts, tris, positions…, normals…, indices…]`.
/// Empty when the node has no mesh.
#[wasm_bindgen]
pub fn studio_session_geometry(id: u32) -> Vec<f32> {
    with_session(|session| session.geometry(id).unwrap_or_default())
}

#[wasm_bindgen]
pub fn studio_session_saved() -> String {
    with_session(|session| {
        session.mark_saved();
        session_reply("", &session.scene_json())
    })
}

/* ------------------------------------------------------------- workbench */

thread_local! {
    static WORKBENCH: RefCell<Option<tsbe_studio::workbench::Workbench>> =
        RefCell::new(None);
}

fn with_wb<T>(f: impl FnOnce(&mut tsbe_studio::workbench::Workbench) -> T) -> T {
    WORKBENCH.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(tsbe_studio::workbench::Workbench::new());
        }
        f(slot.as_mut().expect("workbench was just created"))
    })
}

/// Route one Studio workbench operation (`ns`, `op`, JSON args) to Rust.
/// Script lines and the build suite run against the live editing session.
#[wasm_bindgen]
pub fn studio_wb_exec(ns: &str, op: &str, args_json: &str) -> String {
    let args = tsbe_studio::workbench::parse_args(args_json);
    with_wb(|wb| {
        let mut scene = |line: &str| -> Result<String, String> {
            with_session(|session| session.run_command(line))
        };
        let mut checks = || -> (usize, usize, usize) {
            let mut total = 0usize;
            let mut failures = 0usize;
            let mut features = 0usize;
            for feature in tsbe_studio::studio_features() {
                let mut c = tsbe_core::feature::Checks::new();
                feature.run(&mut c);
                total += c.total;
                failures += c.failures.len();
                features += 1;
            }
            (features, total, failures)
        };
        wb.exec(ns, op, &args, &mut scene, &mut checks)
    })
}

/// Copy the selected scene mesh into the modelling document.
#[wasm_bindgen]
pub fn studio_wb_pull() -> String {
    let mesh = with_session(|session| {
        session
            .selection
            .filter(|id| session.meshes.contains_key(id))
            .or_else(|| session.meshes.keys().next().copied())
            .and_then(|id| session.meshes.get(&id).cloned())
    });
    match mesh {
        Some(mesh) => with_wb(|wb| {
            wb.pull(mesh);
            format!("{{\"ok\":true,\"state\":{}}}", wb.model.state_json())
        }),
        None => session_error("the scene has no mesh to pull"),
    }
}

/// Write the modelling mesh back onto the selected scene node.
#[wasm_bindgen]
pub fn studio_wb_apply() -> String {
    with_wb(|wb| with_session(|session| wb.apply(session)))
}

/// Modelling geometry: `[verts, tris, positions…, normals…, mask…, indices…]`.
#[wasm_bindgen]
pub fn studio_wb_model_geometry() -> Vec<f32> {
    with_wb(|wb| wb.model.geometry_buffer())
}

/// Painted texture as raw RGBA.
#[wasm_bindgen]
pub fn studio_wb_texture_pixels() -> Vec<u8> {
    with_wb(|wb| wb.model.texture_pixels())
}

/// GGX-shaded material preview sphere as raw RGBA.
#[wasm_bindgen]
pub fn studio_wb_preview_pixels() -> Vec<u8> {
    with_wb(|wb| wb.model.preview_pixels())
}

/// Pixel-art sprite as raw RGBA (32 x 32).
#[wasm_bindgen]
pub fn studio_wb_pixel_pixels() -> Vec<u8> {
    with_wb(|wb| wb.anim.pixel_pixels())
}

macro_rules! tool_export {
    ($name:ident, $ns:literal) => {
        /// Named wasm export for one workbench tool group.
        #[wasm_bindgen]
        pub fn $name(op: &str, args_json: &str) -> String {
            studio_wb_exec($ns, op, args_json)
        }
    };
}

tool_export!(mesh_tools, "mesh");
tool_export!(sculpt_tools, "sculpt");
tool_export!(uv_tools, "uv");
tool_export!(texture_tools, "texture");
tool_export!(material_tools, "material");
tool_export!(timeline_tools, "timeline");
tool_export!(rig_tools, "rig");
tool_export!(ik_tools, "ik");
tool_export!(mocap_tools, "mocap");
tool_export!(tiles_tools, "tiles");
tool_export!(pixel_tools, "pixel");
tool_export!(fs_tools, "fs");
tool_export!(terminal_tools, "term");
tool_export!(vscript_tools, "vscript");

/// Bytes of linear memory the wasm core currently has committed (64 KiB pages).
fn wasm_heap_bytes() -> u64 {
    #[cfg(target_arch = "wasm32")]
    {
        core::arch::wasm32::memory_size(0) as u64 * 65_536
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        0
    }
}

/// Heap the Rust core holds in this webview: `{"ok":true,"wasm_bytes":N,"wasm_mb":M}`.
/// The shell adds the JS heap (when `performance.memory` exists) to make the
/// viewport's RAM figure; see `engine-shell/ui-kit/studio/memory.ts`.
#[wasm_bindgen]
pub fn studio_memory_json() -> String {
    let bytes = wasm_heap_bytes();
    format!(
        "{{\"ok\":true,\"wasm_bytes\":{bytes},\"wasm_mb\":{:.2}}}",
        bytes as f64 / (1024.0 * 1024.0)
    )
}
