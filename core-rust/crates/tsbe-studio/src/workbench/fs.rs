//! The project filesystem and the terminal behind the Files, Terminal and Code
//! Editor pages.
//!
//! The browser has no project directory it can write to, so the workbench
//! keeps a real in-memory project tree (assets, scenes, scripts, models,
//! textures). The code editor edits the same tree the terminal reads: a file
//! saved in the editor is visible to `cat`, and `run Scripts/setup.wb` executes
//! scene commands against the live editing session through the host callback.

use super::{arg_b, arg_s, err, esc, ok};
use crate::json::Json;
use crate::mesh::Mesh;
use crate::objio::ObjDoc;
use crate::studio_session::Session;
use crate::terminal::{split_args, Level, Log};
use crate::vscript::{Graph, NodeKind, Value, Vm};
use std::collections::BTreeMap;

pub struct FsState {
    pub files: BTreeMap<String, String>,
    pub cwd: String,
    pub log: Log,
    pub history: Vec<String>,
    pub rev: u32,
}

const TERMINAL_HELP: &str = "Commands
  ls [dir]          list a folder
  cd <dir>          change folder (.. and / work)
  pwd               print the working folder
  tree              print the whole project
  cat <file>        print a file
  mkdir <dir>       create a folder
  touch <file>      create an empty file
  echo <text>       print text
  rm <path>         delete a file or folder
  mv <from> <to>    rename a file or folder
  run <file.wb>     run a scene script line by line
  vscript <file>    run a visual-script graph (.vb.json)
  build             run the Studio check suite and report counts
  clear             clear the console
  help              this list";

fn setup_script() -> String {
    [
        "# setup.wb — run from the terminal with: run Scripts/setup.wb",
        "# Each line is a TSBE scene command from the same session the Viewport edits.",
        "select Cube",
        "move 0 1.2 0",
        "rotate 0 20 0",
        "stats",
    ]
    .join("\n")
}

fn greet_graph() -> &'static str {
    r#"{
  "entry": 9,
  "nodes": [
    { "id": 0, "kind": "literal", "value": 2 },
    { "id": 1, "kind": "literal", "value": 3 },
    { "id": 2, "kind": "add", "a": 0, "b": 1 },
    { "id": 3, "kind": "literal", "value": 5 },
    { "id": 4, "kind": "compare", "a": 2, "b": 3 },
    { "id": 5, "kind": "literal", "text": "2 + 3 = 5: the graph is live" },
    { "id": 6, "kind": "literal", "text": "the sum did not match 5" },
    { "id": 7, "kind": "branch", "cond": 4, "then": 5, "else": 6 },
    { "id": 8, "kind": "event", "name": "start" },
    { "id": 9, "kind": "return", "value": 7 }
  ]
}"#
}

const HELLO_JS: &str = r#"// hello.js — sample studio script. Edit it here and save with Ctrl S.
export function describe(scene) {
  const visible = scene.nodes.filter((node) => node.visible);
  return `${visible.length} of ${scene.nodes.length} nodes visible in ${scene.name}`;
}

export function tris(scene) {
  return scene.nodes.reduce((sum, node) => sum + (node.tris ?? 0), 0);
}
"#;

const ASSETS_README: &str = "# Assets

Files in this project live in the workbench's in-memory filesystem, owned by
Rust. The Code Editor edits them, the terminal reads them, and the Files page
imports and exports them to disk.

- `Scenes/main.scene.json` is a saved TSBE scene document.
- `Scripts/setup.wb` is a scene script; run it with `run Scripts/setup.wb`.
- `Scripts/greet.vb.json` is a visual-script graph; run it with
  `vscript Scripts/greet.vb.json`.
- `Models/crate.obj` is a unit cube in Wavefront OBJ.
";

const CHECKER_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="256" height="256" viewBox="0 0 256 256">
  <rect width="256" height="256" fill="#3a3a42"/>
  <g fill="#4a4a56">
    <rect x="0" y="0" width="32" height="32"/><rect x="64" y="0" width="32" height="32"/>
    <rect x="128" y="0" width="32" height="32"/><rect x="192" y="0" width="32" height="32"/>
    <rect x="32" y="32" width="32" height="32"/><rect x="96" y="32" width="32" height="32"/>
    <rect x="160" y="32" width="32" height="32"/><rect x="224" y="32" width="32" height="32"/>
  </g>
</svg>
"##;

fn seed_files() -> BTreeMap<String, String> {
    let mut files = BTreeMap::new();
    files.insert("Assets/README.md".into(), ASSETS_README.into());
    files.insert(
        "Scenes/main.scene.json".into(),
        Session::new_project("Main").to_document(),
    );
    files.insert("Scripts/setup.wb".into(), setup_script());
    files.insert("Scripts/hello.js".into(), HELLO_JS.into());
    files.insert("Scripts/greet.vb.json".into(), greet_graph().into());
    files.insert("Models/crate.obj".into(), ObjDoc::from_mesh(&Mesh::cube(1.0), "crate"));
    files.insert("Textures/checker.svg".into(), CHECKER_SVG.into());
    files
}

/// Normalise a path to `Folder/File` form. Rejects traversal and empty names.
pub fn norm_path(raw: &str) -> Result<String, String> {
    let mut parts: Vec<&str> = Vec::new();
    let normalised = raw.replace('\\', "/");
    for part in normalised.split('/') {
        match part.trim() {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(format!("{raw:?} leaves the project folder"));
                }
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        return Err("a path needs a name".into());
    }
    Ok(parts.join("/"))
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Trace => "trace",
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
    }
}

impl FsState {
    pub fn new() -> FsState {
        let mut log = Log::new(200);
        log.info("Workbench filesystem ready: 7 files in 5 folders");
        FsState { files: seed_files(), cwd: "/".into(), log, history: Vec::new(), rev: 1 }
    }

    fn touch(&mut self) {
        self.rev += 1;
    }

    fn dirs(&self) -> Vec<String> {
        let mut set: Vec<String> = Vec::new();
        for path in self.files.keys() {
            let parts: Vec<&str> = path.split('/').collect();
            for i in 1..parts.len() {
                let dir = parts[..i].join("/");
                if !set.contains(&dir) {
                    set.push(dir);
                }
            }
        }
        set.sort();
        set
    }

    fn is_dir(&self, path: &str) -> bool {
        path.is_empty() || path == "/" || path.trim_matches('/').is_empty() || self.dirs().iter().any(|d| d == path)
    }

    fn state_fields(&self) -> String {
        let dirs: Vec<String> = self.dirs().iter().map(|d| format!("\"{}\"", esc(d))).collect();
        let files: Vec<String> = self
            .files
            .iter()
            .map(|(path, text)| {
                format!("{{\"path\":\"{}\",\"size\":{}}}", esc(path), text.len())
            })
            .collect();
        format!(
            "\"cwd\":\"{}\",\"revision\":{},\"dirs\":[{}],\"files\":[{}]",
            esc(&self.cwd),
            self.rev,
            dirs.join(","),
            files.join(",")
        )
    }

    fn logs_json(&self) -> String {
        let parts: Vec<String> = self
            .log
            .entries
            .iter()
            .map(|e| {
                format!(
                    "{{\"level\":\"{}\",\"text\":\"{}\"}}",
                    level_name(e.level),
                    esc(&e.message)
                )
            })
            .collect();
        format!("[{}]", parts.join(","))
    }

    fn term_state(&self) -> String {
        let hist: Vec<String> = self.history.iter().map(|h| format!("\"{}\"", esc(h))).collect();
        format!(
            "\"cwd\":\"{}\",\"revision\":{},\"logs\":{},\"history\":[{}]",
            esc(&self.cwd),
            self.rev,
            self.logs_json(),
            hist.join(",")
        )
    }

    /// Resolve a user-typed path against `cwd`. Returns `"/"` for the project
    /// root and `"Folder/File"` (no leading slash) for everything else.
    fn resolve(&self, raw: &str) -> Result<String, String> {
        let raw = raw.trim().replace('\\', "/");
        let base = if raw.starts_with('/') { "" } else { self.cwd.trim_matches('/') };
        let mut parts: Vec<&str> = Vec::new();
        for part in base.split('/').chain(raw.split('/')) {
            match part.trim() {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(format!("{raw:?} leaves the project folder"));
                    }
                }
                other => parts.push(other),
            }
        }
        if parts.is_empty() {
            Ok("/".into())
        } else {
            Ok(parts.join("/"))
        }
    }

    fn dir_of(&self, path: &str) -> String {
        match path.rfind('/') {
            Some(i) => path[..i].to_string(),
            None => "/".into(),
        }
    }

    /* ------------------------------------------------------------- dispatch */

    pub fn exec(
        &mut self,
        ns: &str,
        op: &str,
        args: &Json,
        scene: &mut dyn FnMut(&str) -> Result<String, String>,
        run_checks: &mut dyn FnMut() -> (usize, usize, usize),
    ) -> String {
        match ns {
            "fs" => self.exec_fs(op, args),
            "term" => self.exec_term(op, args, scene, run_checks),
            _ => err(format!("unknown filesystem namespace {ns:?}")),
        }
    }

    fn exec_fs(&mut self, op: &str, args: &Json) -> String {
        match op {
            "state" => ok(&self.state_fields()),
            "read" => match norm_path(&arg_s(args, "path", "")) {
                Ok(path) => match self.files.get(&path) {
                    Some(text) => ok(&format!("\"path\":\"{}\",\"text\":\"{}\"", esc(&path), esc(text))),
                    None => err(format!("{path} does not exist")),
                },
                Err(e) => err(e),
            },
            "write" => match norm_path(&arg_s(args, "path", "")) {
                Ok(path) => {
                    let text = arg_s(args, "text", "");
                    self.files.insert(path.clone(), text);
                    self.touch();
                    ok(&format!("\"path\":\"{}\",{}", esc(&path), self.state_fields()))
                }
                Err(e) => err(e),
            },
            "create" => match norm_path(&arg_s(args, "path", "")) {
                Ok(path) => {
                    let dir = arg_b(args, "dir", false);
                    if dir {
                        let probe = format!("{path}/.keep");
                        if self.files.contains_key(&probe) || self.is_dir(&path) {
                            return err(format!("{path} already exists"));
                        }
                        self.files.insert(probe, String::new());
                    } else {
                        if self.files.contains_key(&path) {
                            return err(format!("{path} already exists"));
                        }
                        if self.is_dir(&path) {
                            return err(format!("{path} is a folder"));
                        }
                        self.files.insert(path.clone(), String::new());
                    }
                    self.touch();
                    ok(&format!("\"path\":\"{}\",{}", esc(&path), self.state_fields()))
                }
                Err(e) => err(e),
            },
            "delete" => {
                let raw = arg_s(args, "path", "");
                match norm_path(&raw) {
                    Ok(path) => {
                        let prefix = format!("{path}/");
                        let before = self.files.len();
                        self.files.retain(|k, _| k != &path && !k.starts_with(&prefix));
                        if self.files.len() == before {
                            return err(format!("{path} does not exist"));
                        }
                        self.touch();
                        ok(&self.state_fields())
                    }
                    Err(e) => err(e),
                }
            }
            "rename" => {
                let from = match norm_path(&arg_s(args, "from", "")) {
                    Ok(p) => p,
                    Err(e) => return err(e),
                };
                let to = match norm_path(&arg_s(args, "to", "")) {
                    Ok(p) => p,
                    Err(e) => return err(e),
                };
                if from == to {
                    return err("the source and destination are the same");
                }
                if self.files.contains_key(&to) {
                    return err(format!("{to} already exists"));
                }
                let prefix = format!("{from}/");
                let moving: Vec<(String, String)> = self
                    .files
                    .iter()
                    .filter(|(k, _)| *k == &from || k.starts_with(&prefix))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if moving.is_empty() {
                    return err(format!("{from} does not exist"));
                }
                self.files.retain(|k, _| k != &from && !k.starts_with(&prefix));
                for (k, v) in moving {
                    let next = if k == from {
                        to.clone()
                    } else {
                        format!("{to}/{}", &k[from.len() + 1..])
                    };
                    self.files.insert(next, v);
                }
                self.touch();
                ok(&self.state_fields())
            }
            _ => err(format!("fs has no operation {op:?}")),
        }
    }

    fn exec_term(
        &mut self,
        op: &str,
        args: &Json,
        scene: &mut dyn FnMut(&str) -> Result<String, String>,
        run_checks: &mut dyn FnMut() -> (usize, usize, usize),
    ) -> String {
        match op {
            "state" => ok(&self.term_state()),
            "clear_log" => {
                self.log.clear();
                ok(&self.term_state())
            }
            "exec" => {
                let line = arg_s(args, "line", "").trim().to_string();
                if line.is_empty() {
                    return ok(&format!("\"output\":\"\",{}", self.term_state()));
                }
                if self.history.last() != Some(&line) {
                    self.history.push(line.clone());
                    if self.history.len() > 60 {
                        self.history.remove(0);
                    }
                }
                self.log.info(&format!("> {line}"));
                let result = self.run_line(&line, scene, run_checks);
                let (output, error) = match result {
                    Ok(text) => {
                        self.log.info(if text.is_empty() { "(done)" } else { text.as_str() });
                        (text, String::new())
                    }
                    Err(text) => {
                        self.log.error(&text);
                        (text.clone(), text)
                    }
                };
                ok(&format!(
                    "\"output\":\"{}\",\"error\":\"{}\",{}",
                    esc(&output),
                    esc(&error),
                    self.term_state()
                ))
            }
            _ => err(format!("term has no operation {op:?}")),
        }
    }

    fn run_line(
        &mut self,
        line: &str,
        scene: &mut dyn FnMut(&str) -> Result<String, String>,
        run_checks: &mut dyn FnMut() -> (usize, usize, usize),
    ) -> Result<String, String> {
        let args = split_args(line)?;
        let Some((name, rest)) = args.split_first() else {
            return Ok(String::new());
        };
        let name = name.as_str();
        match name {
            "help" => Ok(TERMINAL_HELP.to_string()),
            "pwd" => Ok(self.cwd.clone()),
            "echo" => Ok(rest.join(" ")),
            "clear" => {
                self.log.clear();
                Ok(String::new())
            }
            "ls" => {
                let target = self.resolve(rest.first().map(String::as_str).unwrap_or(""))?;
                if self.files.contains_key(&target) {
                    return Ok(target);
                }
                if !self.is_dir(&target) {
                    return Err(format!("{target} is not a folder"));
                }
                let prefix = if target == "/" { String::new() } else { format!("{target}/") };
                let mut entries: Vec<String> = Vec::new();
                for dir in self.dirs() {
                    if let Some(rest) = dir.strip_prefix(&prefix) {
                        if !rest.contains('/') && !rest.is_empty() {
                            entries.push(format!("{rest}/"));
                        }
                    }
                }
                for path in self.files.keys() {
                    if let Some(rest) = path.strip_prefix(&prefix) {
                        if !rest.contains('/') && !rest.is_empty() {
                            entries.push(rest.to_string());
                        }
                    }
                }
                entries.sort();
                Ok(if entries.is_empty() { "(empty)".into() } else { entries.join("\n") })
            }
            "cd" => {
                let target = self.resolve(rest.first().map(String::as_str).unwrap_or("/"))?;
                if target != "/" && !self.is_dir(&target) {
                    return Err(format!("{target} is not a folder"));
                }
                self.cwd = if target == "/" { "/".into() } else { format!("/{target}") };
                Ok(self.cwd.clone())
            }
            "tree" => {
                let mut out = vec!["/".to_string()];
                for dir in self.dirs() {
                    let depth = dir.matches('/').count() + 1;
                    let leaf = dir.rsplit('/').next().unwrap_or(&dir);
                    out.push(format!("{}{}/", "  ".repeat(depth), leaf));
                }
                for path in self.files.keys() {
                    if path.ends_with("/.keep") {
                        continue;
                    }
                    let depth = path.matches('/').count();
                    let leaf = path.rsplit('/').next().unwrap_or(path);
                    out.push(format!("{}{leaf}", "  ".repeat(depth)));
                }
                Ok(out.join("\n"))
            }
            "cat" => {
                let Some(raw) = rest.first() else {
                    return Err("cat needs a file".into());
                };
                let path = self.resolve(raw)?;
                match self.files.get(&path) {
                    Some(text) => Ok(text.clone()),
                    None => {
                        if self.is_dir(&path) {
                            Err(format!("{path} is a folder"))
                        } else {
                            Err(format!("{path} does not exist"))
                        }
                    }
                }
            }
            "mkdir" => {
                let Some(raw) = rest.first() else {
                    return Err("mkdir needs a folder name".into());
                };
                let path = self.resolve(raw)?;
                if self.is_dir(&path) {
                    return Err(format!("{path} already exists"));
                }
                if self.files.contains_key(&path) {
                    return Err(format!("{path} is a file"));
                }
                self.files.insert(format!("{path}/.keep"), String::new());
                self.touch();
                Ok(format!("created {path}/"))
            }
            "touch" => {
                let Some(raw) = rest.first() else {
                    return Err("touch needs a file name".into());
                };
                let path = self.resolve(raw)?;
                if self.is_dir(&path) {
                    return Err(format!("{path} is a folder"));
                }
                self.files.entry(path.clone()).or_insert_with(String::new);
                self.touch();
                Ok(format!("touched {path}"))
            }
            "rm" => {
                let Some(raw) = rest.first() else {
                    return Err("rm needs a path".into());
                };
                let path = self.resolve(raw)?;
                let prefix = format!("{path}/");
                let before = self.files.len();
                self.files.retain(|k, _| k != &path && !k.starts_with(&prefix));
                if self.files.len() == before {
                    return Err(format!("{path} does not exist"));
                }
                self.touch();
                Ok(format!("removed {path}"))
            }
            "mv" => {
                let (Some(from_raw), Some(to_raw)) = (rest.first(), rest.get(1)) else {
                    return Err("mv needs a source and a destination".into());
                };
                let from = self.resolve(from_raw)?;
                let to = self.resolve(to_raw)?;
                if self.files.contains_key(&to) || self.is_dir(&to) {
                    return Err(format!("{to} already exists"));
                }
                let prefix = format!("{from}/");
                let moving: Vec<(String, String)> = self
                    .files
                    .iter()
                    .filter(|(k, _)| *k == &from || k.starts_with(&prefix))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if moving.is_empty() {
                    return Err(format!("{from} does not exist"));
                }
                self.files.retain(|k, _| k != &from && !k.starts_with(&prefix));
                for (k, v) in moving {
                    let next = if k == from {
                        to.clone()
                    } else {
                        format!("{to}/{}", &k[from.len() + 1..])
                    };
                    self.files.insert(next, v);
                }
                self.touch();
                Ok(format!("renamed {from} to {to}"))
            }
            "run" => {
                let Some(raw) = rest.first() else {
                    return Err("run needs a .wb script".into());
                };
                let path = self.resolve(raw)?;
                let Some(text) = self.files.get(&path).cloned() else {
                    return Err(format!("{path} does not exist"));
                };
                let mut out: Vec<String> = Vec::new();
                let mut ok_count = 0;
                let mut failed = 0;
                for (number, raw_line) in text.lines().enumerate() {
                    let line = raw_line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    match scene(line) {
                        Ok(reply) => {
                            ok_count += 1;
                            out.push(format!("{}: {} → {}", number + 1, line, reply));
                        }
                        Err(e) => {
                            failed += 1;
                            out.push(format!("{}: {} → error: {}", number + 1, line, e));
                        }
                    }
                }
                let summary = format!("ran {path}: {ok_count} ok, {failed} failed");
                out.push(summary);
                if failed > 0 {
                    Err(out.join("\n"))
                } else {
                    Ok(out.join("\n"))
                }
            }
            "vscript" => {
                let Some(raw) = rest.first() else {
                    return Err("vscript needs a .vb.json graph file".into());
                };
                let path = self.resolve(raw)?;
                let Some(text) = self.files.get(&path).cloned() else {
                    return Err(format!("{path} does not exist"));
                };
                let root = match crate::json::parse(&text) {
                    Ok(r) => r,
                    Err(e) => return Err(format!("graph JSON: {} at byte {}", e.message, e.offset)),
                };
                let value = run_graph_json(&root)?;
                Ok(format!("{path} → {value}"))
            }
            "build" => {
                let (features, checks, failures) = run_checks();
                if failures > 0 {
                    Err(format!(
                        "studio checks: {checks} checks across {features} features, {failures} failed"
                    ))
                } else {
                    Ok(format!(
                        "studio checks: {checks} checks across {features} features, 0 failed"
                    ))
                }
            }
            "git" => Err(
                "git is not available in the browser build; the desktop workspace shells out to your system git"
                    .into(),
            ),
            other => Err(format!("unknown command {other:?}. Type `help` for the list.")),
        }
    }
}

fn run_graph_json(root: &Json) -> Result<String, String> {
    let obj = root.as_object().ok_or("the graph must be a JSON object")?;
    let entry = match obj.get("entry") {
        Some(Json::Number(n)) if *n >= 0.0 => *n as usize,
        _ => return Err("the graph needs a numeric entry".into()),
    };
    let nodes = obj
        .get("nodes")
        .and_then(|n| n.as_array())
        .ok_or("the graph needs a nodes array")?;
    let num_of = |v: &Json| match v {
        Json::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    };
    let idx = |node: &Json, key: &str| -> Result<usize, String> {
        match super::arg(node, key) {
            Some(Json::Number(n)) if *n >= 0.0 => Ok(*n as usize),
            _ => Err(format!("node is missing index {key:?}")),
        }
    };
    let mut graph = Graph::new(entry);
    for (position, node) in nodes.iter().enumerate() {
        let kind = arg_s(node, "kind", "");
        let built = match kind.as_str() {
            "literal" => {
                if let Some(text) = super::arg(node, "text").and_then(|t| t.as_str()) {
                    NodeKind::Literal(Value::Text(text.to_string()))
                } else if let Some(Json::Bool(b)) = super::arg(node, "bool") {
                    NodeKind::Literal(Value::Bool(*b))
                } else {
                    NodeKind::Literal(Value::Num(super::arg(node, "value").and_then(num_of).unwrap_or(0.0)))
                }
            }
            "get_var" => NodeKind::GetVar(arg_s(node, "name", "x")),
            "add" => NodeKind::Add(idx(node, "a")?, idx(node, "b")?),
            "compare" => NodeKind::Compare(idx(node, "a")?, idx(node, "b")?),
            "branch" => NodeKind::Branch(idx(node, "cond")?, idx(node, "then")?, idx(node, "else")?),
            "sequence" => NodeKind::Sequence(idx(node, "first")?, idx(node, "second")?),
            "set_var" => NodeKind::SetVar(arg_s(node, "name", "x"), idx(node, "value")?),
            "event" => NodeKind::Event(arg_s(node, "name", "start")),
            "return" => NodeKind::Return(idx(node, "value")?),
            other => return Err(format!("node {position} has unknown kind {other:?}")),
        };
        graph.add(built);
    }
    let program = graph.compile().map_err(|e| format!("compile failed: {e}"))?;
    let mut vm = Vm::new(100_000);
    let value = vm.run(&program).map_err(|e| format!("runtime error: {e}"))?;
    Ok(match value {
        Value::Num(n) => super::num(n as f32),
        Value::Bool(b) => b.to_string(),
        Value::Text(t) => t,
    })
}

/* ------------------------------------------------------------------- tests */

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn args(text: &str) -> Json {
        super::super::parse_args(text)
    }

    #[test]
    fn seeded_tree_has_the_five_folders_and_real_files() {
        let fs = FsState::new();
        let dirs = fs.dirs();
        for dir in ["Assets", "Scenes", "Scripts", "Models", "Textures"] {
            assert!(dirs.contains(&dir.to_string()), "missing folder {dir}: {dirs:?}");
        }
        assert!(fs.files["Scenes/main.scene.json"].contains("tsbe.studio/1"));
        assert!(fs.files["Models/crate.obj"].contains("v 0.5 0.5"));
        assert!(fs.files["Scripts/greet.vb.json"].contains("\"nodes\""));
        let parsed = crate::json::parse(&fs.files["Scenes/main.scene.json"]).expect("scene file is JSON");
        assert!(Session::from_document(&crate::json::write(&parsed)).is_ok(), "the scene file opens again");
    }

    #[test]
    fn paths_are_normalised_and_traversal_is_refused() {
        assert_eq!(norm_path("Scripts/./hello.js").unwrap(), "Scripts/hello.js");
        assert_eq!(norm_path("/Scripts/sub/../hello.js").unwrap(), "Scripts/hello.js");
        assert!(norm_path("../secret").is_err());
        assert!(norm_path("").is_err());
        let mut fs = FsState::new();
        let reply = fs.exec("fs", "read", &args("{\"path\":\"../etc/passwd\"}"), &mut |_| Ok(String::new()), &mut || (0, 0, 0));
        assert!(reply.contains("leaves the project folder"), "{reply}");
    }

    #[test]
    fn files_can_be_created_read_renamed_and_deleted() {
        let mut fs = FsState::new();
        let mut scene = |_c: &str| Ok(String::new());
        let mut checks = || (0usize, 0usize, 0usize);
        let created = fs.exec("fs", "create", &args("{\"path\":\"Scripts/new.js\"}"), &mut scene, &mut checks);
        assert!(created.contains("Scripts/new.js"), "{created}");
        assert!(fs.exec("fs", "create", &args("{\"path\":\"Scripts/new.js\"}"), &mut scene, &mut checks).contains("already exists"));
        fs.exec("fs", "write", &args("{\"path\":\"Scripts/new.js\",\"text\":\"const a = 1;\\n\"}"), &mut scene, &mut checks);
        let read = fs.exec("fs", "read", &args("{\"path\":\"Scripts/new.js\"}"), &mut scene, &mut checks);
        assert!(read.contains("const a = 1;"), "{read}");
        let renamed = fs.exec("fs", "rename", &args("{\"from\":\"Scripts/new.js\",\"to\":\"Scripts/renamed.js\"}"), &mut scene, &mut checks);
        assert!(renamed.contains("Scripts/renamed.js") && !renamed.contains("Scripts/new.js\""), "{renamed}");
        assert!(fs.exec("fs", "read", &args("{\"path\":\"Scripts/new.js\"}"), &mut scene, &mut checks).contains("does not exist"));
        let deleted = fs.exec("fs", "delete", &args("{\"path\":\"Scripts/renamed.js\"}"), &mut scene, &mut checks);
        assert!(!deleted.contains("Scripts/renamed.js"), "{deleted}");
        let made_dir = fs.exec("fs", "create", &args("{\"path\":\"Audio\",\"dir\":true}"), &mut scene, &mut checks);
        assert!(made_dir.contains("\"Audio\""));
    }

    #[test]
    fn terminal_navigates_reads_and_reports_errors() {
        let mut fs = FsState::new();
        let mut scene = |_c: &str| Ok(String::new());
        let mut checks = || (0usize, 0usize, 0usize);
        let run = |fs: &mut FsState, line: &str, scene: &mut dyn FnMut(&str) -> Result<String, String>, checks: &mut dyn FnMut() -> (usize, usize, usize)| -> String {
            fs.exec("term", "exec", &args(&format!("{{\"line\":\"{}\"}}", line.replace('"', "\\\""))), scene, checks)
        };
        let pwd = run(&mut fs, "pwd", &mut scene, &mut checks);
        assert!(pwd.contains("\"output\":\"/\""), "{pwd}");
        let ls = run(&mut fs, "ls", &mut scene, &mut checks);
        assert!(ls.contains("Scripts/\n") || ls.contains("Scripts/\\n"), "{ls}");
        assert!(ls.contains("Assets/"));
        let cd = run(&mut fs, "cd Scripts", &mut scene, &mut checks);
        assert!(cd.contains("\"cwd\":\"/Scripts\"") || cd.contains("\"cwd\":\"\\/Scripts\""), "{cd}");
        assert!(cd.contains("\"cwd\":\"/Scripts\""), "{cd}");
        let cat = run(&mut fs, "cat hello.js", &mut scene, &mut checks);
        assert!(cat.contains("export function describe"), "{cat}");
        let bad = run(&mut fs, "cd Nope", &mut scene, &mut checks);
        assert!(bad.contains("is not a folder"), "{bad}");
        let unknown = run(&mut fs, "frobnicate", &mut scene, &mut checks);
        assert!(unknown.contains("unknown command"), "{unknown}");
        let git = run(&mut fs, "git status", &mut scene, &mut checks);
        assert!(git.contains("not available in the browser build"), "{git}");
        let help = run(&mut fs, "help", &mut scene, &mut checks);
        assert!(help.contains("run <file.wb>") && help.contains("build"), "{help}");
        // History only keeps distinct consecutive lines.
        let state = fs.exec("term", "state", &args("{}"), &mut scene, &mut checks);
        assert!(state.contains("\"history\":[\"pwd\",\"ls\""), "{state}");
        let cleared = fs.exec("term", "clear_log", &args("{}"), &mut scene, &mut checks);
        assert!(cleared.contains("\"logs\":[]"), "{cleared}");
    }

    #[test]
    fn run_executes_scene_scripts_and_reports_failures() {
        let mut fs = FsState::new();
        let seen = RefCell::new(Vec::<String>::new());
        let mut scene = |line: &str| -> Result<String, String> {
            seen.borrow_mut().push(line.to_string());
            if line.starts_with("select Nope") {
                Err("no node called Nope".into())
            } else {
                Ok(format!("did {line}"))
            }
        };
        let mut checks = || (3usize, 120usize, 0usize);
        let ok = fs.exec("term", "exec", &args("{\"line\":\"run Scripts/setup.wb\"}"), &mut scene, &mut checks);
        assert!(ok.contains("4 ok, 0 failed"), "{ok}");
        assert_eq!(seen.borrow().len(), 4, "comments and blank lines are skipped");
        assert!(seen.borrow()[0] == "select Cube" && seen.borrow()[1] == "move 0 1.2 0");
        assert!(ok.contains("ran Scripts/setup.wb"), "{ok}");

        fs.exec("fs", "write", &args("{\"path\":\"Scripts/broken.wb\",\"text\":\"# x\\nselect Nope\\nselect Cube\\n\"}"), &mut scene, &mut checks);
        let failed = fs.exec("term", "exec", &args("{\"line\":\"run Scripts/broken.wb\"}"), &mut scene, &mut checks);
        assert!(failed.contains("1 ok, 1 failed") && failed.contains("no node called Nope"), "{failed}");
        let missing = fs.exec("term", "exec", &args("{\"line\":\"run Scripts/missing.wb\"}"), &mut scene, &mut checks);
        assert!(missing.contains("does not exist"), "{missing}");

        let build = fs.exec("term", "exec", &args("{\"line\":\"build\"}"), &mut scene, &mut checks);
        assert!(build.contains("120 checks across 3 features, 0 failed"), "{build}");
    }

    #[test]
    fn terminal_runs_a_vscript_graph_file() {
        let mut fs = FsState::new();
        let mut scene = |_c: &str| Ok(String::new());
        let mut checks = || (0usize, 0usize, 0usize);
        let reply = fs.exec("term", "exec", &args("{\"line\":\"vscript Scripts/greet.vb.json\"}"), &mut scene, &mut checks);
        assert!(reply.contains("2 + 3 = 5: the graph is live"), "{reply}");
        assert!(reply.contains("\"error\":\"\""), "{reply}");
    }
}
