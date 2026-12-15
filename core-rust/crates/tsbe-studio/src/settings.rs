//! Settings: the two documents the Studio writes, and the recent-project list.
//!
//! The files are named in the brief and are the contract with the shell:
//! `project.json` holds what a game *is* (name, icon, version, targets,
//! renderer, audio, input, orientation) and `editor_settings.json` holds how the
//! editor *looks* (theme, type size, layout, shortcuts, language). Both are
//! written with the small JSON codec in `json.rs`; the crate still carries no
//! serialisation dependency.
//!
//! Two behaviours are deliberate:
//!
//!   - **Validation is total.** A settings object that can be constructed with
//!     `Default` is always valid, and every setter applies to a copy and commits
//!     only if the result validates. A rejected edit never half-applies.
//!   - **Unknown keys survive.** Opening a file written by a newer build and
//!     saving it again keeps the keys this build does not know, so an older
//!     editor cannot silently delete a newer setting.

use std::collections::BTreeMap;

use crate::json::{self, Json};

/// The project document's file name, relative to the project root.
pub const PROJECT_FILE: &str = "project.json";
/// The editor preferences' file name, relative to the editor config directory.
pub const EDITOR_SETTINGS_FILE: &str = "editor_settings.json";
/// The last-opened list, so the main menu can offer projects after a restart.
pub const RECENT_FILE: &str = "recent_projects.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingError(pub String);

impl std::fmt::Display for SettingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

fn parse_bool(value: &str) -> Result<bool, SettingError> {
    match value.trim().to_lowercase().as_str() {
        "true" | "on" | "1" | "yes" => Ok(true),
        "false" | "off" | "0" | "no" => Ok(false),
        other => Err(SettingError(format!("{other:?} is not a boolean"))),
    }
}

fn percent(value: &str, label: &str) -> Result<u8, SettingError> {
    let number: u32 = value
        .trim()
        .parse()
        .map_err(|_| SettingError(format!("{label} {value:?} is not a number")))?;
    u8::try_from(number).map_err(|_| SettingError(format!("{label} {number} is outside 0..=255")))
}

/* ----------------------------------------------------------------- targets */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Android,
    Windows,
    Linux,
}

impl Platform {
    pub const ALL: [Platform; 3] = [Platform::Android, Platform::Windows, Platform::Linux];

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Android => "android",
            Platform::Windows => "windows",
            Platform::Linux => "linux",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Platform::Android => "Android",
            Platform::Windows => "Windows",
            Platform::Linux => "Linux",
        }
    }

    pub fn parse(text: &str) -> Option<Platform> {
        match text.trim().to_lowercase().as_str() {
            "android" | "mobile" => Some(Platform::Android),
            "windows" | "win" | "win32" => Some(Platform::Windows),
            "linux" => Some(Platform::Linux),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renderer {
    /// Vulkan 1.3 on the Mali-G57; required for the forward+ path.
    Vulkan,
    /// OpenGL ES 3.2 fallback for devices without a usable Vulkan driver.
    Gl,
}

impl Renderer {
    pub fn as_str(self) -> &'static str {
        match self {
            Renderer::Vulkan => "vulkan",
            Renderer::Gl => "gl",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Renderer::Vulkan => "Vulkan",
            Renderer::Gl => "OpenGL",
        }
    }

    pub fn parse(text: &str) -> Option<Renderer> {
        match text.trim().to_lowercase().as_str() {
            "vulkan" | "vk" => Some(Renderer::Vulkan),
            "gl" | "gles" | "opengl" | "opengl es" => Some(Renderer::Gl),
            _ => None,
        }
    }
}

/// Which way the game may turn. `Auto` allows both on every platform, which is
/// the brief's requirement; a project can still pin one for a fixed-layout game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Auto,
    Portrait,
    Landscape,
}

impl Orientation {
    pub fn as_str(self) -> &'static str {
        match self {
            Orientation::Auto => "auto",
            Orientation::Portrait => "portrait",
            Orientation::Landscape => "landscape",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Orientation::Auto => "Both orientations",
            Orientation::Portrait => "Portrait",
            Orientation::Landscape => "Landscape",
        }
    }

    pub fn parse(text: &str) -> Option<Orientation> {
        match text.trim().to_lowercase().as_str() {
            "auto" | "both" | "sensor" | "fullsensor" => Some(Orientation::Auto),
            "portrait" | "user-portrait" => Some(Orientation::Portrait),
            "landscape" | "user-landscape" => Some(Orientation::Landscape),
            _ => None,
        }
    }

    /// The Android `screenOrientation` value this policy maps to.
    pub fn android_value(self) -> &'static str {
        match self {
            Orientation::Auto => "fullSensor",
            Orientation::Portrait => "sensorPortrait",
            Orientation::Landscape => "sensorLandscape",
        }
    }
}

/* ------------------------------------------------------------------- audio */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioSettings {
    /// All levels are 0..=100, shown as a percentage in the panel.
    pub master: u8,
    pub music: u8,
    pub sfx: u8,
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        AudioSettings { master: 80, music: 70, sfx: 80, muted: false }
    }
}

impl AudioSettings {
    pub fn validate(&self) -> Result<(), SettingError> {
        for (label, value) in [("master", self.master), ("music", self.music), ("sfx", self.sfx)] {
            if value > 100 {
                return Err(SettingError(format!("audio.{label} {value} is outside 0..=100")));
            }
        }
        Ok(())
    }
}

/* ------------------------------------------------------------------- input */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputSettings {
    /// Devices the game listens to. All three default on: the same project runs
    /// on a phone and a desktop, and turning one off is an explicit choice.
    pub touch: bool,
    pub gamepad: bool,
    pub keyboard: bool,
    /// Camera drag sensitivity in percent; 100 is the calibrated default.
    pub sensitivity: u8,
}

impl Default for InputSettings {
    fn default() -> Self {
        InputSettings { touch: true, gamepad: true, keyboard: true, sensitivity: 100 }
    }
}

impl InputSettings {
    pub fn validate(&self) -> Result<(), SettingError> {
        if !(25..=200).contains(&self.sensitivity) {
            return Err(SettingError(format!(
                "input.sensitivity {} is outside 25..=200",
                self.sensitivity
            )));
        }
        if !self.touch && !self.gamepad && !self.keyboard {
            return Err(SettingError("at least one input device must be enabled".into()));
        }
        Ok(())
    }
}

/* ----------------------------------------------------------------- project */

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectSettings {
    pub name: String,
    /// Slug used for artefact names; validated, not guessed.
    pub package: String,
    pub version: String,
    /// Relative path to the icon inside the project, empty when not set.
    pub icon: String,
    pub targets: Vec<Platform>,
    pub renderer: Renderer,
    pub orientation: Orientation,
    pub quality: Quality,
    pub target_fps: u32,
    pub audio: AudioSettings,
    pub input: InputSettings,
    /// Lumen-style probe GI. Off by default on the target device.
    pub global_illumination: bool,
    /// Nanite-style cluster geometry. Off by default on the target device.
    pub virtual_geometry: bool,
    /// Volumetric fog, the most expensive single post effect on mobile.
    pub volumetric_fog: bool,
    pub default_scene: Option<String>,
    /// Keys from a newer file that this build does not understand.
    pub preserved: BTreeMap<String, Json>,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        ProjectSettings {
            name: "Untitled".into(),
            package: "com.example.untitled".into(),
            version: "0.1.0".into(),
            icon: String::new(),
            targets: vec![Platform::Android],
            renderer: Renderer::Vulkan,
            orientation: Orientation::Auto,
            quality: Quality::Medium,
            target_fps: 60,
            audio: AudioSettings::default(),
            input: InputSettings::default(),
            global_illumination: false,
            virtual_geometry: false,
            volumetric_fog: false,
            default_scene: None,
            preserved: BTreeMap::new(),
        }
    }
}

const PROJECT_KEYS: &[&str] = &[
    "name", "package", "version", "icon", "targets", "renderer", "orientation", "quality",
    "target_fps", "audio", "input", "global_illumination", "virtual_geometry", "volumetric_fog",
    "default_scene",
];

/// `major.minor.patch`, all numeric. Rejects "1.0", "v1", "1.0.0-beta" on
/// purpose: a version that cannot be compared is not a version.
pub fn valid_semver(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Reverse-DNS with at least two segments, lowercase, no leading digit per
/// segment. Android's rule, applied everywhere so one package name works on
/// every target.
pub fn valid_package(text: &str) -> bool {
    let segments: Vec<&str> = text.split('.').collect();
    if segments.len() < 2 || text.len() > 155 {
        return false;
    }
    segments.iter().all(|seg| {
        !seg.is_empty()
            && seg.len() <= 63
            && seg.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
            && seg
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    })
}

fn valid_icon(text: &str) -> bool {
    if text.is_empty() {
        return true;
    }
    if text.starts_with('/') || text.contains("..") || text.contains('\\') {
        return false;
    }
    let lower = text.to_lowercase();
    [".png", ".svg", ".webp"].iter().any(|ext| lower.ends_with(ext))
}

impl ProjectSettings {
    pub fn validate(&self) -> Result<(), SettingError> {
        if self.name.trim().is_empty() {
            return Err(SettingError("project name is empty".into()));
        }
        if self.name.len() > 80 {
            return Err(SettingError("project name is longer than 80 characters".into()));
        }
        if !valid_package(&self.package) {
            return Err(SettingError(format!(
                "package {:?} is not reverse-DNS lowercase, e.g. com.example.game",
                self.package
            )));
        }
        if !valid_semver(&self.version) {
            return Err(SettingError(format!("version {:?} is not major.minor.patch", self.version)));
        }
        if !valid_icon(&self.icon) {
            return Err(SettingError(format!(
                "icon {:?} must be a relative .png, .svg or .webp path",
                self.icon
            )));
        }
        if self.targets.is_empty() {
            return Err(SettingError("at least one target platform is required".into()));
        }
        let mut seen: Vec<Platform> = Vec::new();
        for target in &self.targets {
            if seen.contains(target) {
                return Err(SettingError(format!("target {} is listed twice", target.as_str())));
            }
            seen.push(*target);
        }
        if !(15..=240).contains(&self.target_fps) {
            return Err(SettingError(format!(
                "target fps {} is outside 15..=240",
                self.target_fps
            )));
        }
        self.audio.validate()?;
        self.input.validate()?;
        Ok(())
    }

    /// Apply one `key=value` from the settings panel. Unknown keys are an error,
    /// not a silently ignored typo.
    pub fn set(&mut self, key: &str, value: &str) -> Result<(), SettingError> {
        // Apply to a copy and only commit when the result validates. A rejected
        // edit that half-applied would leave the panel showing a value the
        // project does not have.
        let mut candidate = self.clone();
        candidate.assign(key, value)?;
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    fn assign(&mut self, key: &str, value: &str) -> Result<(), SettingError> {
        match key {
            "name" => self.name = value.trim().to_string(),
            "package" => self.package = value.trim().to_string(),
            "version" => self.version = value.trim().to_string(),
            "icon" => self.icon = value.trim().to_string(),
            "targets" => {
                let mut targets = Vec::new();
                for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    let platform = Platform::parse(part).ok_or_else(|| {
                        SettingError(format!(
                            "target {part:?} not android|windows|linux"
                        ))
                    })?;
                    targets.push(platform);
                }
                self.targets = targets;
            }
            "renderer" => {
                self.renderer = Renderer::parse(value)
                    .ok_or_else(|| SettingError(format!("renderer {value:?} not vulkan|gl")))?;
            }
            "orientation" => {
                self.orientation = Orientation::parse(value).ok_or_else(|| {
                    SettingError(format!("orientation {value:?} not auto|portrait|landscape"))
                })?;
            }
            "quality" => {
                self.quality = Quality::parse(value)
                    .ok_or_else(|| SettingError(format!("quality {value:?} not low|medium|high")))?;
            }
            "target_fps" => {
                self.target_fps = value
                    .parse()
                    .map_err(|_| SettingError(format!("target_fps {value:?} is not a number")))?;
            }
            "audio.master" => self.audio.master = percent(value, "audio.master")?,
            "audio.music" => self.audio.music = percent(value, "audio.music")?,
            "audio.sfx" => self.audio.sfx = percent(value, "audio.sfx")?,
            "audio.muted" => self.audio.muted = parse_bool(value)?,
            "input.touch" => self.input.touch = parse_bool(value)?,
            "input.gamepad" => self.input.gamepad = parse_bool(value)?,
            "input.keyboard" => self.input.keyboard = parse_bool(value)?,
            "input.sensitivity" => self.input.sensitivity = percent(value, "input.sensitivity")?,
            "global_illumination" => self.global_illumination = parse_bool(value)?,
            "virtual_geometry" => self.virtual_geometry = parse_bool(value)?,
            "volumetric_fog" => self.volumetric_fog = parse_bool(value)?,
            "default_scene" => {
                self.default_scene = if value.trim().is_empty() {
                    None
                } else {
                    Some(value.trim().to_string())
                }
            }
            other => return Err(SettingError(format!("unknown setting {other:?}"))),
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        let mut map = BTreeMap::new();
        map.insert("name".into(), Json::text(self.name.clone()));
        map.insert("package".into(), Json::text(self.package.clone()));
        map.insert("version".into(), Json::text(self.version.clone()));
        map.insert("icon".into(), Json::text(self.icon.clone()));
        map.insert(
            "targets".into(),
            Json::Array(self.targets.iter().map(|t| Json::text(t.as_str())).collect()),
        );
        map.insert("renderer".into(), Json::text(self.renderer.as_str()));
        map.insert("orientation".into(), Json::text(self.orientation.as_str()));
        map.insert("quality".into(), Json::text(self.quality.as_str()));
        map.insert("target_fps".into(), Json::int(self.target_fps as i64));
        map.insert(
            "audio".into(),
            Json::Object(BTreeMap::from([
                ("master".into(), Json::int(self.audio.master as i64)),
                ("music".into(), Json::int(self.audio.music as i64)),
                ("sfx".into(), Json::int(self.audio.sfx as i64)),
                ("muted".into(), Json::Bool(self.audio.muted)),
            ])),
        );
        map.insert(
            "input".into(),
            Json::Object(BTreeMap::from([
                ("touch".into(), Json::Bool(self.input.touch)),
                ("gamepad".into(), Json::Bool(self.input.gamepad)),
                ("keyboard".into(), Json::Bool(self.input.keyboard)),
                ("sensitivity".into(), Json::int(self.input.sensitivity as i64)),
            ])),
        );
        map.insert(
            "global_illumination".into(),
            Json::Bool(self.global_illumination),
        );
        map.insert("virtual_geometry".into(), Json::Bool(self.virtual_geometry));
        map.insert("volumetric_fog".into(), Json::Bool(self.volumetric_fog));
        map.insert(
            "default_scene".into(),
            Json::text(self.default_scene.clone().unwrap_or_default()),
        );
        for (key, value) in &self.preserved {
            map.entry(key.clone()).or_insert_with(|| value.clone());
        }
        json::write(&Json::Object(map))
    }

    pub fn from_json(text: &str) -> Result<ProjectSettings, SettingError> {
        let root = json::parse(text)
            .map_err(|error| SettingError(format!("{PROJECT_FILE}: {error}")))?;
        let obj = root
            .as_object()
            .ok_or_else(|| SettingError(format!("{PROJECT_FILE} must be an object")))?;
        let mut out = ProjectSettings::default();

        if let Some(value) = text_at(obj, "name")? {
            out.name = value.to_string();
        }
        if let Some(value) = text_at(obj, "package")? {
            out.package = value.to_string();
        }
        if let Some(value) = text_at(obj, "version")? {
            out.version = value.to_string();
        }
        if let Some(value) = text_at(obj, "icon")? {
            out.icon = value.to_string();
        }
        if let Some(items) = array_at(obj, "targets")? {
            let mut targets = Vec::new();
            for item in items {
                let name = item.as_str().ok_or_else(|| {
                    SettingError("targets must be an array of strings".into())
                })?;
                targets.push(Platform::parse(name).ok_or_else(|| {
                    SettingError(format!("target {name:?} not android|windows|linux"))
                })?);
            }
            out.targets = targets;
        }
        if let Some(value) = text_at(obj, "renderer")? {
            out.renderer = Renderer::parse(value)
                .ok_or_else(|| SettingError(format!("renderer {value:?} not vulkan|gl")))?;
        }
        if let Some(value) = text_at(obj, "orientation")? {
            out.orientation = Orientation::parse(value).ok_or_else(|| {
                SettingError(format!("orientation {value:?} not auto|portrait|landscape"))
            })?;
        }
        if let Some(value) = text_at(obj, "quality")? {
            out.quality = Quality::parse(value)
                .ok_or_else(|| SettingError(format!("quality {value:?} not low|medium|high")))?;
        }
        if let Some(value) = int_at(obj, "target_fps")? {
            out.target_fps = u32::try_from(value)
                .map_err(|_| SettingError("target_fps must be a positive integer".into()))?;
        }
        if let Some(group) = object_at(obj, "audio")? {
            if let Some(value) = int_at(group, "master")? {
                out.audio.master = clamp_percent(value, "audio.master")?;
            }
            if let Some(value) = int_at(group, "music")? {
                out.audio.music = clamp_percent(value, "audio.music")?;
            }
            if let Some(value) = int_at(group, "sfx")? {
                out.audio.sfx = clamp_percent(value, "audio.sfx")?;
            }
            if let Some(value) = bool_at(group, "muted")? {
                out.audio.muted = value;
            }
        }
        if let Some(group) = object_at(obj, "input")? {
            if let Some(value) = bool_at(group, "touch")? {
                out.input.touch = value;
            }
            if let Some(value) = bool_at(group, "gamepad")? {
                out.input.gamepad = value;
            }
            if let Some(value) = bool_at(group, "keyboard")? {
                out.input.keyboard = value;
            }
            if let Some(value) = int_at(group, "sensitivity")? {
                out.input.sensitivity = clamp_percent(value, "input.sensitivity")?;
            }
        }
        if let Some(value) = bool_at(obj, "global_illumination")? {
            out.global_illumination = value;
        }
        if let Some(value) = bool_at(obj, "virtual_geometry")? {
            out.virtual_geometry = value;
        }
        if let Some(value) = bool_at(obj, "volumetric_fog")? {
            out.volumetric_fog = value;
        }
        if let Some(value) = text_at(obj, "default_scene")? {
            out.default_scene = if value.is_empty() { None } else { Some(value.to_string()) };
        }
        for (key, value) in obj {
            if !PROJECT_KEYS.contains(&key.as_str()) {
                out.preserved.insert(key.clone(), value.clone());
            }
        }
        out.validate()?;
        Ok(out)
    }
}

/* ------------------------------------------------------------------ editor */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    Low,
    Medium,
    High,
}

impl Quality {
    pub fn parse(text: &str) -> Option<Quality> {
        match text.trim().to_lowercase().as_str() {
            "low" => Some(Quality::Low),
            "medium" | "med" => Some(Quality::Medium),
            "high" => Some(Quality::High),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Quality::Low => "low",
            Quality::Medium => "medium",
            Quality::High => "high",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Quality::Low => "Low",
            Quality::Medium => "Medium",
            Quality::High => "High",
        }
    }

    /// Shadow-map cascade count. Each cascade is a full depth pass, so a mobile
    /// GPU gets two until it proves it can afford three.
    pub fn shadow_cascades(self) -> u8 {
        match self {
            Quality::Low => 1,
            Quality::Medium => 2,
            Quality::High => 4,
        }
    }

    pub fn msaa(self) -> u8 {
        match self {
            Quality::Low => 1,
            Quality::Medium => 2,
            Quality::High => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn as_str(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    pub fn parse(text: &str) -> Option<Theme> {
        match text.trim().to_lowercase().as_str() {
            "dark" | "studio-dark" | "night" => Some(Theme::Dark),
            "light" | "studio-light" | "day" => Some(Theme::Light),
            _ => None,
        }
    }
}

/// How the panels arrange themselves. `Auto` follows the window: columns in
/// landscape (where a 3D viewport wants the width) and one stack in portrait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Auto,
    Columns,
    Stacked,
}

impl Layout {
    pub fn as_str(self) -> &'static str {
        match self {
            Layout::Auto => "auto",
            Layout::Columns => "columns",
            Layout::Stacked => "stacked",
        }
    }

    pub fn parse(text: &str) -> Option<Layout> {
        match text.trim().to_lowercase().as_str() {
            "auto" | "adaptive" => Some(Layout::Auto),
            "columns" | "wide" | "docked" => Some(Layout::Columns),
            "stacked" | "narrow" => Some(Layout::Stacked),
            _ => None,
        }
    }

    /// Resolve `Auto` against the current window shape. The UI calls this with
    /// the CSS media query result so the Rust model and the pixels agree.
    pub fn resolve(self, landscape: bool) -> Layout {
        match self {
            Layout::Auto => {
                if landscape {
                    Layout::Columns
                } else {
                    Layout::Stacked
                }
            }
            fixed => fixed,
        }
    }
}

/// Keyboard presets. `Native` is this editor's own shortcuts; the two named
/// presets remap the common keys for artists arriving from other tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutPreset {
    Native,
    Blender,
    Unity,
}

impl ShortcutPreset {
    pub fn as_str(self) -> &'static str {
        match self {
            ShortcutPreset::Native => "native",
            ShortcutPreset::Blender => "blender",
            ShortcutPreset::Unity => "unity",
        }
    }

    pub fn parse(text: &str) -> Option<ShortcutPreset> {
        match text.trim().to_lowercase().as_str() {
            "native" | "default" | "tsbe" => Some(ShortcutPreset::Native),
            "blender" => Some(ShortcutPreset::Blender),
            "unity" => Some(ShortcutPreset::Unity),
            _ => None,
        }
    }

    /// The one key that differs most between tools: Blender's grab and Unity's
    /// move. Shown in the panel so the choice has a visible consequence.
    pub fn move_tool_key(self) -> &'static str {
        match self {
            ShortcutPreset::Native | ShortcutPreset::Unity => "W",
            ShortcutPreset::Blender => "G",
        }
    }
}

/// Which process draws the editor chrome. `WebView` is the React shell the
/// desktop app loads today; `Native` hands the same document to the Rust
/// renderer so a project can be edited without a web engine. The choice is
/// stored, not guessed, because it changes the startup path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiHost {
    WebView,
    Native,
}

impl UiHost {
    pub fn as_str(self) -> &'static str {
        match self {
            UiHost::WebView => "webview",
            UiHost::Native => "native",
        }
    }

    pub fn parse(text: &str) -> Option<UiHost> {
        match text.trim().to_lowercase().as_str() {
            "webview" | "web" | "react" => Some(UiHost::WebView),
            "native" | "rust" | "slint" | "egui" => Some(UiHost::Native),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct EditorSettings {
    pub theme: Theme,
    /// Interface type size in pixels, 11..=22. Separate from `ui_scale`, which
    /// zooms every control; a low-vision user often wants larger text at 100%.
    pub font_size: u8,
    pub layout: Layout,
    pub shortcuts: ShortcutPreset,
    /// Draw the chrome with the web shell or the Rust renderer.
    pub ui_host: UiHost,
    /// BCP-47-ish tag; right-to-left is derived from it, not guessed.
    pub language: String,
    /// Interface scale in percent; accessibility needs this past 100.
    pub ui_scale: u8,
    pub autosave_seconds: u32,
    pub show_fps: bool,
    /// First-class accessibility: reduced motion, high contrast, screen-reader
    /// labels. Not an afterthought bolted onto a theme.
    pub reduced_motion: bool,
    pub high_contrast: bool,
    pub screen_reader: bool,
    /// Keys from a newer file that this build does not understand.
    pub preserved: BTreeMap<String, Json>,
}

impl Default for EditorSettings {
    fn default() -> Self {
        EditorSettings {
            theme: Theme::Dark,
            font_size: 14,
            layout: Layout::Auto,
            shortcuts: ShortcutPreset::Native,
            ui_host: UiHost::WebView,
            language: "en".into(),
            ui_scale: 100,
            autosave_seconds: 120,
            show_fps: true,
            reduced_motion: false,
            high_contrast: false,
            screen_reader: false,
            preserved: BTreeMap::new(),
        }
    }
}

const EDITOR_KEYS: &[&str] = &[
    "theme", "font_size", "layout", "shortcuts", "ui_host", "language", "ui_scale",
    "autosave_seconds", "show_fps", "reduced_motion", "high_contrast", "screen_reader",
];

/// Languages written right to left. Checked on the primary subtag, so `ar-EG`
/// and `he` both answer true.
const RTL_LANGUAGES: &[&str] = &["ar", "he", "fa", "ur", "ps", "sd", "yi", "dv", "ckb"];

impl EditorSettings {
    pub fn validate(&self) -> Result<(), SettingError> {
        if !(75..=250).contains(&self.ui_scale) {
            return Err(SettingError(format!("ui_scale {} outside 75..=250", self.ui_scale)));
        }
        if !(11..=22).contains(&self.font_size) {
            return Err(SettingError(format!("font_size {} outside 11..=22", self.font_size)));
        }
        if !valid_language(&self.language) {
            return Err(SettingError(format!(
                "language {:?} is not a language tag, e.g. en, en-GB, ar",
                self.language
            )));
        }
        if self.autosave_seconds != 0 && !(15..=3600).contains(&self.autosave_seconds) {
            return Err(SettingError(format!(
                "autosave_seconds {} outside 15..=3600 (0 disables)",
                self.autosave_seconds
            )));
        }
        Ok(())
    }

    /// `true` when the interface should mirror. The shell reads this once and
    /// sets `dir="rtl"` on the root; no component decides on its own.
    pub fn is_rtl(&self) -> bool {
        let primary = self
            .language
            .split(['-', '_'])
            .next()
            .unwrap_or("")
            .to_lowercase();
        RTL_LANGUAGES.contains(&primary.as_str())
    }

    pub fn direction(&self) -> &'static str {
        if self.is_rtl() {
            "rtl"
        } else {
            "ltr"
        }
    }

    pub fn set(&mut self, key: &str, value: &str) -> Result<(), SettingError> {
        let mut candidate = self.clone();
        candidate.assign(key, value)?;
        candidate.validate()?;
        *self = candidate;
        Ok(())
    }

    fn assign(&mut self, key: &str, value: &str) -> Result<(), SettingError> {
        match key {
            "theme" => {
                self.theme = Theme::parse(value)
                    .ok_or_else(|| SettingError(format!("theme {value:?} not dark|light")))?;
            }
            "font_size" => self.font_size = percent(value, "font_size")?,
            "layout" => {
                self.layout = Layout::parse(value).ok_or_else(|| {
                    SettingError(format!("layout {value:?} not auto|columns|stacked"))
                })?;
            }
            "shortcuts" => {
                self.shortcuts = ShortcutPreset::parse(value).ok_or_else(|| {
                    SettingError(format!("shortcuts {value:?} not native|blender|unity"))
                })?;
            }
            "language" => self.language = value.trim().to_string(),
            "ui_host" => {
                self.ui_host = UiHost::parse(value).ok_or_else(|| {
                    SettingError(format!("ui_host {value:?} not webview|native"))
                })?;
            }
            "ui_scale" => self.ui_scale = percent(value, "ui_scale")?,
            "autosave_seconds" => {
                self.autosave_seconds = value
                    .parse()
                    .map_err(|_| SettingError(format!("autosave_seconds {value:?} is not a number")))?;
            }
            "show_fps" => self.show_fps = parse_bool(value)?,
            "reduced_motion" => self.reduced_motion = parse_bool(value)?,
            "high_contrast" => self.high_contrast = parse_bool(value)?,
            "screen_reader" => self.screen_reader = parse_bool(value)?,
            other => return Err(SettingError(format!("unknown setting {other:?}"))),
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        let mut map = BTreeMap::new();
        map.insert("theme".into(), Json::text(self.theme.as_str()));
        map.insert("font_size".into(), Json::int(self.font_size as i64));
        map.insert("layout".into(), Json::text(self.layout.as_str()));
        map.insert("shortcuts".into(), Json::text(self.shortcuts.as_str()));
        map.insert("ui_host".into(), Json::text(self.ui_host.as_str()));
        map.insert("language".into(), Json::text(self.language.clone()));
        map.insert("ui_scale".into(), Json::int(self.ui_scale as i64));
        map.insert("autosave_seconds".into(), Json::int(self.autosave_seconds as i64));
        map.insert("show_fps".into(), Json::Bool(self.show_fps));
        map.insert("reduced_motion".into(), Json::Bool(self.reduced_motion));
        map.insert("high_contrast".into(), Json::Bool(self.high_contrast));
        map.insert("screen_reader".into(), Json::Bool(self.screen_reader));
        for (key, value) in &self.preserved {
            map.entry(key.clone()).or_insert_with(|| value.clone());
        }
        json::write(&Json::Object(map))
    }

    pub fn from_json(text: &str) -> Result<EditorSettings, SettingError> {
        let root = json::parse(text)
            .map_err(|error| SettingError(format!("{EDITOR_SETTINGS_FILE}: {error}")))?;
        let obj = root
            .as_object()
            .ok_or_else(|| SettingError(format!("{EDITOR_SETTINGS_FILE} must be an object")))?;
        let mut out = EditorSettings::default();

        if let Some(value) = text_at(obj, "theme")? {
            out.theme = Theme::parse(value)
                .ok_or_else(|| SettingError(format!("theme {value:?} not dark|light")))?;
        }
        if let Some(value) = int_at(obj, "font_size")? {
            out.font_size = u8::try_from(value)
                .map_err(|_| SettingError("font_size must be 11..=22".into()))?;
        }
        if let Some(value) = text_at(obj, "layout")? {
            out.layout = Layout::parse(value).ok_or_else(|| {
                SettingError(format!("layout {value:?} not auto|columns|stacked"))
            })?;
        }
        if let Some(value) = text_at(obj, "shortcuts")? {
            out.shortcuts = ShortcutPreset::parse(value).ok_or_else(|| {
                SettingError(format!("shortcuts {value:?} not native|blender|unity"))
            })?;
        }
        if let Some(value) = text_at(obj, "language")? {
            out.language = value.to_string();
        }
        if let Some(value) = text_at(obj, "ui_host")? {
            out.ui_host = UiHost::parse(value).ok_or_else(|| {
                SettingError(format!("ui_host {value:?} not webview|native"))
            })?;
        }
        if let Some(value) = int_at(obj, "ui_scale")? {
            out.ui_scale = u8::try_from(value)
                .map_err(|_| SettingError("ui_scale must be 75..=250".into()))?;
        }
        if let Some(value) = int_at(obj, "autosave_seconds")? {
            out.autosave_seconds = u32::try_from(value)
                .map_err(|_| SettingError("autosave_seconds must be positive".into()))?;
        }
        if let Some(value) = bool_at(obj, "show_fps")? {
            out.show_fps = value;
        }
        if let Some(value) = bool_at(obj, "reduced_motion")? {
            out.reduced_motion = value;
        }
        if let Some(value) = bool_at(obj, "high_contrast")? {
            out.high_contrast = value;
        }
        if let Some(value) = bool_at(obj, "screen_reader")? {
            out.screen_reader = value;
        }
        for (key, value) in obj {
            if !EDITOR_KEYS.contains(&key.as_str()) {
                out.preserved.insert(key.clone(), value.clone());
            }
        }
        out.validate()?;
        Ok(out)
    }
}

fn valid_language(text: &str) -> bool {
    let text = text.trim();
    if !(2..=10).contains(&text.len()) {
        return false;
    }
    text.split(['-', '_']).all(|part| {
        !part.is_empty()
            && part.len() <= 8
            && part.bytes().all(|b| b.is_ascii_alphabetic() || b.is_ascii_digit())
    })
}

/* --------------------------------------------------------- recent projects */

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentProject {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentProjects {
    /// Most recent first.
    pub items: Vec<RecentProject>,
    pub capacity: usize,
}

impl Default for RecentProjects {
    fn default() -> Self {
        RecentProjects { items: Vec::new(), capacity: 8 }
    }
}

impl RecentProjects {
    pub fn new(capacity: usize) -> RecentProjects {
        RecentProjects { items: Vec::new(), capacity: capacity.clamp(1, 32) }
    }

    /// Record an open. Re-opening a project moves it to the front rather than
    /// adding a duplicate, and the list is capped so the menu stays short.
    pub fn record(&mut self, name: impl Into<String>, path: impl Into<String>) {
        let path = path.into();
        if path.trim().is_empty() {
            return;
        }
        let name = name.into();
        self.items.retain(|item| item.path != path);
        self.items.insert(
            0,
            RecentProject {
                name: if name.trim().is_empty() {
                    path.clone()
                } else {
                    name
                },
                path,
            },
        );
        self.items.truncate(self.capacity);
    }

    pub fn latest(&self) -> Option<&RecentProject> {
        self.items.first()
    }

    pub fn to_json(&self) -> String {
        let items = self
            .items
            .iter()
            .map(|item| {
                Json::Object(BTreeMap::from([
                    ("name".into(), Json::text(item.name.clone())),
                    ("path".into(), Json::text(item.path.clone())),
                ]))
            })
            .collect();
        json::write(&Json::Object(BTreeMap::from([
            ("capacity".into(), Json::int(self.capacity as i64)),
            ("items".into(), Json::Array(items)),
        ])))
    }

    pub fn from_json(text: &str) -> Result<RecentProjects, SettingError> {
        let root = json::parse(text)
            .map_err(|error| SettingError(format!("{RECENT_FILE}: {error}")))?;
        let obj = root
            .as_object()
            .ok_or_else(|| SettingError(format!("{RECENT_FILE} must be an object")))?;
        let capacity = int_at(obj, "capacity")?.unwrap_or(8);
        let mut out = RecentProjects::new(u32::try_from(capacity).unwrap_or(8) as usize);
        if let Some(items) = array_at(obj, "items")? {
            // The file is already in most-recent-first order. Replaying
            // `record` here would reverse it, so read the list as written and
            // only dedupe and cap it.
            let mut seen: Vec<String> = Vec::new();
            for item in items {
                let entry = item
                    .as_object()
                    .ok_or_else(|| SettingError("recent items must be objects".into()))?;
                let path = text_at(entry, "path")?.unwrap_or("").trim().to_string();
                if path.is_empty() || seen.contains(&path) {
                    continue;
                }
                let name = text_at(entry, "name")?.unwrap_or("").to_string();
                seen.push(path.clone());
                out.items.push(RecentProject {
                    name: if name.trim().is_empty() { path.clone() } else { name },
                    path,
                });
            }
            out.items.truncate(out.capacity);
        }
        Ok(out)
    }
}

/* ------------------------------------------------------------ json helpers */

fn text_at<'a>(obj: &'a BTreeMap<String, Json>, key: &str) -> Result<Option<&'a str>, SettingError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Json::Text(text)) => Ok(Some(text)),
        Some(_) => Err(SettingError(format!("{key} must be a string"))),
    }
}

fn int_at(obj: &BTreeMap<String, Json>, key: &str) -> Result<Option<i64>, SettingError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Json::Number(number)) if number.fract() == 0.0 => Ok(Some(*number as i64)),
        Some(_) => Err(SettingError(format!("{key} must be a whole number"))),
    }
}

fn bool_at(obj: &BTreeMap<String, Json>, key: &str) -> Result<Option<bool>, SettingError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Json::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(SettingError(format!("{key} must be true or false"))),
    }
}

fn object_at<'a>(
    obj: &'a BTreeMap<String, Json>,
    key: &str,
) -> Result<Option<&'a BTreeMap<String, Json>>, SettingError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Json::Object(map)) => Ok(Some(map)),
        Some(_) => Err(SettingError(format!("{key} must be an object"))),
    }
}

fn array_at<'a>(obj: &'a BTreeMap<String, Json>, key: &str) -> Result<Option<&'a [Json]>, SettingError> {
    match obj.get(key) {
        None => Ok(None),
        Some(Json::Array(items)) => Ok(Some(items)),
        Some(_) => Err(SettingError(format!("{key} must be an array"))),
    }
}

fn clamp_percent(value: i64, label: &str) -> Result<u8, SettingError> {
    u8::try_from(value).map_err(|_| SettingError(format!("{label} {value} is outside 0..=100")))
}

/// A machine's number with thousands separators, for the device panel.
pub fn grouped(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_json_round_trips_every_field() {
        let mut project = ProjectSettings::default();
        project.name = "Courtyard".into();
        project.package = "com.example.courtyard".into();
        project.version = "1.2.3".into();
        project.icon = "assets/icon.png".into();
        project.targets = vec![Platform::Android, Platform::Windows, Platform::Linux];
        project.renderer = Renderer::Gl;
        project.orientation = Orientation::Landscape;
        project.quality = Quality::High;
        project.audio = AudioSettings { master: 55, music: 0, sfx: 100, muted: true };
        project.input = InputSettings { touch: false, gamepad: true, keyboard: true, sensitivity: 175 };
        project.global_illumination = true;
        project.default_scene = Some("scenes/main.tsbe".into());

        let text = project.to_json();
        let back = ProjectSettings::from_json(&text).expect("round trip");
        assert_eq!(back, project);
    }

    #[test]
    fn project_json_keeps_keys_from_a_newer_build() {
        let text = r#"{
          "name": "Kept",
          "package": "com.example.kept",
          "future_feature": { "level": 3 },
          "targets": ["android"]
        }"#;
        let project = ProjectSettings::from_json(text).expect("loads");
        assert_eq!(project.name, "Kept");
        let saved = project.to_json();
        assert!(saved.contains("future_feature"), "{saved}");
        let again = ProjectSettings::from_json(&saved).unwrap();
        assert_eq!(again.preserved.len(), 1);
    }

    #[test]
    fn project_rejects_targets_and_icons_it_cannot_ship() {
        let mut project = ProjectSettings::default();
        assert!(project.set("targets", "").is_err());
        assert!(project.set("targets", "android,android").is_err());
        assert!(project.set("targets", "android,switch").is_err());
        assert!(project.set("targets", "android, windows").is_ok());
        assert_eq!(project.targets, vec![Platform::Android, Platform::Windows]);
        assert!(project.set("icon", "../outside.png").is_err());
        assert!(project.set("icon", "/absolute.png").is_err());
        assert!(project.set("icon", "art/logo.txt").is_err());
        assert!(project.set("icon", "art/logo.svg").is_ok());
        assert!(project.set("renderer", "software").is_err());
        assert!(project.set("renderer", "gl").is_ok());
        assert!(project.set("orientation", "sideways").is_err());
        assert!(project.set("orientation", "landscape").is_ok());
    }

    #[test]
    fn editor_json_round_trips_and_derives_rtl() {
        let mut editor = EditorSettings::default();
        editor.theme = Theme::Light;
        editor.font_size = 18;
        editor.layout = Layout::Stacked;
        editor.shortcuts = ShortcutPreset::Blender;
        editor.language = "ar-EG".into();
        editor.high_contrast = true;
        let back = EditorSettings::from_json(&editor.to_json()).expect("round trip");
        assert_eq!(back, editor);
        assert!(back.is_rtl());
        assert_eq!(back.direction(), "rtl");

        let mut english = EditorSettings::default();
        assert!(!english.is_rtl());
        english.language = "he".into();
        assert!(english.is_rtl());
        assert!(EditorSettings::from_json("{\"language\":\"x\"}").is_err());

        let mut bad = EditorSettings::default();
        assert!(bad.set("font_size", "40").is_err());
        assert!(bad.set("theme", "neon").is_err());
        assert!(bad.set("layout", "diagonal").is_err());
        assert!(bad.set("language", "-").is_err());
    }

    #[test]
    fn editor_ui_host_round_trips_and_rejects_junk() {
        let mut editor = EditorSettings::default();
        assert_eq!(editor.ui_host, UiHost::WebView);
        assert!(editor.set("ui_host", "native").is_ok());
        assert_eq!(editor.ui_host, UiHost::Native);
        let saved = editor.to_json();
        assert!(saved.contains("\"ui_host\""), "{saved}");
        assert!(saved.contains("native"), "{saved}");
        assert_eq!(EditorSettings::from_json(&saved).unwrap(), editor);
        assert!(editor.set("ui_host", "qt").is_err());
        assert_eq!(editor.ui_host, UiHost::Native, "failed set must not mutate");
        assert_eq!(UiHost::parse("egui"), Some(UiHost::Native));
        assert_eq!(UiHost::parse("WEBVIEW"), Some(UiHost::WebView));
        assert_eq!(UiHost::parse("swing"), None);
    }

    #[test]
    fn layout_auto_resolves_by_window_shape() {
        assert_eq!(Layout::Auto.resolve(true), Layout::Columns);
        assert_eq!(Layout::Auto.resolve(false), Layout::Stacked);
        assert_eq!(Layout::Stacked.resolve(true), Layout::Stacked);
    }

    #[test]
    fn recent_projects_move_to_front_and_stay_capped() {
        let mut recent = RecentProjects::new(2);
        recent.record("A", "/work/a");
        recent.record("B", "/work/b");
        recent.record("A", "/work/a");
        assert_eq!(recent.items.len(), 2);
        assert_eq!(recent.latest().unwrap().path, "/work/a");
        recent.record("C", "/work/c");
        assert_eq!(recent.items.len(), 2);
        assert_eq!(recent.items[0].path, "/work/c");
        assert!(recent.items.iter().all(|item| item.path != "/work/b"));

        let text = recent.to_json();
        let back = RecentProjects::from_json(&text).unwrap();
        assert_eq!(back, recent);
        assert!(RecentProjects::from_json("{\"nope\":1}").is_ok());
    }

    #[test]
    fn grouped_keeps_the_numbers_readable() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_234), "1,234");
        assert_eq!(grouped(550_000), "550,000");
        assert_eq!(grouped(12_345_678), "12,345,678");
    }
}
