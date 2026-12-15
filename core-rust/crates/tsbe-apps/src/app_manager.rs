//! Ported from `apps/system/appManager.ts`.
//!
//! Package-manager bookkeeping: SemVer precedence that treats a prerelease as
//! older than its release, dependency validation, permission diffs between
//! versions, and an uninstall plan ordered so nothing is removed while a
//! dependent still needs it.

use std::collections::{BTreeMap, BTreeSet};
use tsbe_core::feature::Checks;

#[derive(Clone, Debug)]
pub struct AppInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub size_bytes: f64,
    pub permissions: Vec<String>,
    pub dependencies: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Version {
    core: Vec<u64>,
    prerelease: Vec<String>,
}

fn is_numeric(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn parse_version(version: &str) -> Result<Version, String> {
    let trimmed = version.trim();
    let no_v = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
        .unwrap_or(trimmed);
    let clean = no_v.split('+').next().unwrap_or("");
    let (core_text, pre_text) = match clean.find('-') {
        Some(index) => (&clean[..index], &clean[index + 1..]),
        None => (clean, ""),
    };
    let mut core = Vec::new();
    for part in core_text.split('.') {
        if !is_numeric(part) {
            return Err(format!("not a version: {version}"));
        }
        core.push(part.parse::<u64>().map_err(|_| format!("not a version: {version}"))?);
    }
    Ok(Version {
        core,
        prerelease: if pre_text.is_empty() {
            Vec::new()
        } else {
            pre_text.split('.').map(|part| part.to_string()).collect()
        },
    })
}

fn compare_identifiers(a: &str, b: &str) -> i32 {
    let a_numeric = is_numeric(a);
    let b_numeric = is_numeric(b);
    // Numeric identifiers always sort below alphanumeric ones in SemVer.
    if a_numeric && !b_numeric {
        return -1;
    }
    if !a_numeric && b_numeric {
        return 1;
    }
    if a_numeric && b_numeric {
        let left: i64 = a.parse().unwrap_or(0);
        let right: i64 = b.parse().unwrap_or(0);
        return (left - right).signum() as i32;
    }
    match a.cmp(b) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Greater => 1,
        std::cmp::Ordering::Equal => 0,
    }
}

/// SemVer precedence: -1 when `a` is older, 1 when newer, 0 when equal.
pub fn compare_versions(a: &str, b: &str) -> Result<i32, String> {
    let left = parse_version(a)?;
    let right = parse_version(b)?;
    let length = left.core.len().max(right.core.len());
    for i in 0..length {
        let diff = *left.core.get(i).unwrap_or(&0) as i64 - *right.core.get(i).unwrap_or(&0) as i64;
        if diff != 0 {
            return Ok(diff.signum() as i32);
        }
    }
    // A release outranks any prerelease of the same core.
    if left.prerelease.is_empty() && !right.prerelease.is_empty() {
        return Ok(1);
    }
    if right.prerelease.is_empty() && !left.prerelease.is_empty() {
        return Ok(-1);
    }
    let count = left.prerelease.len().min(right.prerelease.len());
    for i in 0..count {
        let diff = compare_identifiers(&left.prerelease[i], &right.prerelease[i]);
        if diff != 0 {
            return Ok(diff);
        }
    }
    Ok((left.prerelease.len() as i64 - right.prerelease.len() as i64).signum() as i32)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PackageLine {
    pub id: String,
    pub version: String,
    pub size_bytes: f64,
}

/// Parses `com.example.app 1.2.3 1048576`, as `pm list packages -f` prints.
pub fn parse_package_line(line: &str) -> Result<PackageLine, String> {
    let parts: Vec<&str> = line.split_whitespace().filter(|part| !part.is_empty()).collect();
    if parts.len() < 2 {
        return Err(format!("a package line needs an id and a version: {line}"));
    }
    let size_text = parts.get(2).copied().unwrap_or("0");
    if !is_numeric(size_text) {
        return Err(format!("a package size must be a whole number: {size_text}"));
    }
    // Validate the version early so a bad line fails here, not during a sort.
    parse_version(parts[1])?;
    Ok(PackageLine {
        id: parts[0].to_string(),
        version: parts[1].to_string(),
        size_bytes: size_text.parse::<f64>().unwrap_or(0.0),
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct PermissionDiff {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// What an update asks for that the old build did not, and what it drops.
pub fn permission_diff(old_permissions: &[String], new_permissions: &[String]) -> PermissionDiff {
    let before: BTreeSet<&String> = old_permissions.iter().collect();
    let after: BTreeSet<&String> = new_permissions.iter().collect();
    let inserted: BTreeSet<&String> = after.difference(&before).copied().collect();
    let removed: BTreeSet<&String> = before.difference(&after).copied().collect();
    PermissionDiff {
        added: inserted.into_iter().cloned().collect(),
        removed: removed.into_iter().cloned().collect(),
    }
}

pub fn total_size(apps: &[AppInfo]) -> f64 {
    apps.iter().map(|app| app.size_bytes).sum()
}

/// The apps that use the most storage, largest first, with a stable tie-break.
pub fn largest_apps(apps: &[AppInfo], limit: i64) -> Result<Vec<AppInfo>, String> {
    if limit < 0 {
        return Err("a limit cannot be negative".to_string());
    }
    let mut sorted = apps.to_vec();
    sorted.sort_by(|a, b| {
        b.size_bytes
            .partial_cmp(&a.size_bytes)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    sorted.truncate(limit as usize);
    Ok(sorted)
}

/// Apps whose installed version is behind the provider's latest.
pub fn outdated(apps: &[AppInfo], latest: &BTreeMap<String, String>) -> Vec<AppInfo> {
    apps.iter()
        .filter(|app| match latest.get(&app.id) {
            Some(newest) => compare_versions(&app.version, newest).map(|order| order < 0).unwrap_or(false),
            None => false,
        })
        .cloned()
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct MissingDependency {
    pub app: String,
    pub dependency: String,
}

/// Dependency entries that name an app which is not installed.
pub fn missing_dependencies(apps: &[AppInfo]) -> Vec<MissingDependency> {
    let installed: BTreeSet<&String> = apps.iter().map(|app| &app.id).collect();
    let mut missing = Vec::new();
    for app in apps {
        for dependency in &app.dependencies {
            if !installed.contains(dependency) {
                missing.push(MissingDependency {
                    app: app.id.clone(),
                    dependency: dependency.clone(),
                });
            }
        }
    }
    missing
}

/// Orders a removal so every app is uninstalled before anything it depends on.
/// Removing a target therefore pulls in its dependents.
pub fn plan_uninstall(apps: &[AppInfo], targets: &[String]) -> Result<Vec<String>, String> {
    let by_id: BTreeMap<&String, &AppInfo> = apps.iter().map(|app| (&app.id, app)).collect();
    for target in targets {
        if !by_id.contains_key(target) {
            return Err(format!("not installed: {target}"));
        }
    }

    // Close over dependents: if X is removed and Y depends on X, Y must go too.
    let mut removal: BTreeSet<String> = targets.iter().cloned().collect();
    let mut changed = true;
    while changed {
        changed = false;
        for app in apps {
            if removal.contains(&app.id) {
                continue;
            }
            if app.dependencies.iter().any(|dependency| removal.contains(dependency)) {
                removal.insert(app.id.clone());
                changed = true;
            }
        }
    }

    // Edge app -> dependency: a node with no dependents inside the closure runs
    // first. Kahn's algorithm also detects a dependency cycle.
    let mut indegree: BTreeMap<String, usize> =
        removal.iter().map(|id| (id.clone(), 0usize)).collect();
    for id in &removal {
        if let Some(app) = by_id.get(id) {
            for dependency in &app.dependencies {
                if removal.contains(dependency) {
                    *indegree.entry(dependency.clone()).or_insert(0) += 1;
                }
            }
        }
    }

    let mut ready: Vec<String> = removal
        .iter()
        .filter(|id| indegree.get(*id).copied().unwrap_or(0) == 0)
        .cloned()
        .collect();
    ready.sort();
    let mut order = Vec::new();
    while !ready.is_empty() {
        let id = ready.remove(0);
        order.push(id.clone());
        if let Some(app) = by_id.get(&id) {
            for dependency in &app.dependencies {
                if !removal.contains(dependency) {
                    continue;
                }
                let next = indegree.get(dependency).copied().unwrap_or(0) - 1;
                indegree.insert(dependency.clone(), next);
                if next == 0 {
                    ready.push(dependency.clone());
                    ready.sort();
                }
            }
        }
    }
    if order.len() != removal.len() {
        return Err("a dependency cycle prevents a clean uninstall".to_string());
    }
    Ok(order)
}

fn app(id: &str, version: &str, size: f64, permissions: &[&str], dependencies: &[&str]) -> AppInfo {
    AppInfo {
        id: id.to_string(),
        name: id.to_string(),
        version: version.to_string(),
        size_bytes: size,
        permissions: permissions.iter().map(|value| value.to_string()).collect(),
        dependencies: dependencies.iter().map(|value| value.to_string()).collect(),
    }
}

fn ids(apps: &[AppInfo]) -> String {
    apps.iter()
        .map(|app| app.id.as_str())
        .collect::<Vec<_>>()
        .join(",")
}

fn strings(values: &[String]) -> String {
    values.join(",")
}

pub struct AppManagerApp;

impl crate::AppFeature for AppManagerApp {
    fn id(&self) -> u32 {
        41
    }
    fn key(&self) -> &'static str {
        "app-manager"
    }
    fn name(&self) -> &'static str {
        "App Manager"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "compareVersions",
            "parsePackageLine",
            "permissionDiff",
            "totalSize",
            "largestApps",
            "outdated",
            "missingDependencies",
            "planUninstall",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system", "files"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Version and dependency logic are real; the host enumerates installed packages."
    }
    fn run(&self, c: &mut Checks) {
        let cmp = |label: &str, c: &mut Checks, a: &str, b: &str, want: &str| {
            let actual = compare_versions(a, b).map(|order| order.to_string()).unwrap_or_else(|_| "error".to_string());
            c.eq_str(label, &actual, want);
        };
        cmp("a patch bump is newer", c, "1.2.3", "1.2.4", "-1");
        cmp("ten is greater than nine, not lexicographic", c, "1.10.0", "1.9.0", "1");
        cmp("a missing segment counts as zero", c, "2.0", "2.0.0", "0");
        cmp("a leading v is ignored", c, "v1.0.0", "1.0.0", "0");
        cmp("build metadata is ignored", c, "1.0.0+build.5", "1.0.0+build.6", "0");
        cmp("a prerelease is older than its release", c, "1.0.0-alpha", "1.0.0", "-1");
        cmp("prerelease identifiers are compared in order", c, "1.0.0-alpha.1", "1.0.0-alpha.2", "-1");
        cmp("a shorter prerelease is older", c, "1.0.0-alpha", "1.0.0-alpha.1", "-1");
        cmp("numeric prerelease identifiers compare numerically", c, "1.0.0-rc.10", "1.0.0-rc.9", "1");
        cmp("alphabetic identifiers compare by text", c, "1.0.0-beta", "1.0.0-alpha", "1");
        cmp("numeric identifiers rank below alphabetic ones", c, "1.0.0-1", "1.0.0-alpha", "-1");
        cmp("identical versions compare equal", c, "1.0.0", "1.0.0", "0");
        c.ok("a non-numeric version is rejected", compare_versions("banana", "1.0.0").is_err());

        let parsed = parse_package_line("com.example.app 1.2.3 1048576").unwrap();
        c.eq_str("the package id is read", &parsed.id, "com.example.app");
        c.eq_str("the version is read", &parsed.version, "1.2.3");
        c.close("the size is read", parsed.size_bytes, 1048576.0, 1e-9);
        c.close(
            "a missing size is zero",
            parse_package_line("com.x 1.0").unwrap().size_bytes,
            0.0,
            1e-9,
        );
        c.ok("a line without a version is rejected", parse_package_line("com.x").is_err());
        c.ok(
            "a non-numeric size is rejected",
            parse_package_line("com.x 1.0 not-a-number").is_err(),
        );

        let diff = permission_diff(
            &["storage".to_string(), "camera".to_string()],
            &["storage".to_string(), "microphone".to_string()],
        );
        c.eq_str("a new permission is reported", &strings(&diff.added), "microphone");
        c.eq_str("a dropped permission is reported", &strings(&diff.removed), "camera");
        c.eq_str(
            "identical permissions have no diff",
            &strings(&permission_diff(&["a".to_string()], &["a".to_string()]).added),
            "",
        );
        c.eq_str(
            "added permissions are sorted",
            &strings(&permission_diff(&[], &["b".to_string(), "a".to_string()]).added),
            "a,b",
        );

        let apps = vec![
            app("core", "1.0.0", 1000.0, &["storage"], &[]),
            app("lib", "2.1.0", 2000.0, &["storage"], &["core"]),
            app("tool", "3.0.0", 3000.0, &["camera", "storage"], &["lib"]),
            app("game", "1.4.2", 9000.0, &["storage"], &["lib"]),
        ];
        c.close("sizes are summed", total_size(&apps), 15_000.0, 1e-9);
        c.close("no apps is zero bytes", total_size(&[]), 0.0, 1e-9);
        c.eq_str(
            "the largest apps come first",
            &ids(&largest_apps(&apps, 2).unwrap()),
            "game,tool",
        );
        c.ok("a zero limit returns nothing", largest_apps(&apps, 0).unwrap().is_empty());
        c.ok("a negative limit is rejected", largest_apps(&apps, -1).is_err());

        let mut latest = BTreeMap::new();
        latest.insert("tool".to_string(), "3.1.0".to_string());
        latest.insert("game".to_string(), "1.4.2".to_string());
        latest.insert("core".to_string(), "0.9.0".to_string());
        c.eq_str(
            "only genuinely older apps are outdated",
            &ids(&outdated(&apps, &latest)),
            "tool",
        );
        c.eq_usize(
            "no provider data means nothing to report",
            outdated(&apps, &BTreeMap::new()).len(),
            0,
        );

        let mut broken = apps.clone();
        broken.push(app("orphan", "1.0.0", 1.0, &[], &["ghost"]));
        let missing = missing_dependencies(&broken);
        let missing_text = missing
            .iter()
            .map(|item| format!("{}/{}", item.app, item.dependency))
            .collect::<Vec<_>>()
            .join(",");
        c.eq_str(
            "an uninstalled dependency is reported",
            &missing_text,
            "orphan/ghost",
        );
        c.ok(
            "a complete install has no missing dependencies",
            missing_dependencies(&apps).is_empty(),
        );

        let plan = |targets: &[&str]| -> String {
            plan_uninstall(&apps, &targets.iter().map(|value| value.to_string()).collect::<Vec<_>>())
                .map(|order| order.join(","))
                .unwrap_or_else(|_| "error".to_string())
        };
        c.eq_str(
            "dependents are removed before what they need",
            &plan(&["core"]),
            "game,tool,lib,core",
        );
        c.eq_str("a leaf target pulls in nothing", &plan(&["tool"]), "tool");
        c.eq_str(
            "a library target pulls in every dependent",
            &plan(&["lib"]),
            "game,tool,lib",
        );
        c.eq_str("no targets means no work", &plan(&[]), "");
        c.ok("an unknown target is rejected", plan_uninstall(&apps, &["ghost".to_string()]).is_err());

        let cyclic = vec![
            app("a", "1.0.0", 1.0, &[], &["b"]),
            app("b", "1.0.0", 1.0, &[], &["a"]),
        ];
        c.ok(
            "a dependency cycle is refused",
            plan_uninstall(&cyclic, &["a".to_string()]).is_err(),
        );
        c.close(
            "byte totals convert to KiB",
            total_size(&apps) / 1024.0,
            14.6484,
            1e-4,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::AppManagerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
