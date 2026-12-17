//! Native desktop shell for Stories of Empires.
//!
//! Tauri, not Electron: the window is the operating system's own webview —
//! WebKitGTK on Linux, WebView2 on Windows — driven by this Rust process. There
//! is no bundled Chromium and no Node runtime in the shipped binary.
//!
//! The frontend is embedded at compile time from `../../../dist`, so moving the
//! executable does not break it and there is nothing to install beside it.
//!
//! ## Where the work happens
//!
//! Every command here is a hand-off, not a calculation. `tsbe-native` owns one
//! long-lived worker thread; these commands queue a job on it and return the job
//! id immediately, and the webview polls `take_result`. That ordering matters:
//! a navmesh build can take tens of milliseconds and must never run on the
//! webview's IPC thread, or the window would freeze mid-drag.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use tsbe_native::{enqueue, take, Command};
use tsbe_native_ui::launch::{resolve, HostPlan};

/// Opt-in logging of each command as it crosses the boundary.
///
/// Off unless `TSBE_TRACE=1`. It exists because a webview that fails to load
/// looks identical to one that is simply idle, and this is the cheapest way to
/// tell them apart on a machine without a visible display.
fn trace(command: &str, id: u64) {
    if std::env::var_os("TSBE_TRACE").is_some() {
        eprintln!("tsbe: {command} -> job {id}");
    }
}

/// Queue the full self-check suite. Returns a job id, never the report itself.
#[tauri::command]
fn submit_run_all() -> u64 {
    let id = enqueue(Command::RunAll);
    trace("run_all", id);
    id
}

/// Queue a Recast navmesh build plus an A* query over its polygon graph.
#[tauri::command]
fn submit_navmesh_path(rows: String, from_x: f32, from_z: f32, to_x: f32, to_z: f32) -> u64 {
    let id = enqueue(Command::NavMeshPath {
        rows,
        from: (from_x, from_z),
        to: (to_x, to_z),
    });
    trace("navmesh_path", id);
    id
}

/// Queue an abstract grid path (the editor's preview map).
#[tauri::command]
fn submit_grid_path(rows: String, from_x: i32, from_y: i32, to_x: i32, to_y: i32) -> u64 {
    let id = enqueue(Command::FindPath {
        rows,
        from: (from_x, from_y),
        to: (to_x, to_y),
    });
    trace("grid_path", id);
    id
}

/// Queue an AI decision for the two considerations the console exposes.
#[tauri::command]
fn submit_decide(attack: f64, threat: f64) -> u64 {
    let id = enqueue(Command::Decide { attack, threat });
    trace("decide", id);
    id
}

/// Queue a realm-surface read. The model lives in the native worker, not here.
#[tauri::command]
fn submit_ui_surface() -> u64 {
    let id = enqueue(Command::UiSurface);
    trace("ui_surface", id);
    id
}

/// Queue one interface command. `arg` is the row or value the control sent.
#[tauri::command]
fn submit_ui_command(command: String, arg: String) -> u64 {
    let id = enqueue(Command::UiCommand { command, arg });
    trace("ui_command", id);
    id
}

/// Collect a finished job. `None` means it is still running; the caller polls.
#[tauri::command]
fn take_result(id: u64) -> Option<String> {
    let result = take(id);
    if let Some(json) = &result {
        if std::env::var_os("TSBE_TRACE").is_some() {
            eprintln!("tsbe: job {id} -> {} bytes", json.len());
        }
    }
    result
}

/// Identity of the loaded core, used by the header instead of guessing.
#[tauri::command]
fn core_info() -> String {
    format!(
        "{{\"version\":\"{}\",\"engine\":\"tsbe-native\",\"threads\":true}}",
        env!("CARGO_PKG_VERSION")
    )
}

/// Polls a job to completion, as the webview's bridge does.
fn collect(id: u64) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        if let Some(json) = take_result(id) {
            return json;
        }
        if std::time::Instant::now() > deadline {
            return format!("{{\"error\":\"job {id} timed out\"}}");
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Headless proof that the boundary works: the same command functions the
/// webview invokes, called in-process, with no window created.
///
/// A machine without a display cannot show a window, so this is how the IPC
/// surface is verified there. It prints one JSON object per command and exits
/// non-zero if any of them reports an error, which makes it usable as a gate.
fn self_test() -> i32 {
    tsbe_native::tsbe_worker_start();
    let mut failed = 0;

    let report = collect(submit_run_all());
    if !report.starts_with('[') || report.contains("\"ok\":false") {
        eprintln!("run_all: {report}");
        failed += 1;
    } else {
        println!("run_all {report}");
    }

    // The same 12x7 room the engine console queries, so the headless check and
    // the browser agree on the case they prove.
    let rows = "............\n............\n....#...#...\n....#...#...\n....#...#...\n............\n............";
    let nav = collect(submit_navmesh_path(rows.into(), 0.5, 0.5, 11.5, 6.5));
    if !nav.contains("\"path\":[[") {
        eprintln!("navmesh_path: {nav}");
        failed += 1;
    } else {
        println!("navmesh_path {nav}");
    }

    let ui = collect(submit_ui_surface());
    if !ui.contains("\"provinces\":[") || !ui.contains("\"turn\":1") {
        eprintln!("ui_surface: {ui}");
        failed += 1;
    } else {
        println!("ui_surface {ui}");
    }
    let ui = collect(submit_ui_command("end-turn".into(), String::new()));
    if !ui.contains("\"turn\":2") {
        eprintln!("ui_command: {ui}");
        failed += 1;
    } else {
        println!("ui_command {ui}");
    }

    let grid = collect(submit_grid_path(rows.into(), 0, 0, 11, 6));
    if !grid.contains("\"path\":[[") {
        eprintln!("grid_path: {grid}");
        failed += 1;
    } else {
        println!("grid_path {grid}");
    }

    let decision = collect(submit_decide(0.9, 0.1));
    if !decision.contains("\"choice\":\"attack\"") {
        eprintln!("decide: {decision}");
        failed += 1;
    } else {
        println!("decide {decision}");
    }

    println!("core_info {}", core_info());
    // A job id must be consumed exactly once, or a polling client would spin.
    let id = submit_run_all();
    let _ = collect(id);
    if take_result(id).is_some() {
        eprintln!("take_result returned a finished job twice");
        failed += 1;
    }

    if failed == 0 {
        println!("shell self-test: ok");
    } else {
        eprintln!("shell self-test: {failed} failing");
    }
    failed
}

/// Starts the Rust window instead of the webview.
///
/// This is the `ui_host = "native"` path. It returns only on failure, so the
/// caller can fall back to the web shell rather than exiting with no window.
fn run_native_host() -> Result<(), String> {
    let session = tsbe_studio::studio_session::Session::new_project("Stories of Empires");
    let host = tsbe_native_ui::NativeHost::open(session, 1280, 800)
        .map_err(|error| format!("native screen could not paint: {error}"))?;
    tsbe_native_ui::window::run(host).map_err(|error| error.to_string())
}

/// The Tauri command behind the settings panel's "Launch native UI" button.
///
/// A webview cannot replace itself, so the app starts a second process in
/// native mode and exits. The child reads the same settings file, which the
/// panel has already saved, so there is one source of truth for the choice.
#[tauri::command]
fn open_native_ui() -> String {
    match std::env::current_exe() {
        Ok(exe) => match std::process::Command::new(exe).arg("--native-ui").spawn() {
            Ok(_) => {
                let _ = tsbe_native::tsbe_worker_start();
                std::process::exit(0);
            }
            Err(error) => format!("could not start the native window: {error}"),
        },
        Err(error) => format!("could not find this executable: {error}"),
    }
}

/// Validates and saves `editor_settings.json` where the launcher reads it
/// (`launch::settings_path`), so switching `ui_host` in the panel takes effect
/// on the next start even outside the browser's own storage.
///
/// Returns `{"ok":true,"plan":"native|webview","path":"..."}`; a refused
/// document comes back as `Err` and leaves the previous file untouched.
#[tauri::command]
fn save_host_settings(text: String) -> Result<String, String> {
    let path = tsbe_native_ui::launch::settings_path();
    match tsbe_native_ui::launch::write_settings(&path, &text) {
        Ok(plan) => Ok(format!(
            "{{\"ok\":true,\"plan\":\"{}\",\"path\":\"{}\"}}",
            plan.as_str(),
            json_escape(&path.display().to_string())
        )),
        Err(error) => Err(error.0),
    }
}

/// Minimal JSON string escaper for paths (Windows paths carry backslashes).
fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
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

/// Memory this app's process is using right now, as JSON:
/// `{"ok":true,"ram_mb":123.4}`. The viewport HUD prefers this over
/// `performance.memory` because it includes the webview and GPU buffers too.
#[tauri::command]
fn process_memory_mb() -> String {
    tsbe_native_ui::memory::process_ram_json()
}

fn main() {
    if std::env::args().any(|arg| arg == "--self-test") {
        std::process::exit(self_test());
    }

    // Host choice happens before any window exists: a native start must not
    // pay for a webview it will never show.
    let (plan, reason) = if std::env::args().any(|arg| arg == "--native-ui") {
        (HostPlan::Native, "requested on the command line".to_string())
    } else {
        resolve()
    };
    eprintln!("tsbe: host {reason}");
    if plan == HostPlan::Native {
        match run_native_host() {
            Ok(()) => return,
            Err(error) => {
                // A native failure is not fatal: the web shell still opens, and
                // the reason is printed where a support log will show it.
                eprintln!("tsbe: {error}; starting the web shell instead");
            }
        }
    }

    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            submit_run_all,
            submit_navmesh_path,
            submit_grid_path,
            submit_decide,
            submit_ui_surface,
            submit_ui_command,
            take_result,
            core_info,
            open_native_ui,
            save_host_settings,
            process_memory_mb
        ])
        .setup(|app| {
            // Start the worker at launch so the first command is not paying for
            // thread creation.
            tsbe_native::tsbe_worker_start();

            // Desktop shells should not be able to load remote origins; the app
            // is entirely local. A devtools shortcut stays available in debug.
            #[cfg(debug_assertions)]
            {
                use tauri::Manager;
                if let Some(window) = app.get_webview_window("main") {
                    window.open_devtools();
                }
            }
            let _ = app;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("failed to start the Stories of Empires window");
}
