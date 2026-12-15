//! The feature contract, mirrored from the TypeScript engine.
//!
//! Every subsystem declares a key, a name and a set of assertions. The runner
//! executes them, so "implemented" is measured rather than claimed — the same
//! rule the TS packages follow, which is what lets the bridge compare the two.

/// Collects assertions for one feature run.
#[derive(Default)]
pub struct Checks {
    pub total: usize,
    pub failures: Vec<String>,
}

impl Checks {
    pub fn new() -> Self {
        Checks::default()
    }

    pub fn ok(&mut self, label: &str, pass: bool) {
        self.total += 1;
        if !pass {
            self.failures.push(label.to_string());
        }
    }

    /// Numeric comparison within `eps`; the label is reported on failure only.
    pub fn close(&mut self, label: &str, actual: f64, expected: f64, eps: f64) {
        let pass = (actual - expected).abs() <= eps;
        self.total += 1;
        if !pass {
            self.failures
                .push(format!("{label}: got {actual:.9}, want {expected:.9} (±{eps})"));
        }
    }

    pub fn eq_usize(&mut self, label: &str, actual: usize, expected: usize) {
        self.total += 1;
        if actual != expected {
            self.failures.push(format!("{label}: got {actual}, want {expected}"));
        }
    }

    pub fn eq_str(&mut self, label: &str, actual: &str, expected: &str) {
        self.total += 1;
        if actual != expected {
            self.failures.push(format!("{label}: got {actual:?}, want {expected:?}"));
        }
    }
}

/// A subsystem that can prove itself.
///
/// `id` and `group` mirror the TypeScript feature catalog. They are what lets
/// the migration be checked rather than announced: a ported feature keeps its
/// number, so the two runners can assert that ids 1..N are covered exactly once
/// across Rust and the remaining TypeScript.
pub trait Feature {
    fn key(&self) -> &'static str;
    fn name(&self) -> &'static str;

    /// Stable catalog id, 0 for engine-level subsystems with no TS counterpart.
    fn id(&self) -> u32 {
        0
    }

    /// Catalog group: `core`, `systems`, `battle`, `world`, `3d`, or `engine`.
    fn group(&self) -> &'static str {
        "engine"
    }

    /// Public surface, so a host can discover what it is calling.
    fn api(&self) -> &'static [&'static str] {
        &[]
    }

    fn run(&self, c: &mut Checks);
}

#[derive(Clone, Debug, PartialEq)]
pub struct FeatureReport {
    pub id: u32,
    pub key: String,
    pub name: String,
    pub group: String,
    pub api: Vec<String>,
    pub checks: usize,
    pub failures: Vec<String>,
}

impl FeatureReport {
    pub fn ok(&self) -> bool {
        self.failures.is_empty()
    }
}

pub fn run_feature<F: Feature + ?Sized>(feature: &F) -> FeatureReport {
    let mut checks = Checks::new();
    feature.run(&mut checks);
    FeatureReport {
        id: feature.id(),
        key: feature.key().to_string(),
        name: feature.name().to_string(),
        group: feature.group().to_string(),
        api: feature.api().iter().map(|name| (*name).to_string()).collect(),
        checks: checks.total,
        failures: checks.failures,
    }
}

/// Escapes one JSON string body. Kept here rather than in each bridge so the
/// webview and the desktop host cannot disagree about the wire shape.
fn json_escape(text: &str) -> String {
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
    format!("\"{}\"", json_escape(text))
}

/// Serialises a whole run for the bridge:
/// `[{"id":1,"key":"physics","group":"engine","api":[…],"name":…,"checks":12,"ok":true,"failures":[]}]`.
///
/// Both `tsbe-wasm` and `tsbe-native` call this, so the React shell reads one
/// schema whether it is served by the browser or the Tauri window.
pub fn reports_json(reports: &[FeatureReport]) -> String {
    let mut out = String::from("[");
    for (index, report) in reports.iter().enumerate() {
        if index > 0 {
            out.push(',');
        }
        let api: Vec<String> = report.api.iter().map(|name| json_string(name)).collect();
        out.push_str(&format!(
            "{{\"id\":{},\"key\":{},\"name\":{},\"group\":{},\"api\":[{}],\"checks\":{},\"ok\":{},\"failures\":[",
            report.id,
            json_string(&report.key),
            json_string(&report.name),
            json_string(&report.group),
            api.join(","),
            report.checks,
            report.ok()
        ));
        for (fail_index, failure) in report.failures.iter().enumerate() {
            if fail_index > 0 {
                out.push(',');
            }
            out.push_str(&json_string(failure));
        }
        out.push_str("]}");
    }
    out.push(']');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Passing;
    impl Feature for Passing {
        fn key(&self) -> &'static str {
            "passing"
        }
        fn name(&self) -> &'static str {
            "Passing"
        }
        fn run(&self, c: &mut Checks) {
            c.ok("always true", true);
            c.close("one is one", 1.0, 1.0, 0.0);
        }
    }

    struct Failing;
    impl Feature for Failing {
        fn key(&self) -> &'static str {
            "failing"
        }
        fn name(&self) -> &'static str {
            "Failing"
        }
        fn run(&self, c: &mut Checks) {
            c.ok("this fails", false);
        }
    }

    #[test]
    fn a_passing_feature_reports_no_failures() {
        let report = run_feature(&Passing);
        assert!(report.ok());
        assert_eq!(report.checks, 2);
    }

    #[test]
    fn a_failing_feature_names_the_assertion() {
        let report = run_feature(&Failing);
        assert!(!report.ok());
        assert_eq!(report.failures, vec!["this fails".to_string()]);
    }
}
