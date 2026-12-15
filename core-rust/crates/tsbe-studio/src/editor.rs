//! editor — the Studio's application shell: menus, settings, and the device
//! check that decides which optional renderer features may switch on.
//!
//! What is real here: the menu model (commands, shortcuts, enablement, search),
//! a typed project/editor settings store with validation and round-trip
//! serialisation, and the device gate that compares a machine against the
//! brief's target. Lumen-style global illumination and Nanite-style virtual
//! geometry are *optional*: they are enabled only when the machine clears the
//! floor, which is the answer to "heavy features on a Mali-G57".
//!
//! What is simplified: no widget layout, no native windowing. This is the state
//! and policy layer the TypeScript shell renders; drawing happens there because
//! a 60 fps editor needs a compositor, not a command buffer per widget.

use tsbe_core::feature::{Checks, Feature};

use crate::budget::DeviceSpecs;

/* ------------------------------------------------------------------- menus */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    File,
    Edit,
    Create,
    Window,
    Help,
}

impl Menu {
    pub fn all() -> [Menu; 5] {
        [Menu::File, Menu::Edit, Menu::Create, Menu::Window, Menu::Help]
    }

    pub fn title(self) -> &'static str {
        match self {
            Menu::File => "File",
            Menu::Edit => "Edit",
            Menu::Create => "Create",
            Menu::Window => "Window",
            Menu::Help => "Help",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    pub menu: Menu,
    /// `Ctrl+S` style, empty when the command has no shortcut.
    pub shortcut: &'static str,
    /// Commands that need an open project are disabled on the start screen
    /// rather than failing when clicked.
    pub needs_project: bool,
    /// Commands that need a display cannot run headless; the CLI says so too.
    pub needs_display: bool,
}

pub const COMMANDS: &[Command] = &[
    Command { id: "file.new", label: "New Project", menu: Menu::File, shortcut: "Ctrl+N", needs_project: false, needs_display: true },
    Command { id: "file.open", label: "Open Project", menu: Menu::File, shortcut: "Ctrl+O", needs_project: false, needs_display: true },
    Command { id: "file.save", label: "Save", menu: Menu::File, shortcut: "Ctrl+S", needs_project: true, needs_display: true },
    Command { id: "file.save_as", label: "Save As", menu: Menu::File, shortcut: "Ctrl+Shift+S", needs_project: true, needs_display: true },
    Command { id: "file.settings", label: "Project Settings", menu: Menu::File, shortcut: "", needs_project: true, needs_display: true },
    Command { id: "file.export", label: "Export", menu: Menu::File, shortcut: "Ctrl+E", needs_project: true, needs_display: false },
    Command { id: "file.quit", label: "Quit", menu: Menu::File, shortcut: "Ctrl+Q", needs_project: false, needs_display: true },
    Command { id: "edit.undo", label: "Undo", menu: Menu::Edit, shortcut: "Ctrl+Z", needs_project: true, needs_display: true },
    Command { id: "edit.redo", label: "Redo", menu: Menu::Edit, shortcut: "Ctrl+Shift+Z", needs_project: true, needs_display: true },
    Command { id: "edit.settings", label: "Editor Settings", menu: Menu::Edit, shortcut: "Ctrl+,", needs_project: false, needs_display: true },
    Command { id: "edit.command_palette", label: "Command Palette", menu: Menu::Edit, shortcut: "Ctrl+K", needs_project: false, needs_display: true },
    Command { id: "create.mesh", label: "Mesh", menu: Menu::Create, shortcut: "Shift+A", needs_project: true, needs_display: true },
    Command { id: "create.material", label: "Material", menu: Menu::Create, shortcut: "", needs_project: true, needs_display: true },
    Command { id: "create.scene", label: "Scene", menu: Menu::Create, shortcut: "", needs_project: true, needs_display: true },
    Command { id: "window.console", label: "Console", menu: Menu::Window, shortcut: "`", needs_project: false, needs_display: true },
    Command { id: "window.profiler", label: "Profiler", menu: Menu::Window, shortcut: "", needs_project: true, needs_display: true },
    Command { id: "window.device_check", label: "Device Specs Check", menu: Menu::Window, shortcut: "", needs_project: false, needs_display: true },
    Command { id: "help.docs", label: "Documentation", menu: Menu::Help, shortcut: "F1", needs_project: false, needs_display: true },
];

/// Commands visible for a menu in a given session state.
pub fn menu_items(menu: Menu, project_open: bool) -> Vec<&'static Command> {
    COMMANDS
        .iter()
        .filter(|c| c.menu == menu && (project_open || !c.needs_project))
        .collect()
}

/// Enablement is separate from visibility: a command can be listed and greyed.
pub fn is_enabled(command: &Command, project_open: bool, has_display: bool) -> bool {
    (!command.needs_project || project_open) && (!command.needs_display || has_display)
}

/// Palette search: case-insensitive substring over label and id, ranked so a
/// prefix match on the label wins over a hit in the id.
pub fn search_commands(query: &str, project_open: bool) -> Vec<&'static Command> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return COMMANDS.iter().collect();
    }
    let mut hits: Vec<(u8, &'static Command)> = COMMANDS
        .iter()
        .filter(|c| project_open || !c.needs_project)
        .filter_map(|c| {
            let label = c.label.to_lowercase();
            let id = c.id.to_lowercase();
            let rank = if label.starts_with(&needle) {
                0
            } else if label.contains(&needle) {
                1
            } else if id.contains(&needle) {
                2
            } else {
                return None;
            };
            Some((rank, c))
        })
        .collect();
    hits.sort_by_key(|(rank, c)| (*rank, c.label));
    hits.into_iter().map(|(_, c)| c).collect()
}

/* --------------------------------------------------------------- main menu */

/// The start screen's five rows. `RecentProjects` is a row with a submenu, not
/// an action, which is why it can be present and disabled at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuAction {
    NewProject,
    OpenProject,
    RecentProjects,
    Settings,
    Quit,
}

impl MenuAction {
    pub fn all() -> [MenuAction; 5] {
        [
            MenuAction::NewProject,
            MenuAction::OpenProject,
            MenuAction::RecentProjects,
            MenuAction::Settings,
            MenuAction::Quit,
        ]
    }

    pub fn id(self) -> &'static str {
        match self {
            MenuAction::NewProject => "project.new",
            MenuAction::OpenProject => "project.open",
            MenuAction::RecentProjects => "project.recent",
            MenuAction::Settings => "app.settings",
            MenuAction::Quit => "app.quit",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            MenuAction::NewProject => "New Project",
            MenuAction::OpenProject => "Open Project",
            MenuAction::RecentProjects => "Recent Projects",
            MenuAction::Settings => "Settings",
            MenuAction::Quit => "Quit",
        }
    }

    pub fn shortcut(self) -> &'static str {
        match self {
            MenuAction::NewProject => "Ctrl+N",
            MenuAction::OpenProject => "Ctrl+O",
            MenuAction::RecentProjects => "",
            MenuAction::Settings => "Ctrl+,",
            MenuAction::Quit => "Ctrl+Q",
        }
    }

    /// The one row that has nothing to show until a project has been opened.
    pub fn needs_recent(self) -> bool {
        matches!(self, MenuAction::RecentProjects)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MainMenuEntry {
    pub action: MenuAction,
    pub enabled: bool,
    /// Shown when the row is dimmed; empty when enabled.
    pub note: &'static str,
}

/// Build the start screen for a session that has (or has not) seen a project.
pub fn main_menu(has_recent: bool) -> [MainMenuEntry; 5] {
    MenuAction::all().map(|action| {
        let enabled = !action.needs_recent() || has_recent;
        MainMenuEntry {
            action,
            enabled,
            note: if enabled { "" } else { "No projects opened yet" },
        }
    })
}

/* ------------------------------------------------------------------ settings */

// The two settings documents live in `settings.rs`, with the recent-project
// list. They are re-exported here so the shell and the CLI keep addressing them
// through the editor namespace.
pub use crate::settings::*;

/* ------------------------------------------------------------- device check */

/// What the Device Specs Check concludes, plus the reasons, because "low
/// quality" with no explanation is not actionable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceReport {
    pub meets_floor: bool,
    pub quality: Quality,
    /// The 60 fps frame budget the check measured, not a vendor spec sheet.
    pub triangles: u64,
    /// Whole 100k-triangle models that fit beside each other in that budget.
    pub models: u32,
    pub gi_allowed: bool,
    pub virtual_geometry_allowed: bool,
    pub volumetric_fog_allowed: bool,
    pub reasons: Vec<String>,
}

impl DeviceReport {
    /// The startup panel's sentence, in the brief's words. The numbers are the
    /// measured budget, so the claim and the check cannot disagree.
    pub fn summary(&self) -> String {
        format!(
            "Your device can handle {} triangles, {} models. Mesh Quality: {}.",
            grouped(self.triangles),
            self.models,
            self.quality.title()
        )
    }
}

/// Judge a machine. The thresholds are the brief's, not invented: 4 GB floor,
/// Vulkan 1.1 / GL 3.2, and the optional features need real headroom.
pub fn check_device(specs: &DeviceSpecs) -> DeviceReport {
    let mut reasons = Vec::new();
    let meets_floor = specs.meets_floor();
    if !meets_floor {
        reasons.push(format!(
            "{} MB RAM or graphics API below the floor (4 GB, Vulkan 1.1 / GL 3.2)",
            specs.ram_mb
        ));
    }

    let budget = specs.budget(crate::budget::DeviceProfile::Playable60);
    // GI needs roughly a quarter of a frame of probe updates; cluster geometry
    // needs enough triangle headroom to stream clusters.
    let gi_allowed = meets_floor && specs.ram_mb >= 6144 && specs.vulkan >= [1, 2];
    let virtual_geometry_allowed = meets_floor && budget.triangles_per_frame >= 1_000_000;
    let volumetric_fog_allowed = meets_floor && specs.fill_mpps >= 2000.0;

    if !gi_allowed {
        reasons.push("global illumination needs 6 GB and Vulkan 1.2".into());
    }
    if !virtual_geometry_allowed {
        reasons.push(format!(
            "virtual geometry needs 1M triangles/frame; this budget is {}",
            budget.triangles_per_frame
        ));
    }
    if !volumetric_fog_allowed {
        reasons.push(format!(
            "volumetric fog needs 2000 MP/s fill; this GPU is {:.0}",
            specs.fill_mpps
        ));
    }

    let quality = if !meets_floor {
        Quality::Low
    } else if specs.ram_mb >= 6144 && budget.models_at_100k() >= 3 {
        Quality::High
    } else if budget.models_at_100k() >= 1 {
        Quality::Medium
    } else {
        Quality::Low
    };

    DeviceReport {
        meets_floor,
        quality,
        triangles: budget.triangles_per_frame,
        models: budget.models_at_100k(),
        gi_allowed,
        virtual_geometry_allowed,
        volumetric_fog_allowed,
        reasons,
    }
}

/* --------------------------------------------------- measured device check */

/// Raw numbers a browser can genuinely measure from a WebGL2 context.
///
/// This is the only device input in the project that is a reading rather than a
/// spec sheet: the shell renders a known triangle load and a full-screen fill
/// pass, times them with `performance.now`, and hands the result here. The
/// vendor and renderer strings come from `WEBGL_debug_renderer_info`, which is
/// the browser's own report and can be masked; the panel says so.
#[derive(Clone, Debug, PartialEq)]
pub struct Measurement {
    pub renderer: String,
    pub vendor: String,
    /// Triangles the context sustained in one 60 fps frame.
    pub triangles_per_frame: u64,
    /// Milliseconds per frame during the triangle benchmark.
    pub frame_ms: f64,
    /// Full-screen fill the context sustained, in megapixels per second.
    pub fill_mpps: f64,
    /// `navigator.deviceMemory` in MB, or 0 when the browser withholds it.
    pub ram_mb: u32,
}

/// Judge measured numbers.
///
/// The thresholds are the same ones `check_device` uses, so a measured phone and
/// a specced phone land on the same quality tier. What differs is the honesty:
/// a WebGL context cannot report its Vulkan level, and a masked renderer string
/// is not an identification, so both are stated in `reasons` instead of being
/// guessed at.
pub fn check_measured(measurement: &Measurement) -> DeviceReport {
    let mut reasons = Vec::new();
    // A browser or driver can lose the timing and report work it never did. The
    // ceiling is a sanity bound, not a target: a 60 fps frame cannot hold more
    // than a handful of millions of shaded triangles, and a consumer GPU does
    // not fill tens of thousands of megapixels a second.
    const MAX_TRIANGLES: u64 = 12_000_000;
    const MAX_FILL_MPPS: f64 = 30_000.0;
    let triangles = measurement.triangles_per_frame.min(MAX_TRIANGLES);
    if measurement.triangles_per_frame > MAX_TRIANGLES {
        reasons.push(format!(
            "the measured figure of {} triangles was above any plausible GPU and was capped at {}",
            grouped(measurement.triangles_per_frame),
            grouped(MAX_TRIANGLES)
        ));
    }
    let fill_mpps = measurement.fill_mpps.min(MAX_FILL_MPPS);
    if measurement.fill_mpps > MAX_FILL_MPPS {
        reasons.push(format!(
            "the measured fill of {:.0} MP/s was above any plausible GPU and was capped at {:.0}",
            measurement.fill_mpps,
            MAX_FILL_MPPS
        ));
    }
    // The floor is "can this hold 60 fps at all": at least one 100k model and the
    // brief's 4 GB. A browser that hides deviceMemory is not failed for it.
    let meets_floor = triangles >= 100_000 && (measurement.ram_mb == 0 || measurement.ram_mb >= 4096);
    if !meets_floor {
        reasons.push(format!(
            "measured {} triangles per frame at 60 fps and {} MB RAM; the floor is 100,000 and 4 GB",
            grouped(triangles),
            measurement.ram_mb
        ));
    }
    if measurement.ram_mb == 0 {
        reasons.push("the browser did not report device memory; the RAM floor was not applied".into());
    }

    let models = (triangles / 100_000).min(u32::MAX as u64) as u32;
    let gi_allowed = meets_floor && measurement.ram_mb >= 6144 && triangles >= 2_000_000;
    let virtual_geometry_allowed = meets_floor && triangles >= 1_000_000;
    let volumetric_fog_allowed = meets_floor && fill_mpps >= 2000.0;

    if !gi_allowed {
        reasons.push("global illumination needs 6 GB and a measured 2M triangles/frame".into());
    }
    if !virtual_geometry_allowed {
        reasons.push(format!(
            "virtual geometry needs 1M triangles/frame; this measurement is {}",
            grouped(triangles)
        ));
    }
    if !volumetric_fog_allowed {
        reasons.push(format!(
            "volumetric fog needs 2000 MP/s fill; this measurement is {:.0}",
            fill_mpps
        ));
    }
    // Two limits the browser genuinely cannot answer, said plainly.
    reasons.push("Vulkan level is not visible to WebGL; the native build queries it".into());
    if measurement.renderer.trim().is_empty() {
        reasons.push("the renderer string was blocked, so the GPU is unidentified".into());
    }

    let quality = if !meets_floor || triangles < 500_000 {
        Quality::Low
    } else if triangles >= 2_000_000 && measurement.ram_mb >= 6144 {
        Quality::High
    } else {
        Quality::Medium
    };

    DeviceReport {
        meets_floor,
        quality,
        triangles,
        models,
        gi_allowed,
        virtual_geometry_allowed,
        volumetric_fog_allowed,
        reasons,
    }
}

/// The settings a device report implies, with heavy features switched off where
/// the machine cannot carry them.
pub fn recommended_settings(report: &DeviceReport) -> ProjectSettings {
    ProjectSettings {
        quality: report.quality,
        target_fps: if report.quality == Quality::Low { 30 } else { 60 },
        global_illumination: report.gi_allowed,
        virtual_geometry: report.virtual_geometry_allowed,
        volumetric_fog: report.volumetric_fog_allowed,
        ..ProjectSettings::default()
    }
}

/* ---------------------------------------------------------------- feature */

pub struct EditorFeature;

impl Feature for EditorFeature {
    fn key(&self) -> &'static str {
        "studio.p4.editor"
    }
    fn name(&self) -> &'static str {
        "Studio shell"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "menu_items",
            "search_commands",
            "ProjectSettings::validate",
            "main_menu",
            "ProjectSettings::from_json",
            "EditorSettings::from_json",
            "check_device",
        ]
    }
    fn run(&self, c: &mut Checks) {
        // Menus: five, every command belongs to one, ids unique.
        c.eq_usize("menu count", Menu::all().len(), 5);
        c.ok("commands exist", COMMANDS.len() >= 15);
        let mut ids: Vec<&str> = COMMANDS.iter().map(|cmd| cmd.id).collect();
        ids.sort_unstable();
        let before = ids.len();
        ids.dedup();
        c.eq_usize("command ids unique", ids.len(), before);

        // The start screen hides project commands; opening one reveals them.
        let closed = menu_items(Menu::File, false);
        let open = menu_items(Menu::File, true);
        c.ok("start screen hides save", !closed.iter().any(|c| c.id == "file.save"));
        c.ok("open project shows save", open.iter().any(|c| c.id == "file.save"));
        c.ok("new project available closed", closed.iter().any(|c| c.id == "file.new"));

        // Enablement: save needs a project; export works headless.
        let save = COMMANDS.iter().find(|c| c.id == "file.save").unwrap();
        c.ok("save disabled without project", !is_enabled(save, false, true));
        c.ok("save enabled with project", is_enabled(save, true, true));
        let export = COMMANDS.iter().find(|c| c.id == "file.export").unwrap();
        c.ok("export works headless", is_enabled(export, true, false));

        // Palette ranking: "save" must find Save before Save As, and match case
        // insensitively.
        let hits = search_commands("save", true);
        c.eq_str("palette first hit", hits[0].id, "file.save");
        c.ok("palette finds save as", hits.iter().any(|c| c.id == "file.save_as"));
        c.ok("palette is case insensitive", !search_commands("UNDO", true).is_empty());
        c.eq_usize("empty query returns all", search_commands("", true).len(), COMMANDS.len());

        // Settings validation.
        let mut project = ProjectSettings::default();
        c.ok("defaults valid", project.validate().is_ok());
        c.ok("bad package rejected", project.set("package", "Not A Package").is_err());
        c.ok("bad version rejected", project.set("version", "1.0").is_err());
        c.ok("bad fps rejected", project.set("target_fps", "500").is_err());
        c.ok("unknown key rejected", project.set("colour", "red").is_err());
        c.ok("good package accepted", project.set("package", "com.example.courtyard").is_ok());
        c.ok("semver accepted", valid_semver("1.2.3"));
        c.ok("semver rejects leading v", !valid_semver("v1.2.3"));

        // Project settings JSON: what the panel writes is what loads back.
        project.set("quality", "high").unwrap();
        project.set("virtual_geometry", "off").unwrap();
        project.set("targets", "android,linux").unwrap();
        project.set("renderer", "gl").unwrap();
        project.set("orientation", "landscape").unwrap();
        project.set("icon", "art/icon.png").unwrap();
        let back = ProjectSettings::from_json(&project.to_json()).expect("round trip");
        c.ok("project json round trip", back == project);
        c.ok("targets kept", back.targets == vec![Platform::Android, Platform::Linux]);
        c.ok("renderer kept", back.renderer == Renderer::Gl);
        c.ok("orientation kept", back.orientation == Orientation::Landscape);
        c.ok("project file name", PROJECT_FILE == "project.json");
        c.ok(
            "unknown project keys survive",
            ProjectSettings::from_json("{\"future\": 1}")
                .map(|loaded| loaded.preserved.len() == 1)
                .unwrap_or(false),
        );
        c.ok("empty targets rejected", project.set("targets", "").is_err());

        // Main menu: the five rows the brief names, with recent-gated state.
        let cold = main_menu(false);
        c.eq_usize("main menu rows", cold.len(), 5);
        c.ok("main menu has new project", cold.iter().any(|e| e.action == MenuAction::NewProject));
        c.ok("main menu has open project", cold.iter().any(|e| e.action == MenuAction::OpenProject));
        c.ok("main menu has settings", cold.iter().any(|e| e.action == MenuAction::Settings));
        c.ok("main menu has quit", cold.iter().any(|e| e.action == MenuAction::Quit));
        let recent_row = cold.iter().find(|e| e.action == MenuAction::RecentProjects).unwrap();
        c.ok("recent disabled with none", !recent_row.enabled);
        c.ok(
            "recent enabled with one",
            main_menu(true)
                .iter()
                .find(|e| e.action == MenuAction::RecentProjects)
                .unwrap()
                .enabled,
        );

        // Editor settings: accessibility range, theme, RTL.
        let mut editor = EditorSettings::default();
        c.ok("editor defaults valid", editor.validate().is_ok());
        editor.ui_scale = 60;
        c.ok("ui scale bounded", editor.validate().is_err());
        editor.ui_scale = 150;
        c.ok("large ui scale accepted", editor.validate().is_ok());
        c.ok("dark is default", editor.theme == Theme::Dark);
        c.ok("light accepted", editor.set("theme", "light").is_ok());
        c.ok("font size bounded", editor.set("font_size", "40").is_err());
        c.ok("shortcuts accepted", editor.set("shortcuts", "blender").is_ok());
        c.ok("rtl from arabic", editor.set("language", "ar").is_ok() && editor.is_rtl());
        c.ok("ltr from english", editor.set("language", "en-GB").is_ok() && !editor.is_rtl());
        c.ok("editor file name", EDITOR_SETTINGS_FILE == "editor_settings.json");
        let editor_back = EditorSettings::from_json(&editor.to_json()).expect("editor round trip");
        c.ok("editor json round trip", editor_back == editor);

        // Device check: the brief's target clears the floor, a 2 GB phone does not.
        let target = check_device(&DeviceSpecs::target_mobile());
        c.ok("target meets floor", target.meets_floor);
        c.ok("target allows GI", target.gi_allowed);
        // Cluster geometry needs 1M triangles/frame of headroom; the target's
        // 60 fps budget is ~550k, so Nanite-style rendering stays off there.
        c.ok("target disallows virtual geometry", !target.virtual_geometry_allowed);
        c.ok("target disallows volumetric fog", !target.volumetric_fog_allowed);
        c.ok("target has reasons", !target.reasons.is_empty());
        c.ok("target reports triangles", target.triangles > 0);
        c.ok("target reports models", target.models >= 1);
        c.ok("summary names the budget", target.summary().contains("triangles"));
        c.ok("summary names quality", target.summary().contains("Mesh Quality: High"));
        let mut weak = DeviceSpecs::low_end();
        weak.ram_mb = 2048;
        let low = check_device(&weak);
        c.ok("weak device fails floor", !low.meets_floor);
        c.ok("weak device disables GI", !low.gi_allowed);
        c.ok("weak device low quality", low.quality == Quality::Low);

        // Recommended settings honour the report and still validate.
        let recommended = recommended_settings(&low);
        c.ok("recommendations validate", recommended.validate().is_ok());
        c.ok("weak gets 30 fps", recommended.target_fps == 30);
        c.ok("weak heavy features off", !recommended.virtual_geometry && !recommended.volumetric_fog);
        let desktop = check_device(&DeviceSpecs::high_end());
        c.ok("desktop allows virtual geometry", desktop.virtual_geometry_allowed);
        let strong = recommended_settings(&desktop);
        c.ok("desktop gets virtual geometry", strong.virtual_geometry);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        EditorFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn palette_prefers_label_prefix() {
        let hits = search_commands("pro", true);
        // "Project Settings" (prefix) should outrank "Open Project" (contains).
        let project = hits.iter().position(|c| c.id == "file.settings").unwrap();
        let open = hits.iter().position(|c| c.id == "file.open").unwrap();
        assert!(project < open, "{:?}", hits.iter().map(|c| c.id).collect::<Vec<_>>());
    }

    #[test]
    fn settings_json_round_trips_exactly() {
        let mut project = ProjectSettings::default();
        project.name = "Courtyard".into();
        project.package = "com.example.courtyard".into();
        project.quality = Quality::High;
        project.default_scene = Some("scenes/main.tsbe".into());
        let back = ProjectSettings::from_json(&project.to_json()).unwrap();
        assert_eq!(back, project);
    }

    #[test]
    fn main_menu_always_names_the_five_rows() {
        let rows = main_menu(true);
        let titles: Vec<&str> = rows.iter().map(|row| row.action.title()).collect();
        assert_eq!(
            titles,
            ["New Project", "Open Project", "Recent Projects", "Settings", "Quit"]
        );
        assert!(rows.iter().all(|row| row.enabled));
    }

    #[test]
    fn every_shortcut_is_unique_when_present() {
        let mut seen: Vec<&str> = COMMANDS
            .iter()
            .filter(|c| !c.shortcut.is_empty())
            .map(|c| c.shortcut)
            .collect();
        let total = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), total, "duplicate keyboard shortcut");
    }

    fn measured(triangles: u64, frame_ms: f64, fill: f64, ram: u32) -> Measurement {
        Measurement {
            renderer: "ANGLE (NVIDIA, GeForce GTX 1650)".into(),
            vendor: "Google Inc.".into(),
            triangles_per_frame: triangles,
            frame_ms,
            fill_mpps: fill,
            ram_mb: ram,
        }
    }

    #[test]
    fn measured_tiers_follow_the_measured_budget() {
        let high = check_measured(&measured(3_000_000, 16.6, 4000.0, 8192));
        assert!(high.meets_floor);
        assert_eq!(high.quality, Quality::High);
        assert_eq!(high.models, 30);
        assert!(high.gi_allowed && high.virtual_geometry_allowed && high.volumetric_fog_allowed);

        let medium = check_measured(&measured(600_000, 16.6, 900.0, 4096));
        assert_eq!(medium.quality, Quality::Medium);
        assert_eq!(medium.models, 6);
        assert!(!medium.gi_allowed, "6 GB is required for GI");
        assert!(!medium.volumetric_fog_allowed, "900 MP/s is below the fog floor");

        let low = check_measured(&measured(120_000, 16.6, 300.0, 4096));
        assert_eq!(low.quality, Quality::Low);
        assert!(!low.virtual_geometry_allowed);
    }

    #[test]
    fn measured_check_fails_below_the_floor_and_says_why() {
        let report = check_measured(&measured(40_000, 40.0, 200.0, 3072));
        assert!(!report.meets_floor);
        assert_eq!(report.quality, Quality::Low);
        let text = report.reasons.join(" ");
        assert!(text.contains("40,000"), "{text}");
        assert!(text.contains("4 GB"), "{text}");
        assert!(text.contains("Vulkan level is not visible"), "{text}");
    }

    #[test]
    fn an_implausible_measurement_is_capped_and_says_so() {
        // A software rasteriser that batches its work can report the draws as
        // instantaneous. That must not become "5,000 models fit".
        let report = check_measured(&measured(512_820_511, 0.01, 900_000.0, 8192));
        assert_eq!(report.triangles, 12_000_000);
        assert_eq!(report.models, 120);
        let text = report.reasons.join(" ");
        assert!(text.contains("above any plausible GPU"), "{text}");
        assert!(text.contains("capped at 12,000,000"), "{text}");
        // The fill figure is capped too, so the fog decision is not won by it.
        assert!(!report.reasons.iter().any(|r| r.contains("volumetric fog needs")));
    }

    #[test]
    fn a_hidden_memory_figure_is_not_treated_as_zero_gigabytes() {
        let report = check_measured(&measured(800_000, 16.6, 1200.0, 0));
        assert!(report.meets_floor, "unknown RAM must not fail the floor");
        assert!(report.reasons.iter().any(|r| r.contains("did not report device memory")));
        // Without a RAM figure the high tier is not awarded.
        assert_eq!(report.quality, Quality::Medium);
    }
}
