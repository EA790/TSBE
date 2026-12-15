//! The script runtime behind `tsbe run`.
//!
//! A small, line-oriented language rather than a full script host, because the
//! CLI needs to be useful before it needs to be expressive. Each line is one
//! command; `#` starts a comment. Commands call the same Rust functions the
//! editor calls, so a script cannot do something the UI cannot.
//!
//! ```text
//! # a build-and-budget script
//! budget mid
//! budget --ram=4096 --width=720 --height=1600
//! assert budget.fits 100000 200
//! var name = "courtyard"
//! print $name
//! require tri 100000
//! ```
//!
//! The grammar is intentionally tiny: `print`, `var`, `assert`, `require`,
//! `budget`, `catalog`, and `echo`. Anything else is an error with a line number,
//! which is the behaviour a person needs when a script fails.

use crate::budget::{DeviceProfile, DeviceSpecs, FrameBudget};
use crate::catalog;

/// How a command finished, mirroring a process exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Ok,
    Usage,
    Err,
}

#[derive(Default)]
pub struct CliRuntime {
    vars: Vec<(String, String)>,
    budget: Option<(DeviceSpecs, FrameBudget)>,
}

impl CliRuntime {
    pub fn new() -> Self {
        CliRuntime::default()
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.vars
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    fn set(&mut self, name: &str, value: String) {
        if let Some(slot) = self.vars.iter_mut().find(|(k, _)| k == name) {
            slot.1 = value;
        } else {
            self.vars.push((name.to_string(), value));
        }
    }

    /// Run a whole script, returning the printed lines or the first error.
    pub fn run(&mut self, source: &str) -> Result<Vec<String>, String> {
        let mut out = Vec::new();
        for (index, raw) in source.lines().enumerate() {
            let line_no = index + 1;
            let line = strip_comment(raw).trim();
            if line.is_empty() {
                continue;
            }
            match self.exec(line) {
                Ok(lines) => out.extend(lines),
                Err(e) => return Err(format!("line {line_no}: {e}")),
            }
        }
        Ok(out)
    }

    fn exec(&mut self, line: &str) -> Result<Vec<String>, String> {
        let (command, rest) = match line.split_once(char::is_whitespace) {
            Some((c, r)) => (c, r.trim()),
            None => (line, ""),
        };
        match command {
            "print" | "echo" => Ok(vec![self.interpolate(rest)]),
            "var" => {
                let (name, value) = rest
                    .split_once('=')
                    .ok_or_else(|| "usage: var <name> = <value>".to_string())?;
                let name = name.trim();
                if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                    return Err(format!("bad variable name {name:?}"));
                }
                let value = self.interpolate(value.trim());
                self.set(name, value);
                Ok(Vec::new())
            }
            "budget" => self.budget_cmd(rest),
            "catalog" => {
                let [implemented, scaffolded, designed] = catalog::counts();
                Ok(vec![format!(
                    "catalog {} rows: {implemented} implemented, {scaffolded} scaffolded, {designed} designed",
                    catalog::items().len()
                )])
            }
            "assert" => {
                let (expr, expected) = match rest.rsplit_once(char::is_whitespace) {
                    Some((left, right)) if right == "true" || right == "false" => (left.trim(), right),
                    _ => (rest, "true"),
                };
                let value = self.eval(expr)?;
                let value = if value { "true" } else { "false" };
                if value == expected {
                    Ok(Vec::new())
                } else {
                    Err(format!("assertion failed: {expr} was {value}, wanted {expected}"))
                }
            }
            "require" => {
                // `require tri 100000` asserts the current budget covers it.
                let mut parts = rest.split_whitespace();
                let key = parts.next().ok_or("usage: require <tri|calls|models> <n>")?;
                let n: u64 = parts
                    .next()
                    .ok_or("usage: require <tri|calls|models> <n>")?
                    .parse()
                    .map_err(|_| "expected a whole number".to_string())?;
                let (_, budget) = self
                    .budget
                    .as_ref()
                    .ok_or("no budget yet; run `budget <profile>` first")?;
                let fits = match key {
                    "tri" => budget.fits(n, 0),
                    "calls" => budget.fits(0, n as u32),
                    "models" => budget.models_at_100k() as u64 >= n,
                    other => return Err(format!("unknown requirement {other:?}")),
                };
                if fits {
                    Ok(Vec::new())
                } else {
                    Err(format!("budget does not cover {key} {n}"))
                }
            }
            other => Err(format!("unknown command {other:?}")),
        }
    }

    fn budget_cmd(&mut self, rest: &str) -> Result<Vec<String>, String> {
        let mut specs = match rest.split_whitespace().next() {
            Some("low") => DeviceSpecs::low_end(),
            Some("high") => DeviceSpecs::high_end(),
            Some("target") => DeviceSpecs::target_mobile(),
            _ => DeviceSpecs::mid_range(),
        };
        for flag in rest.split_whitespace().filter(|f| f.starts_with("--")) {
            let (key, value) = flag
                .trim_start_matches("--")
                .split_once('=')
                .ok_or_else(|| format!("flag {flag} needs a value, e.g. --ram=4096"))?;
            specs = specs.with(key, value)?;
        }
        let budget = specs.budget(DeviceProfile::Playable60);
        let mut lines = vec![specs.to_string()];
        lines.push(format!(
            "triangles/frame {}  draw calls {}  models@100k {}  mesh quality {:.2}",
            budget.triangles_per_frame,
            budget.draw_calls,
            budget.models_at_100k(),
            budget.mesh_quality()
        ));
        self.budget = Some((specs, budget));
        Ok(lines)
    }

    /// Evaluate the handful of expressions a script needs. Everything resolves
    /// to a bool or an integer so `assert` has one rule.
    fn eval(&self, expr: &str) -> Result<bool, String> {
        let expr = self.interpolate(expr);
        let (name, args) = match expr.split_once(char::is_whitespace) {
            Some((n, a)) => (n, a.trim()),
            None => (expr.as_str(), ""),
        };
        let mut numbers = args.split_whitespace().map(|a| a.parse::<f64>());
        match name {
            "budget.fits" => {
                let (_, budget) = self.budget.as_ref().ok_or("no budget; run `budget` first")?;
                let tri = numbers
                    .next()
                    .ok_or("budget.fits needs triangles")?
                    .map_err(|_| "triangle count must be a number".to_string())?;
                let calls = numbers.next().and_then(|r| r.ok()).unwrap_or(0.0);
                Ok(budget.fits(tri as u64, calls as u32))
            }
            "budget.models" => {
                let (_, budget) = self.budget.as_ref().ok_or("no budget; run `budget` first")?;
                Ok(budget.models_at_100k() > 0)
            }
            other => Err(format!("unknown expression {other:?}")),
        }
    }

    fn interpolate(&self, text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '$' && chars.peek() == Some(&'{') {
                chars.next();
                let mut name = String::new();
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                    name.push(c);
                }
                out.push_str(self.get(&name).unwrap_or(""));
            } else if c == '$' {
                let mut name = String::new();
                while let Some(&c) = chars.peek() {
                    if c.is_alphanumeric() || c == '_' {
                        name.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                if name.is_empty() {
                    out.push('$');
                } else {
                    out.push_str(self.get(&name).unwrap_or(""));
                }
            } else {
                out.push(c);
            }
        }
        out
    }
}

fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(i) => &line[..i],
        None => line,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variables_interpolate() {
        let mut rt = CliRuntime::new();
        let out = rt
            .run("var name = courtyard\nprint hello ${name}\n")
            .expect("script");
        assert_eq!(out, vec!["hello courtyard"]);
    }

    #[test]
    fn budget_then_require() {
        let mut rt = CliRuntime::new();
        rt.run("budget low\nrequire tri 100000\n").expect("fits");
        assert!(rt.run("budget low\nrequire tri 900000000\n").is_err());
    }

    #[test]
    fn errors_carry_a_line_number() {
        let mut rt = CliRuntime::new();
        let err = rt.run("print ok\nnonsense here\n").unwrap_err();
        assert!(err.starts_with("line 2:"), "{err}");
    }

    #[test]
    fn assert_reports_the_value() {
        let mut rt = CliRuntime::new();
        let err = rt.run("budget low\nassert budget.fits 900000000 10\n").unwrap_err();
        assert!(err.contains("assertion failed"), "{err}");
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let mut rt = CliRuntime::new();
        assert_eq!(rt.run("# nothing\n\n   \n").unwrap(), Vec::<String>::new());
    }
}
