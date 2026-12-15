//! Ported from `apps/system/macro.ts`.
//!
//! A small, deterministic automation format: a list of steps with variables,
//! bounded repetition, validation before anything runs, and exponential backoff
//! for retries. Repetition is capped and nesting bounded so a malformed macro
//! cannot expand without limit, and validation happens before execution so a typo
//! in step nine is reported rather than after eight taps.

use std::collections::BTreeMap;
use tsbe_core::feature::Checks;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepAction {
    Tap,
    Type,
    Swipe,
    Wait,
    Assert,
    Repeat,
    Unknown,
}

impl StepAction {
    fn as_str(self) -> &'static str {
        match self {
            StepAction::Tap => "tap",
            StepAction::Type => "type",
            StepAction::Swipe => "swipe",
            StepAction::Wait => "wait",
            StepAction::Assert => "assert",
            StepAction::Repeat => "repeat",
            StepAction::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct MacroStep {
    pub action: StepAction,
    pub selector: Option<String>,
    pub text: Option<String>,
    pub ms: Option<f64>,
    pub times: Option<f64>,
    pub children: Option<Vec<MacroStep>>,
}

impl Default for StepAction {
    fn default() -> StepAction {
        StepAction::Unknown
    }
}

fn step(action: StepAction) -> MacroStep {
    MacroStep {
        action,
        ..MacroStep::default()
    }
}

fn tap(selector: &str) -> MacroStep {
    MacroStep {
        selector: Some(selector.to_string()),
        ..step(StepAction::Tap)
    }
}

fn text_field(action: StepAction, text: &str) -> MacroStep {
    MacroStep {
        text: Some(text.to_string()),
        ..step(action)
    }
}

fn wait(ms: f64) -> MacroStep {
    MacroStep {
        ms: Some(ms),
        ..step(StepAction::Wait)
    }
}

fn repeat(times: f64, children: Vec<MacroStep>) -> MacroStep {
    MacroStep {
        times: Some(times),
        children: Some(children),
        ..step(StepAction::Repeat)
    }
}

pub type MacroVars = BTreeMap<String, VarValue>;

#[derive(Clone, Debug, PartialEq)]
pub enum VarValue {
    Text(String),
    Number(f64),
    Flag(bool),
}

impl VarValue {
    fn render(&self) -> String {
        match self {
            VarValue::Text(text) => text.clone(),
            VarValue::Number(number) => {
                let mut out = format!("{number}");
                if out.ends_with(".0") {
                    out.truncate(out.len() - 2);
                }
                out
            }
            VarValue::Flag(flag) => flag.to_string(),
        }
    }
}

fn is_word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.'
}

/// Substitutes `{{name}}` with a variable. `{{name|fallback}}` supplies a default;
/// a missing variable with no default is an error, because silently typing the
/// literal braces into a form is worse than stopping.
pub fn interpolate(template: &str, vars: &MacroVars) -> Result<String, String> {
    let mut out = String::new();
    let chars: Vec<char> = template.chars().collect();
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '{' && chars.get(i + 1) == Some(&'{') {
            // Find the closing braces.
            if let Some(close) = (i + 2..chars.len().saturating_sub(1))
                .find(|index| chars[*index] == '}' && chars.get(index + 1) == Some(&'}'))
            {
                let inner: String = chars[i + 2..close].iter().collect();
                let mut split = inner.splitn(2, '|');
                let name = split.next().unwrap_or("").trim().to_string();
                let fallback = split.next().map(|value| value.trim().to_string());
                if !name.is_empty() && name.chars().all(is_word_char) {
                    if let Some(value) = vars.get(&name) {
                        out.push_str(&value.render());
                    } else if let Some(fallback) = fallback {
                        out.push_str(&fallback);
                    } else {
                        return Err(format!("no value for macro variable \"{name}\""));
                    }
                    i = close + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    Ok(out)
}

/// Applies variables to the fields that can contain them.
pub fn bind_step(source: &MacroStep, vars: &MacroVars) -> Result<MacroStep, String> {
    let mut bound = source.clone();
    bound.selector = match &source.selector {
        Some(selector) => Some(interpolate(selector, vars)?),
        None => None,
    };
    bound.text = match &source.text {
        Some(text) => Some(interpolate(text, vars)?),
        None => None,
    };
    Ok(bound)
}

const MAX_DEPTH: usize = 8;
const MAX_EXPANDED: usize = 1000;

fn is_positive_whole(value: Option<f64>) -> Option<usize> {
    match value {
        Some(number) if number >= 1.0 && number.fract() == 0.0 && number.is_finite() => {
            Some(number as usize)
        }
        _ => None,
    }
}

/// Flattens repeat steps and binds variables. Repeat counts multiply, so two
/// nested repeats of ten are a hundred steps — which is why the total is capped.
pub fn expand_steps(steps: &[MacroStep], vars: &MacroVars) -> Result<Vec<MacroStep>, String> {
    let mut out = Vec::new();
    fn visit(
        list: &[MacroStep],
        depth: usize,
        vars: &MacroVars,
        out: &mut Vec<MacroStep>,
    ) -> Result<(), String> {
        if depth > MAX_DEPTH {
            return Err(format!("macro nesting deeper than {MAX_DEPTH}"));
        }
        for source in list {
            if source.action == StepAction::Repeat {
                let times = is_positive_whole(source.times)
                    .ok_or("a repeat needs a positive whole count")?;
                let children = source.children.as_deref().ok_or("a repeat needs children")?;
                for _ in 0..times {
                    visit(children, depth + 1, vars, out)?;
                }
                continue;
            }
            out.push(bind_step(source, vars)?);
            if out.len() > MAX_EXPANDED {
                return Err(format!("a macro cannot expand past {MAX_EXPANDED} steps"));
            }
        }
        Ok(())
    }
    visit(steps, 0, vars, &mut out)?;
    Ok(out)
}

/// Human-readable problems with a macro; an empty list means it is runnable.
pub fn validate_macro(steps: &[MacroStep]) -> Vec<String> {
    let mut problems = Vec::new();
    fn visit(list: &[MacroStep], path: &str, depth: usize, problems: &mut Vec<String>) {
        if depth > MAX_DEPTH {
            problems.push(format!("{path}: nesting is too deep"));
            return;
        }
        for (index, step) in list.iter().enumerate() {
            let where_ = format!("{path}[{index}]");
            if step.action == StepAction::Unknown {
                problems.push(format!("{where_}: unknown action \"{}\"", step.action.as_str()));
                continue;
            }
            let needs_selector = matches!(
                step.action,
                StepAction::Tap | StepAction::Swipe | StepAction::Assert
            );
            if needs_selector && step.selector.as_deref().unwrap_or("").is_empty() {
                problems.push(format!("{where_}: {} needs a selector", step.action.as_str()));
            }
            if step.action == StepAction::Type && step.text.is_none() {
                problems.push(format!("{where_}: type needs text"));
            }
            if step.action == StepAction::Wait {
                let valid = step.ms.map(|ms| ms > 0.0).unwrap_or(false);
                if !valid {
                    problems.push(format!("{where_}: wait needs a positive duration"));
                }
            }
            if step.action == StepAction::Repeat {
                if is_positive_whole(step.times).is_none() {
                    problems.push(format!("{where_}: repeat needs a positive whole count"));
                }
                match &step.children {
                    Some(children) if !children.is_empty() => {
                        visit(children, &format!("{where_}.repeat"), depth + 1, problems);
                    }
                    _ => problems.push(format!("{where_}: repeat needs children")),
                }
            }
        }
    }
    visit(steps, "macro", 0, &mut problems);
    problems
}

/// Estimated wall-clock duration. Waits use their own duration; every other
/// action costs `per_action_ms`, which is the host's measured interaction time.
pub fn estimate_duration(steps: &[MacroStep], per_action_ms: f64) -> Result<f64, String> {
    if per_action_ms < 0.0 {
        return Err("an action cost cannot be negative".to_string());
    }
    fn visit(list: &[MacroStep], depth: usize, per_action_ms: f64) -> Result<f64, String> {
        if depth > MAX_DEPTH {
            return Err("macro nesting is too deep".to_string());
        }
        let mut total = 0.0;
        for step in list {
            if step.action == StepAction::Repeat {
                let times = is_positive_whole(step.times)
                    .filter(|_| step.children.is_some())
                    .ok_or("an invalid repeat cannot be timed")?;
                let children = step.children.as_deref().unwrap_or(&[]);
                let inner = visit(children, depth + 1, per_action_ms)?;
                total += inner * times as f64;
            } else if step.action == StepAction::Wait {
                let ms = step.ms.filter(|ms| *ms > 0.0).ok_or("an invalid wait cannot be timed")?;
                total += ms;
            } else {
                total += per_action_ms;
            }
        }
        Ok(total)
    }
    visit(steps, 0, per_action_ms)
}

/// Exponential backoff for retry `attempt` (1-based), capped. A cap matters: an
/// uncapped doubling reaches hours within a handful of failures.
pub fn retry_delay(attempt: f64, base_ms: f64, cap_ms: f64) -> Result<f64, String> {
    if attempt < 1.0 || attempt.fract() != 0.0 || !attempt.is_finite() {
        return Err("a retry attempt starts at one".to_string());
    }
    if base_ms <= 0.0 {
        return Err("a base delay must be positive".to_string());
    }
    if cap_ms < base_ms {
        return Err("a cap cannot be below the base delay".to_string());
    }
    let exponent = attempt - 1.0;
    let delay = if exponent > 60.0 {
        f64::INFINITY
    } else {
        base_ms * 2f64.powf(exponent)
    };
    Ok(cap_ms.min(delay))
}

/// Counts runnable steps after expansion, without executing them.
pub fn step_count(steps: &[MacroStep], vars: &MacroVars) -> Result<usize, String> {
    Ok(expand_steps(steps, vars)?.len())
}

fn good_macro() -> Vec<MacroStep> {
    vec![
        MacroStep {
            selector: Some("{{submit}}".to_string()),
            ..step(StepAction::Tap)
        },
        MacroStep {
            selector: Some("#name".to_string()),
            text: Some("{{name|Anonymous}}".to_string()),
            ..step(StepAction::Type)
        },
        wait(500.0),
        MacroStep {
            selector: Some(".done".to_string()),
            ..step(StepAction::Assert)
        },
    ]
}

fn vars(pairs: &[(&str, VarValue)]) -> MacroVars {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.clone()))
        .collect()
}

pub struct MacroApp;

impl crate::AppFeature for MacroApp {
    fn id(&self) -> u32 {
        49
    }
    fn key(&self) -> &'static str {
        "macro"
    }
    fn name(&self) -> &'static str {
        "Macro / Automation"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "interpolate",
            "bindStep",
            "expandSteps",
            "validateMacro",
            "estimateDuration",
            "retryDelay",
            "stepCount",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system", "ui"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Parsing, validation and timing are real; the host performs the UI actions."
    }
    fn run(&self, c: &mut Checks) {
        let interp = |template: &str, vars: &MacroVars| interpolate(template, vars).unwrap_or_default();
        c.eq_str(
            "a variable is substituted",
            &interp("Hello {{name}}", &vars(&[("name", VarValue::Text("Ada".to_string()))])),
            "Hello Ada",
        );
        c.eq_str(
            "numbers stringify",
            &interp("{{count}} steps", &vars(&[("count", VarValue::Number(3.0))])),
            "3 steps",
        );
        c.eq_str(
            "booleans stringify",
            &interp("{{flag}}", &vars(&[("flag", VarValue::Flag(true))])),
            "true",
        );
        c.eq_str("a fallback covers a missing variable", &interp("{{missing|n/a}}", &MacroVars::new()), "n/a");
        c.eq_str(
            "whitespace inside the braces is ignored",
            &interp("{{ name }}", &vars(&[("name", VarValue::Text("x".to_string()))])),
            "x",
        );
        c.eq_str("a template without variables is unchanged", &interp("no vars", &MacroVars::new()), "no vars");
        c.eq_str(
            "multiple variables are substituted",
            &interp(
                "{{a}}{{b}}",
                &vars(&[
                    ("a", VarValue::Text("1".to_string())),
                    ("b", VarValue::Text("2".to_string())),
                ]),
            ),
            "12",
        );
        c.ok(
            "a missing variable without a fallback throws",
            interpolate("{{missing}}", &MacroVars::new()).is_err(),
        );

        // Binding.
        let bound = bind_step(&tap("#{{id}}"), &vars(&[("id", VarValue::Number(7.0))])).unwrap();
        c.eq_str("a selector is bound", bound.selector.as_deref().unwrap_or(""), "#7");
        c.eq_str(
            "text is bound",
            bind_step(
                &text_field(StepAction::Type, "{{x}}"),
                &vars(&[("x", VarValue::Text("hi".to_string()))]),
            )
            .unwrap()
            .text
            .as_deref()
            .unwrap_or(""),
            "hi",
        );

        // Expansion.
        c.eq_usize(
            "a plain step expands to itself",
            expand_steps(&[tap("#a")], &MacroVars::new()).unwrap().len(),
            1,
        );
        c.eq_usize(
            "a repeat multiplies its children",
            expand_steps(&[repeat(3.0, vec![tap("#a")])], &MacroVars::new()).unwrap().len(),
            3,
        );
        c.eq_usize(
            "nested repeats multiply",
            expand_steps(
                &[repeat(2.0, vec![repeat(2.0, vec![tap("#a")])])],
                &MacroVars::new(),
            )
            .unwrap()
            .len(),
            4,
        );
        c.eq_str(
            "repeats disappear from the expansion",
            expand_steps(&[repeat(2.0, vec![tap("#a")])], &MacroVars::new()).unwrap()[0]
                .action
                .as_str(),
            "tap",
        );
        let good = good_macro();
        c.eq_str(
            "variables are bound during expansion",
            expand_steps(
                &good,
                &vars(&[
                    ("submit", VarValue::Text("#go".to_string())),
                    ("name", VarValue::Text("Sam".to_string())),
                ]),
            )
            .unwrap()[0]
                .selector
                .as_deref()
                .unwrap_or(""),
            "#go",
        );
        c.eq_str(
            "the fallback is applied during expansion",
            expand_steps(&good, &vars(&[("submit", VarValue::Text("#go".to_string()))])).unwrap()[1]
                .text
                .as_deref()
                .unwrap_or(""),
            "Anonymous",
        );
        c.ok(
            "a zero repeat is rejected",
            expand_steps(&[repeat(0.0, vec![tap("#a")])], &MacroVars::new()).is_err(),
        );
        c.ok(
            "a repeat without children is rejected",
            expand_steps(&[step(StepAction::Repeat)], &MacroVars::new()).is_err(),
        );
        let mut nested = repeat(1.0, vec![tap("#a")]);
        for _ in 0..10 {
            nested = repeat(1.0, vec![nested]);
        }
        c.ok(
            "excessive nesting is rejected",
            expand_steps(&[nested], &MacroVars::new()).is_err(),
        );
        c.ok(
            "an expansion past the cap is rejected",
            expand_steps(&[repeat(1001.0, vec![tap("#a")])], &MacroVars::new()).is_err(),
        );

        // Validation.
        c.eq_str(
            "a good macro has no problems",
            &validate_macro(&good).join(","),
            "",
        );
        c.eq_str("an empty macro is valid but does nothing", &validate_macro(&[]).join(","), "");
        c.eq_usize("a tap without a selector is reported", validate_macro(&[step(StepAction::Tap)]).len(), 1);
        c.eq_usize(
            "a type without text is reported",
            validate_macro(&[MacroStep {
                selector: Some("#a".to_string()),
                ..step(StepAction::Type)
            }])
            .len(),
            1,
        );
        c.eq_usize("a zero wait is reported", validate_macro(&[wait(0.0)]).len(), 1);
        c.ok(
            "a repeat without children is reported",
            !validate_macro(&[MacroStep {
                times: Some(2.0),
                ..step(StepAction::Repeat)
            }])
            .is_empty(),
        );
        c.ok(
            "an empty repeat is reported",
            !validate_macro(&[repeat(2.0, Vec::new())]).is_empty(),
        );
        c.eq_usize(
            "an unknown action is reported",
            validate_macro(&[step(StepAction::Unknown)]).len(),
            1,
        );
        c.ok(
            "a nested problem names its path",
            validate_macro(&[repeat(2.0, vec![step(StepAction::Tap)])])
                .iter()
                .any(|problem| problem.contains("repeat[0]")),
        );

        // Timing.
        c.close(
            "waits add their own duration",
            estimate_duration(&good, 300.0).unwrap(),
            300.0 + 300.0 + 500.0 + 300.0,
            1e-9,
        );
        c.close(
            "a repeat multiplies its child cost",
            estimate_duration(&[repeat(3.0, vec![tap("#a")])], 100.0).unwrap(),
            300.0,
            1e-9,
        );
        c.close("an empty macro takes no time", estimate_duration(&[], 100.0).unwrap(), 0.0, 1e-9);
        c.ok(
            "an invalid wait cannot be timed",
            estimate_duration(&[wait(-1.0)], 300.0).is_err(),
        );
        c.ok(
            "a negative action cost is rejected",
            estimate_duration(&good, -1.0).is_err(),
        );

        // Backoff.
        c.close("the first retry waits the base delay", retry_delay(1.0, 200.0, 30_000.0).unwrap(), 200.0, 1e-9);
        c.close("the second doubles it", retry_delay(2.0, 200.0, 30_000.0).unwrap(), 400.0, 1e-9);
        c.close("a custom base scales", retry_delay(3.0, 100.0, 30_000.0).unwrap(), 400.0, 1e-9);
        c.close("the delay is capped", retry_delay(20.0, 200.0, 30_000.0).unwrap(), 30_000.0, 1e-9);
        c.close("a custom cap applies", retry_delay(5.0, 1000.0, 5000.0).unwrap(), 5000.0, 1e-9);
        c.ok("attempt numbering starts at one", retry_delay(0.0, 200.0, 30_000.0).is_err());
        c.ok("a fractional attempt is rejected", retry_delay(1.5, 200.0, 30_000.0).is_err());
        c.ok("a zero base is rejected", retry_delay(1.0, 0.0, 30_000.0).is_err());
        c.ok("a cap below the base is rejected", retry_delay(1.0, 100.0, 50.0).is_err());

        // Expansion count matches the expanded list.
        c.eq_usize(
            "the step count expands repeats",
            step_count(&[repeat(4.0, vec![tap("#a")])], &MacroVars::new()).unwrap(),
            4,
        );
        c.close(
            "plain steps count one each",
            step_count(&good, &vars(&[("submit", VarValue::Text("#go".to_string()))])).unwrap() as f64,
            4.0,
            1e-9,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::MacroApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
