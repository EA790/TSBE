//! Runs the ported app features and prints one JSON array, the same schema
//! `run-apps.ts` consumed. A key filter is accepted for debugging a single port.

use tsbe_apps::{features, reports_json, run_feature};

fn main() {
    let wanted: Vec<String> = std::env::args().skip(1).collect();
    let reports: Vec<_> = features()
        .iter()
        .filter(|feature| wanted.is_empty() || wanted.iter().any(|key| key == feature.key()))
        .map(|feature| run_feature(feature.as_ref()))
        .collect();
    println!("{}", reports_json(&reports));
}
