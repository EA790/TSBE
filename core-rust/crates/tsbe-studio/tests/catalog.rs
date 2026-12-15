//! The catalog must not lie.
//!
//! Three invariants, each of which has caught a real mistake in this project:
//!
//! 1. There are exactly 350 rows, ids 1..=350 with no gaps or duplicates, and 50
//!    per part.
//! 2. A row marked Implemented names a module that is *not* a placeholder. This
//!    is the important one: it stops a plan from drifting into a claim.
//! 3. The checked-in markdown is byte-identical to `to_markdown()`, so the
//!    document a reviewer reads is generated from the same table the code uses.

use std::collections::BTreeSet;
use std::path::Path;

use tsbe_studio::catalog::{self, Status};

/// A module is a placeholder if its source still contains the scaffolding text
/// the generator wrote. Cheap, but it is exactly the thing being policed.
fn is_placeholder(source_root: &Path, module: &str) -> bool {
    let path = source_root.join(module);
    match std::fs::read_to_string(&path) {
        Ok(text) => text.contains("placeholder until the subsystem lands"),
        // A module that does not exist cannot be implemented.
        Err(_) => true,
    }
}

fn source_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

#[test]
fn has_350_rows_fifty_per_part() {
    let rows = catalog::items();
    assert_eq!(rows.len(), 350, "catalog row count");

    let ids: BTreeSet<u16> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids.len(), 350, "ids must be unique");
    assert_eq!(*ids.iter().next().unwrap(), 1, "ids start at 1");
    assert_eq!(*ids.iter().next_back().unwrap(), 350, "ids end at 350");

    for part in 1..=7u8 {
        let count = rows.iter().filter(|r| r.part == part).count();
        assert_eq!(count, 50, "part {part} should have 50 rows, has {count}");
    }
}

#[test]
fn implemented_rows_point_at_real_code() {
    let root = source_root();
    let rows = catalog::items();
    let mut offenders = Vec::new();

    for row in rows.iter().filter(|r| r.status == Status::Implemented) {
        if row.module.is_empty() {
            offenders.push(format!("{} {}: no module", row.id, row.name));
            continue;
        }
        // CLI rows name a binary, which is real when the file exists.
        let is_binary = row.module == "cli";
        if is_binary {
            if !root.join("bin/tsbe.rs").exists() {
                offenders.push(format!("{} {}: missing bin/tsbe.rs", row.id, row.name));
            }
            continue;
        }
        if is_placeholder(&root, row.module) {
            offenders.push(format!(
                "{} {}: marked implemented but {} is a placeholder",
                row.id, row.name, row.module
            ));
        }
    }

    assert!(
        offenders.is_empty(),
        "implemented rows without real code:\n  {}",
        offenders.join("\n  ")
    );
}

#[test]
fn scaffolded_rows_still_have_a_module() {
    let root = source_root();
    for row in catalog::items().iter().filter(|r| r.status == Status::Scaffolded) {
        if row.module == "cli" {
            continue;
        }
        assert!(
            root.join(row.module).exists(),
            "{} {}: scaffolded but {} does not exist",
            row.id,
            row.name,
            row.module
        );
    }
}

#[test]
fn designed_rows_have_no_module() {
    for row in catalog::items().iter().filter(|r| r.status == Status::Designed) {
        assert!(
            row.module.is_empty(),
            "{} {}: designed rows must not name a module, has {}",
            row.id,
            row.name,
            row.module
        );
    }
}

#[test]
fn markdown_matches_the_table() {
    let expected = catalog::to_markdown();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../../../_agent_docs/FEATURE_CATALOG.md")
        .to_path_buf();
    match std::fs::read_to_string(&path) {
        Ok(actual) => {
            if actual != expected {
                // Show the first differing line: a whole-file diff is unreadable
                // in a test log, and the fix is always "regenerate".
                let diff = actual
                    .lines()
                    .zip(expected.lines())
                    .enumerate()
                    .find(|(_, (a, b))| a != b)
                    .map(|(i, (a, b))| format!("line {}:\n  doc: {a}\n  code: {b}", i + 1));
                panic!(
                    "FEATURE_CATALOG.md is stale; run `tsbe catalog --md > _agent_docs/FEATURE_CATALOG.md`\n{}",
                    diff.unwrap_or_else(|| "files differ in length".into())
                );
            }
        }
        Err(_) => panic!(
            "FEATURE_CATALOG.md is missing at {}",
            path.display()
        ),
    }
}
