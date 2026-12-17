//! Deciding, at startup, which host draws the editor.
//!
//! The choice lives in `editor_settings.json`, which is also what the React
//! settings panel edits. This module is the only place that reads it before a
//! window exists, so a corrupt file, a missing file or a newer schema cannot
//! stop the editor from opening. Every failure resolves to the web view and a
//! reason, which the shell shows in the log.

use std::path::{Path, PathBuf};

use tsbe_studio::settings::{EditorSettings, UiHost};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPlan {
    /// Start Tauri and show the React shell.
    WebView,
    /// Start the native egui window.
    Native,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchError(pub String);

impl std::fmt::Display for LaunchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for LaunchError {}

impl HostPlan {
    pub fn from_settings(settings: &EditorSettings) -> HostPlan {
        match settings.ui_host {
            UiHost::Native => HostPlan::Native,
            UiHost::WebView => HostPlan::WebView,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            HostPlan::WebView => "webview",
            HostPlan::Native => "native",
        }
    }
}

/// The settings file next to the executable's project, or the platform default.
///
/// `TSBE_EDITOR_SETTINGS` wins when it is set, which is how a developer tests
/// both hosts without moving files around.
pub fn settings_path() -> PathBuf {
    if let Some(path) = std::env::var_os("TSBE_EDITOR_SETTINGS") {
        return PathBuf::from(path);
    }
    if let Some(config) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(config).join("tsbe").join("editor_settings.json");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("tsbe")
            .join("editor_settings.json");
    }
    PathBuf::from("editor_settings.json")
}

/// Reads the plan from a file, falling back to the web view on any problem.
///
/// A missing file is the normal first-run case and stays quiet; a malformed
/// file is an error the caller logs.
pub fn launch_plan(path: &Path) -> Result<HostPlan, LaunchError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(HostPlan::WebView)
        }
        Err(error) => return Err(LaunchError(format!("cannot read {}: {error}", path.display()))),
    };
    if text.trim().is_empty() {
        return Ok(HostPlan::WebView);
    }
    let settings = EditorSettings::from_json(&text)
        .map_err(|error| LaunchError(format!("{}: {error}", path.display())))?;
    Ok(HostPlan::from_settings(&settings))
}

/// Validates a settings document and writes it where [`resolve`] will read it
/// on the next start. The document is parsed with the same `EditorSettings`
/// the launcher uses, so a bad save is refused here instead of breaking the
/// next start. Returns the host plan the document asks for.
pub fn write_settings(path: &Path, text: &str) -> Result<HostPlan, LaunchError> {
    let settings = EditorSettings::from_json(text)
        .map_err(|error| LaunchError(format!("{}: {error}", path.display())))?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|error| {
                LaunchError(format!("cannot create {}: {error}", parent.display()))
            })?;
        }
    }
    // Write beside the target and rename, so a crash mid-write cannot leave a
    // half-written settings file that fails the next launch.
    let staging = path.with_extension("json.tmp");
    std::fs::write(&staging, text)
        .map_err(|error| LaunchError(format!("cannot write {}: {error}", staging.display())))?;
    std::fs::rename(&staging, path)
        .map_err(|error| LaunchError(format!("cannot replace {}: {error}", path.display())))?;
    Ok(HostPlan::from_settings(&settings))
}

/// [`write_settings`] for the real settings file (`settings_path()`).
pub fn save_settings_text(text: &str) -> Result<HostPlan, LaunchError> {
    write_settings(&settings_path(), text)
}

/// The plan for this machine, with the reason it was chosen.
pub fn resolve() -> (HostPlan, String) {
    let path = settings_path();
    match launch_plan(&path) {
        Ok(HostPlan::Native) => {
            (HostPlan::Native, format!("native host selected in {}", path.display()))
        }
        Ok(HostPlan::WebView) => (HostPlan::WebView, format!("web view selected in {}", path.display())),
        Err(error) => (
            HostPlan::WebView,
            format!("{error}; falling back to the web view"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tsbe-launch-{}-{name}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir.join("editor_settings.json")
    }

    fn write(path: &Path, text: &str) {
        let mut file = std::fs::File::create(path).expect("create");
        file.write_all(text.as_bytes()).expect("write");
    }

    #[test]
    fn missing_file_opens_the_web_view() {
        let path = temp("missing");
        let _ = std::fs::remove_file(&path);
        assert_eq!(launch_plan(&path), Ok(HostPlan::WebView));
    }

    #[test]
    fn each_host_round_trips_through_the_file() {
        let path = temp("hosts");
        write(&path, r#"{"ui_host":"native"}"#);
        assert_eq!(launch_plan(&path), Ok(HostPlan::Native));
        write(&path, r#"{"ui_host":"webview"}"#);
        assert_eq!(launch_plan(&path), Ok(HostPlan::WebView));
        write(&path, r#"{"ui_host":"egui"}"#);
        assert_eq!(launch_plan(&path), Ok(HostPlan::Native), "aliases are accepted");
    }

    #[test]
    fn absent_key_defaults_to_webview() {
        let path = temp("absent");
        write(&path, r#"{"font_size":16}"#);
        assert_eq!(launch_plan(&path), Ok(HostPlan::WebView));
        write(&path, "   ");
        assert_eq!(launch_plan(&path), Ok(HostPlan::WebView));
    }

    #[test]
    fn corrupt_files_fall_back_with_a_reason() {
        let path = temp("corrupt");
        write(&path, "{ this is not json");
        let error = launch_plan(&path).expect_err("must not accept junk");
        assert!(error.0.contains("editor_settings.json"), "{}", error.0);
        write(&path, r#"{"ui_host":"qt"}"#);
        assert!(launch_plan(&path).is_err());
    }

    #[test]
    fn describe_is_stable() {
        assert_eq!(HostPlan::Native.as_str(), "native");
        assert_eq!(HostPlan::WebView.as_str(), "webview");
        let mut settings = EditorSettings::default();
        assert_eq!(HostPlan::from_settings(&settings), HostPlan::WebView);
        settings.ui_host = UiHost::Native;
        assert_eq!(HostPlan::from_settings(&settings), HostPlan::Native);
    }

    #[test]
    fn saved_settings_are_read_back_by_the_launcher() {
        let path = temp("write");
        let _ = std::fs::remove_file(&path);
        let plan = write_settings(&path, r#"{"ui_host":"native","theme":"dark"}"#).expect("valid document");
        assert_eq!(plan, HostPlan::Native);
        assert_eq!(launch_plan(&path), Ok(HostPlan::Native), "the launcher reads what the panel saved");
        // Switching back is the same write with a different value.
        assert_eq!(write_settings(&path, r#"{"ui_host":"webview"}"#), Ok(HostPlan::WebView));
        assert_eq!(launch_plan(&path), Ok(HostPlan::WebView));
        // The staging file does not linger.
        assert!(!path.with_extension("json.tmp").exists());
    }

    #[test]
    fn a_bad_document_never_replaces_the_saved_one() {
        let path = temp("write-bad");
        write_settings(&path, r#"{"ui_host":"native"}"#).expect("seed");
        let error = write_settings(&path, r#"{"ui_host":"qt"}"#).expect_err("junk is refused");
        assert!(error.0.contains("editor_settings.json"), "{}", error.0);
        assert_eq!(launch_plan(&path), Ok(HostPlan::Native), "the previous good file stays");
    }

    #[test]
    fn env_override_is_honoured() {
        let path = temp("env");
        std::env::set_var("TSBE_EDITOR_SETTINGS", &path);
        assert_eq!(settings_path(), path);
        std::env::remove_var("TSBE_EDITOR_SETTINGS");
        assert!(settings_path().ends_with("editor_settings.json"));
    }
}
