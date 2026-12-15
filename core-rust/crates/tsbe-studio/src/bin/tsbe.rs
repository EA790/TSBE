//! The `tsbe` command line.
//!
//! Commands map onto the same Rust functions the editor calls, so the CLI is not
//! a second implementation that can drift from the UI. Anything that needs a
//! display (the viewport, the sequencer) is refused here and named as such,
//! rather than pretending to work headless.
//!
//! ```text
//! tsbe catalog [--md]         feature registry, optionally as markdown
//! tsbe budget <profile>       performance budget for a device profile
//! tsbe create <name>          write a project skeleton
//! tsbe build [--release]      check the workspace
//! tsbe export <target>        list artefacts the build produces
//! tsbe run <script>           run a project script through the CLI runtime
//! tsbe git status             inspect the working tree (read-only)
//! tsbe doctor                 toolchain and device report
//! ```

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use tsbe_studio::budget::{DeviceProfile, DeviceSpecs};
use tsbe_studio::catalog;
use tsbe_studio::cli::{CliRuntime, Exit};
use tsbe_studio::github::{Github, RepoRef};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match dispatch(&args) {
        Ok(Exit::Ok) => 0,
        Ok(Exit::Usage) => 2,
        Ok(Exit::Err) => 1,
        Err(message) => {
            eprintln!("tsbe: {message}");
            1
        }
    };
    std::process::exit(code);
}

fn dispatch(args: &[String]) -> Result<Exit, String> {
    let Some(command) = args.first().map(String::as_str) else {
        help();
        return Ok(Exit::Usage);
    };
    match command {
        "catalog" => catalog_cmd(&args[1..]),
        "audio" => audio_cmd(&args[1..]),
        "budget" => budget_cmd(&args[1..]),
        "create" => create_cmd(&args[1..]),
        "build" => build_cmd(&args[1..]),
        "export" => export_cmd(&args[1..]),
        "run" => run_cmd(&args[1..]),
        "git" => git_cmd(&args[1..]),
        "doctor" => doctor_cmd(),
        "help" | "--help" | "-h" => {
            help();
            Ok(Exit::Ok)
        }
        other => Err(format!("unknown command {other:?}; try `tsbe help`")),
    }
}

fn help() {
    println!(
        "tsbe - TSBE Studio toolchain\n\
         \n\
         USAGE\n  tsbe <command> [options]\n\
         \n\
         COMMANDS\n\
         \x20 catalog [--md]        feature registry (350 rows); --md emits markdown\n\
         \x20 audio [--json]        platform audio backends and routing order\n\
         \x20 budget <profile>      device budget: low | mid | high | custom\n\
         \x20 create <dir>          write a project skeleton\n\
         \x20 build [--release]     cargo check the workspace\n\
         \x20 export <target>       apk | aab | exe | appimage | all\n\
         \x20 run <script.tsbe>     run a Studio script headlessly\n\
         \x20 git status            read-only repository status\n\
         \x20 doctor                toolchain, device and budget report\n\
         \n\
         The viewport, sequencer and particle editor need a display and are not\n\
         available from this command; they are refused rather than simulated."
    );
}

fn audio_cmd(args: &[String]) -> Result<Exit, String> {
    use tsbe_studio::audio_backends;
    if args.iter().any(|a| a == "--json") {
        // Flat JSON: one object per row, so a script can filter by platform.
        let mut rows = Vec::new();
        for backend in audio_backends::all() {
            rows.push(format!(
                "{{\"id\":\"{}\",\"platform\":\"{}\",\"name\":\"{}\",\"kind\":\"{}\",\"status\":\"{}\",\"latency\":\"{}\",\"channels\":{},\"resamples\":{},\"hotplug\":{},\"dsp\":{}}}",
                backend.id,
                backend.platform.tag(),
                backend.name,
                backend.kind.label(),
                backend.status.letter(),
                backend.latency.label(),
                backend.channels,
                backend.resamples,
                backend.hotplug,
                backend.dsp.map(|name| format!("\"{name}\"")).unwrap_or_else(|| "null".to_string())
            ));
        }
        println!("[{}]", rows.join(","));
        return Ok(Exit::Ok);
    }
    println!("{}", audio_backends::summary());
    println!("\nPreference is what the router tries first; it falls through to the next\nlisted API when a probe does not find one.");
    Ok(Exit::Ok)
}

fn catalog_cmd(args: &[String]) -> Result<Exit, String> {
    if args.iter().any(|a| a == "--md" || a == "--markdown") {
        print!("{}", catalog::to_markdown());
        return Ok(Exit::Ok);
    }
    let [implemented, scaffolded, designed] = catalog::counts();
    let rows = catalog::items();
    println!(
        "Phase 8 catalog: {} rows\n  implemented {:>3}\n  scaffolded  {:>3}\n  designed    {:>3}\n",
        rows.len(),
        implemented,
        scaffolded,
        designed
    );
    for (part, i, s, d) in catalog::counts_by_part() {
        println!(
            "  part {} {:<38} I {:>2}  S {:>2}  D {:>2}",
            part,
            catalog::part_title(part),
            i,
            s,
            d
        );
    }
    let missing: Vec<&str> = rows
        .iter()
        .filter(|r| r.is_implemented())
        .map(|r| r.module)
        .collect();
    println!("\nImplemented modules: {}", dedup(&missing).join(", "));
    Ok(Exit::Ok)
}

fn dedup(items: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !out.iter().any(|seen| seen == item) {
            out.push((*item).to_string());
        }
    }
    out.sort();
    out
}

fn budget_cmd(args: &[String]) -> Result<Exit, String> {
    let profile = args.first().map(String::as_str).unwrap_or("mid");
    let specs = match profile {
        "low" => DeviceSpecs::low_end(),
        "mid" => DeviceSpecs::mid_range(),
        "high" => DeviceSpecs::high_end(),
        other => {
            // A custom profile is read from flags, so a device that is not one
            // of the three presets can still be planned for.
            let mut specs = DeviceSpecs::mid_range();
            for arg in args.iter().filter(|a| a.starts_with("--")) {
                if let Some((key, value)) = arg.split_once('=') {
                    specs = specs.with(key.trim_start_matches("--"), value)
                        .map_err(|e| format!("{key}: {e}"))?;
                }
            }
            if other != "custom" {
                return Err(format!("unknown profile {other:?}"));
            }
            specs
        }
    };
    let budget = specs.budget(DeviceProfile::Playable60);
    println!("{specs}");
    println!("\nBudget at {:.0} fps:", budget.fps_target);
    println!("  triangles / frame {:>12}", budget.triangles_per_frame);
    println!("  draw calls        {:>12}", budget.draw_calls);
    println!("  materials         {:>12}", budget.materials);
    println!("  texture memory    {:>9} MB", budget.texture_mb);
    println!("  models @ 100k tri {:>12}", budget.models_at_100k());
    println!("  mesh quality      {:>12.2}", budget.mesh_quality());
    Ok(Exit::Ok)
}

fn create_cmd(args: &[String]) -> Result<Exit, String> {
    let Some(name) = args.first() else {
        return Err("usage: tsbe create <dir>".into());
    };
    let root = PathBuf::from(name);
    if root.exists() && fs::read_dir(&root).map(|mut d| d.next().is_some()).unwrap_or(false) {
        return Err(format!("{} exists and is not empty", root.display()));
    }
    let project = root.join("project.tsbe");
    fs::create_dir_all(&root).map_err(|e| format!("create {}: {e}", root.display()))?;
    fs::write(
        &project,
        "// TSBE Studio project\nname = \"TSBE project\"\nversion = \"0.1.0\"\ntargets = [\"web\", \"android\", \"desktop\"]\n"
            .replace("TSBE project", &root.file_name().and_then(|n| n.to_str()).unwrap_or("project")),
    )
    .map_err(|e| format!("write {}: {e}", project.display()))?;
    for (dir, note) in [
        ("assets", "Imported meshes, textures and audio."),
        ("scenes", "Scene and prefab documents."),
        ("scripts", "Visual scripts and gameplay data."),
    ] {
        let path = root.join(dir);
        fs::create_dir_all(&path).map_err(|e| format!("create {}: {e}", path.display()))?;
        fs::write(path.join("README.md"), format!("# {dir}\n\n{note}\n"))
            .map_err(|e| format!("write {}: {e}", path.display()))?;
    }
    println!("created {}", project.display());
    Ok(Exit::Ok)
}

fn build_cmd(args: &[String]) -> Result<Exit, String> {
    let release = args.iter().any(|a| a == "--release");
    let mut cmd = Command::new("cargo");
    cmd.args(["check", "-p", "tsbe-studio"]);
    if release {
        cmd.arg("--release");
    }
    println!("$ cargo check -p tsbe-studio{}", if release { " --release" } else { "" });
    let status = cmd.status().map_err(|e| format!("cargo: {e}"))?;
    Ok(if status.success() { Exit::Ok } else { Exit::Err })
}

fn export_cmd(args: &[String]) -> Result<Exit, String> {
    let target = args.first().map(String::as_str).unwrap_or("all");
    let targets: &[(&str, &str, &str)] = &[
        ("apk", "android", "app-release.apk"),
        ("aab", "android", "app-release.aab"),
        ("exe", "windows", "TSBE.exe"),
        ("appimage", "linux", "TSBE.AppImage"),
    ];
    let picked: Vec<&(&str, &str, &str)> = match target {
        "all" => targets.iter().collect(),
        name => targets
            .iter()
            .filter(|(id, _, _)| *id == name)
            .collect(),
    };
    if picked.is_empty() {
        return Err(format!("unknown target {target:?}; apk, aab, exe, appimage, all"));
    }
    // The packaging gate lives in `_engine/TSBE/build/run-build.ts`; this command
    // reports it rather than reimplementing signing and bundling.
    println!("export plan ({target}):");
    for (id, platform, artefact) in &picked {
        println!("  {id:<9} {platform:<8} {artefact}");
    }
    println!("\nrun the packaging gate for real artefacts:");
    println!("  bun run _engine/TSBE/build/run-build.ts --target {target}");
    Ok(Exit::Ok)
}

fn run_cmd(args: &[String]) -> Result<Exit, String> {
    let Some(path) = args.first() else {
        return Err("usage: tsbe run <script.tsbe>".into());
    };
    let source = fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    let mut runtime = CliRuntime::new();
    match runtime.run(&source) {
        Ok(lines) => {
            for line in lines {
                println!("{line}");
            }
            Ok(Exit::Ok)
        }
        Err(e) => Err(format!("{path}: {e}")),
    }
}

fn git_cmd(args: &[String]) -> Result<Exit, String> {
    match args.first().map(String::as_str).unwrap_or("status") {
        "status" => {
            // Read-only by design: committing from a build tool is how a bad
            // tree gets pushed. The editor's GitHub panel owns writes, with
            // OAuth, and this command only reports.
            let repo = RepoRef::detect(Path::new(".")).map_err(|e| e.to_string())?;
            let status = Github::local_status(&repo).map_err(|e| e.to_string())?;
            println!("branch {}  {} tracked  {} modified", status.branch, status.tracked, status.modified);
            for file in status.changed.iter().take(20) {
                println!("  {file}");
            }
            Ok(Exit::Ok)
        }
        other => Err(format!("unknown git subcommand {other:?}")),
    }
}

fn doctor_cmd() -> Result<Exit, String> {
    println!("tsbe-studio {}", env!("CARGO_PKG_VERSION"));
    for (label, program) in [("cargo", "cargo"), ("rustc", "rustc"), ("bun", "bun")] {
        let found = Command::new(program)
            .arg("--version")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string());
        match found {
            Some(version) => println!("  {label:<6} {version}"),
            None => println!("  {label:<6} not found"),
        }
    }
    let specs = DeviceSpecs::mid_range();
    let budget = specs.budget(DeviceProfile::Playable60);
    println!("  {specs}");
    println!("  budget {} triangles/frame, {} draw calls", budget.triangles_per_frame, budget.draw_calls);
    let _ = std::io::stdout().flush();
    Ok(Exit::Ok)
}
