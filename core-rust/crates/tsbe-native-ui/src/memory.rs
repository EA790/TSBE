//! Process memory for the viewport RAM figure on the desktop.
//!
//! A webview cannot read its own process RSS, so the desktop shell answers the
//! question instead: `process_ram_mb` asks `sysinfo` for this process's
//! resident set size. The React HUD prefers this number when it runs inside
//! Tauri (`process_memory_mb` command) and falls back to
//! `performance.memory` + the wasm heap in a plain tab.
//!
//! The figure is this process only — the app — not the machine's installed
//! memory, which `navigator.deviceMemory` reports.

use sysinfo::{get_current_pid, ProcessRefreshKind, ProcessesToUpdate, System};

const BYTES_PER_MB: f64 = 1024.0 * 1024.0;

/// Resident memory of the current process in MiB. `0.0` when the platform
/// refuses the reading, which the HUD renders as a dash rather than a zero.
pub fn process_ram_mb() -> f64 {
    let Ok(pid) = get_current_pid() else {
        return 0.0;
    };
    let Ok(mut system) = System::new() else {
        return 0.0;
    };
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_memory(),
    );
    system
        .process(pid)
        .map(|process| process.memory() as f64 / BYTES_PER_MB)
        .unwrap_or(0.0)
}

/// The same reading as the JSON reply the Tauri command forwards:
/// `{"ok":true,"ram_mb":123.4}`.
pub fn process_ram_json() -> String {
    let mb = process_ram_mb();
    if mb > 0.0 {
        format!("{{\"ok\":true,\"ram_mb\":{:.1}}}", mb)
    } else {
        "{\"ok\":false,\"ram_mb\":0,\"error\":\"process memory is not available on this platform\"}".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_process_has_resident_memory() {
        // Every OS this desktop shell targets exposes RSS for the caller; a
        // zero here means the query (not the process) is broken.
        let mb = process_ram_mb();
        assert!(mb > 0.5 && mb < 1_000_000.0, "implausible process RSS: {mb} MiB");
    }

    #[test]
    fn json_reply_carries_the_reading() {
        let text = process_ram_json();
        assert!(text.starts_with("{\"ok\":true,\"ram_mb\":"), "{text}");
        let value: f64 = text
            .split("\"ram_mb\":")
            .nth(1)
            .and_then(|rest| rest.split([',', '}']).next())
            .and_then(|n| n.parse().ok())
            .expect("ram_mb is a number");
        assert!(value > 0.0, "{text}");
    }
}
