//! Native host layer: one background worker thread plus a C ABI.
//!
//! The desktop shell must never run physics, navigation or a navmesh build on
//! the UI thread. This crate owns a single long-lived worker: commands arrive on
//! a channel, the worker executes them in order, and results are parked in a map
//! keyed by job id for the host to collect. Ordering is deliberate — a navmesh
//! build followed by a path query must see the mesh it produced.
//!
//! The C ABI is the Tauri boundary: `tauri::command` functions call these
//! `extern "C"` entry points, so the webview only ever crosses a string.
//!
//! Native only. The wasm build gets the same functions directly from
//! `tsbe-wasm`, because a browser has no threads to move work onto.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{mpsc, Mutex, OnceLock};

use tsbe_core::ai;
use tsbe_core::ui::UiState;
use tsbe_engine as engine;
use tsbe_nav::{build_navmesh, find_path, navmesh_path, Grid, NavConfig};
use tsbe_physics::World;

/// A job the worker knows how to run.
#[derive(Clone, Debug)]
pub enum Command {
    RunAll,
    FeatureKeys,
    DropSphere { height: f64, radius: f64 },
    FindPath { rows: String, from: (i32, i32), to: (i32, i32) },
    NavMeshPath { rows: String, from: (f32, f32), to: (f32, f32) },
    Decide { attack: f64, threat: f64 },
    /// Read the realm surface.
    UiSurface,
    /// Apply one interface command and return the new surface.
    UiCommand { command: String, arg: String },
    /// Deliberately slow, used to prove the caller is not blocked.
    Spin { millis: u64 },
}

/// The desktop's single realm model, shared by every queued command.
fn ui_state() -> &'static Mutex<UiState> {
    static UI: OnceLock<Mutex<UiState>> = OnceLock::new();
    UI.get_or_init(|| Mutex::new(UiState::new()))
}

/// Runs one command. Kept pure so the worker and the synchronous entry point
/// cannot drift apart.
pub fn execute(command: &Command) -> String {
    match command {
        Command::RunAll => tsbe_core::feature::reports_json(&engine::run_all()),
        Command::UiSurface => ui_state().lock().map(|state| state.surface_json()).unwrap_or_else(|_| "{\"error\":\"ui state is poisoned\"}".into()),
        Command::UiCommand { command, arg } => {
            let mut state = match ui_state().lock() {
                Ok(state) => state,
                Err(_) => return "{\"error\":\"ui state is poisoned\"}".into(),
            };
            match state.apply(command, arg) {
                Ok(()) => state.surface_json(),
                Err(error) => format!("{{\"error\":\"{}\"}}", error.replace('"', "\\\"")),
            }
        }
        Command::FeatureKeys => format!(
            "[{}]",
            engine::feature_keys()
                .iter()
                .map(|key| format!("\"{key}\""))
                .collect::<Vec<_>>()
                .join(",")
        ),
        Command::DropSphere { height, radius } => {
            if !height.is_finite() || !radius.is_finite() || *radius <= 0.0 {
                return "{\"error\":\"height and radius must be finite, radius positive\"}".into();
            }
            let mut world = World::new();
            world.add_ground(0.0, 20.0);
            let ball = world.add_sphere([0.0, *height, 0.0], *radius, 1.0);
            for _ in 0..900 {
                world.step();
            }
            format!(
                "{{\"y\":{:.6},\"sleeping\":{},\"steps\":{}}}",
                world.position(ball)[1],
                world.is_sleeping(ball),
                world.steps()
            )
        }
        Command::FindPath { rows, from, to } => {
            let lines: Vec<&str> = rows.split('\n').filter(|line| !line.is_empty()).collect();
            if lines.is_empty() || lines.iter().any(|line| line.len() != lines[0].len()) {
                return "{\"error\":\"the map must be rectangular\"}".into();
            }
            let grid = Grid::from_rows(&lines);
            match find_path(&grid, *from, *to) {
                None => "{\"path\":null}".into(),
                Some(path) => format!(
                    "{{\"path\":[{}]}}",
                    path.iter()
                        .map(|(x, y)| format!("[{x},{y}]"))
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            }
        }
        Command::NavMeshPath { rows, from, to } => {
            let lines: Vec<&str> = rows.split('\n').filter(|line| !line.is_empty()).collect();
            if lines.is_empty() || lines.iter().any(|line| line.len() != lines[0].len()) {
                return "{\"error\":\"the map must be rectangular\"}".into();
            }
            let grid = Grid::from_rows(&lines);
            let config = NavConfig::default();
            let Some(mesh) = build_navmesh(&grid, config) else {
                return "{\"error\":\"the level has no walkable cell\"}".into();
            };
            match navmesh_path(&mesh, [from.0, from.1], [to.0, to.1], config.game_cell * 3.0) {
                None => format!("{{\"polygons\":{},\"path\":null}}", mesh.polygon_count()),
                Some(points) => format!(
                    "{{\"polygons\":{},\"path\":[{}]}}",
                    mesh.polygon_count(),
                    points
                        .iter()
                        .map(|p| format!("[{:.3},{:.3},{:.3}]", p[0], p[1], p[2]))
                        .collect::<Vec<_>>()
                        .join(",")
                ),
            }
        }
        Command::Decide { attack, threat } => {
            let act = ai::Action::new("attack", 0.1)
                .with(ai::Consideration::new("weakness", 0.9, *attack))
                .with(ai::Consideration::new("supply", 0.5, 0.6));
            let fortify =
                ai::Action::new("fortify", 0.1).with(ai::Consideration::new("threat", 0.8, *threat));
            match ai::decide(&[act, fortify]) {
                None => "{\"choice\":null}".into(),
                Some(decision) => format!(
                    "{{\"choice\":\"{}\",\"score\":{:.6}}}",
                    decision.name, decision.score
                ),
            }
        }
        Command::Spin { millis } => {
            std::thread::sleep(std::time::Duration::from_millis(*millis));
            format!("{{\"slept\":{millis}}}")
        }
    }
}


/// Handle to the running worker.
pub struct Worker {
    sender: Sender<(u64, Command)>,
    results: std::sync::Arc<Mutex<HashMap<u64, String>>>,
    next_id: std::sync::Arc<std::sync::atomic::AtomicU64>,
    joined: Option<std::thread::JoinHandle<()>>,
}

impl Worker {
    pub fn start() -> Worker {
        let (sender, receiver): (Sender<(u64, Command)>, Receiver<(u64, Command)>) = mpsc::channel();
        let results = std::sync::Arc::new(Mutex::new(HashMap::new()));
        let sink = results.clone();
        let joined = std::thread::Builder::new()
            .name("tsbe-core-worker".into())
            .spawn(move || {
                // Runs until the sender is dropped, which happens in `stop`.
                for (id, command) in receiver {
                    let output = execute(&command);
                    if let Ok(mut map) = sink.lock() {
                        map.insert(id, output);
                    }
                }
            })
            .expect("worker thread spawns");
        Worker {
            sender,
            results,
            next_id: std::sync::Arc::new(std::sync::atomic::AtomicU64::new(1)),
            joined: Some(joined),
        }
    }

    /// Queues a command and returns immediately with its job id.
    pub fn submit(&self, command: Command) -> u64 {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let _ = self.sender.send((id, command));
        id
    }

    /// Blocks until that job's result is available.
    pub fn wait(&self, id: u64) -> Option<String> {
        loop {
            if let Ok(map) = self.results.lock() {
                if let Some(value) = map.get(&id) {
                    return Some(value.clone());
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    pub fn try_take(&self, id: u64) -> Option<String> {
        self.results.lock().ok().and_then(|mut map| map.remove(&id))
    }

    /// Stops the worker and waits for the thread to finish.
    pub fn stop(mut self) {
        drop(self.sender);
        if let Some(handle) = self.joined.take() {
            let _ = handle.join();
        }
    }
}

static WORKER: OnceLock<Worker> = OnceLock::new();

fn worker() -> &'static Worker {
    WORKER.get_or_init(Worker::start)
}

/// Runs a command on the UI thread. Only for code that must be synchronous,
/// such as a startup health check.
pub fn run_now(command: Command) -> String {
    execute(&command)
}

/// Queues a command on the shared worker and returns its job id.
///
/// This is the safe Rust entrance the Tauri shell uses. It never blocks: the
/// caller gets an id immediately and collects the answer with [`take`].
pub fn enqueue(command: Command) -> u64 {
    worker().submit(command)
}

/// Collects a finished result without blocking. `None` means the job is still
/// running (or the id is unknown).
pub fn take(id: u64) -> Option<String> {
    worker().try_take(id)
}

/// Blocks until the job finishes. For headless hosts without a polling loop.
pub fn wait_for(id: u64) -> Option<String> {
    worker().wait(id)
}

// ---------------------------------------------------------------------------
// C ABI for the Tauri commands.
//
// Every string crossing the boundary is owned by Rust and must be released with
// `tsbe_free_string`. Returning a leaked pointer is the standard pattern for a
// C ABI; the host frees it explicitly.
// ---------------------------------------------------------------------------

fn into_c_string(text: String) -> *mut c_char {
    CString::new(text)
        .unwrap_or_else(|_| CString::new("{\"error\":\"interior nul\"}").unwrap())
        .into_raw()
}

/// Starts the worker if it is not running. Safe to call repeatedly.
#[no_mangle]
pub extern "C" fn tsbe_worker_start() {
    let _ = worker();
}

/// Queues `run_all` and returns a job id.
#[no_mangle]
pub extern "C" fn tsbe_submit_run_all() -> u64 {
    worker().submit(Command::RunAll)
}

/// Queues a navmesh path request. Strings are UTF-8 and NUL-terminated.
#[no_mangle]
pub extern "C" fn tsbe_submit_navmesh_path(
    rows: *const c_char,
    from_x: f32,
    from_z: f32,
    to_x: f32,
    to_z: f32,
) -> u64 {
    let rows = unsafe { CStr::from_ptr(rows) }
        .to_string_lossy()
        .to_string();
    worker().submit(Command::NavMeshPath {
        rows,
        from: (from_x, from_z),
        to: (to_x, to_z),
    })
}

/// Blocks for a job's result and returns an owned string, or null if the id is
/// unknown. Free the result with [`tsbe_free_string`].
#[no_mangle]
pub extern "C" fn tsbe_wait_json(id: u64) -> *mut c_char {
    match worker().wait(id) {
        Some(text) => into_c_string(text),
        None => std::ptr::null_mut(),
    }
}

/// Collects a finished result without blocking.
#[no_mangle]
pub extern "C" fn tsbe_take_json(id: u64) -> *mut c_char {
    match worker().try_take(id) {
        Some(text) => into_c_string(text),
        None => std::ptr::null_mut(),
    }
}

/// Runs a command synchronously and returns its JSON. Used by startup checks.
#[no_mangle]
pub extern "C" fn tsbe_run_now(kind: *const c_char) -> *mut c_char {
    let kind = unsafe { CStr::from_ptr(kind) }.to_string_lossy().to_string();
    let command = match kind.as_str() {
        "run_all" => Command::RunAll,
        "keys" => Command::FeatureKeys,
        _ => return into_c_string("{\"error\":\"unknown command\"}".to_string()),
    };
    into_c_string(run_now(command))
}

/// Releases a string returned by this library.
#[no_mangle]
pub extern "C" fn tsbe_free_string(pointer: *mut c_char) {
    if pointer.is_null() {
        return;
    }
    unsafe {
        drop(CString::from_raw(pointer));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_produce_json() {
        assert!(execute(&Command::RunAll).starts_with('['));
        assert!(execute(&Command::FeatureKeys).contains("\"physics\""));
        let dropped = execute(&Command::DropSphere { height: 3.0, radius: 0.5 });
        let y: f64 = dropped
            .split("\"y\":")
            .nth(1)
            .and_then(|rest| rest.split(',').next())
            .and_then(|value| value.parse().ok())
            .unwrap_or(-1.0);
        assert!((y - 0.5).abs() < 1e-3, "unexpected: {dropped}");
        assert!(execute(&Command::Decide { attack: 0.9, threat: 0.1 }).contains("attack"));
    }

    #[test]
    fn the_worker_returns_results_in_order() {
        let worker = Worker::start();
        let first = worker.submit(Command::FeatureKeys);
        let second = worker.submit(Command::Decide { attack: 0.9, threat: 0.1 });
        assert!(worker.wait(first).unwrap().contains("physics"));
        assert!(worker.wait(second).unwrap().contains("attack"));
        worker.stop();
    }

    #[test]
    fn submitting_does_not_block_the_caller() {
        let worker = Worker::start();
        // A job that would visibly stall the thread if it ran inline.
        let slow = worker.submit(Command::Spin { millis: 250 });
        let started = std::time::Instant::now();
        let fast = worker.submit(Command::RunAll);
        let submit_elapsed = started.elapsed();

        assert!(
            submit_elapsed < std::time::Duration::from_millis(100),
            "submit blocked for {submit_elapsed:?}"
        );
        // FIFO: the slow job finishes first, and the fast one still completes.
        assert!(worker.wait(slow).unwrap().contains("slept"));
        assert!(worker.wait(fast).unwrap().starts_with('['));
        worker.stop();
    }

    #[test]
    fn the_c_abi_round_trips_and_frees() {
        tsbe_worker_start();
        let rows = CString::new("..........\n..........\n..........").unwrap();
        let id = tsbe_submit_navmesh_path(rows.as_ptr(), 0.5, 0.5, 9.0, 2.0);
        let pointer = tsbe_wait_json(id);
        assert!(!pointer.is_null());
        let text = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().to_string();
        tsbe_free_string(pointer);
        assert!(text.contains("\"polygons\""));
        assert!(text.contains("\"path\":[["), "unexpected: {text}");

        let kind = CString::new("keys").unwrap();
        let pointer = tsbe_run_now(kind.as_ptr());
        let keys = unsafe { CStr::from_ptr(pointer) }.to_string_lossy().to_string();
        tsbe_free_string(pointer);
        assert!(keys.contains("navigation"));
    }

    #[test]
    fn a_null_free_is_harmless() {
        tsbe_free_string(std::ptr::null_mut());
    }
}
