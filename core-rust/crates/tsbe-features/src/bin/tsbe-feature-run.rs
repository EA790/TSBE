//! CLI entry: runs the ported features and prints their reports as JSON.
//!
//! Used by `games/run-features.ts`, which owns the catalog-wide gate. Keeping the
//! execution here means the TypeScript runner does not need a Rust binding and a
//! missing build.sh step cannot silently skip features — it exits non-zero.

use tsbe_core::feature::run_feature;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let keys: Vec<&str> = args
        .iter()
        .filter(|arg| !arg.starts_with("--"))
        .map(String::as_str)
        .collect();

    let reports: Vec<_> = tsbe_features::features()
        .iter()
        .filter(|feature| keys.is_empty() || keys.contains(&feature.key()))
        .map(|feature| run_feature(feature.as_ref()))
        .collect();

    println!("{}", tsbe_core::feature::reports_json(&reports));
    if reports.iter().any(|report| !report.ok()) {
        std::process::exit(1);
    }
}
