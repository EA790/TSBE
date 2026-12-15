//! Ported from `apps/files/backup.ts`.
//!
//! A backup is only useful if the *restore* is tested, so this feature models
//! three things and nothing else: what changed since last time, which snapshots
//! to keep, and whether a restore would actually produce the original bytes.
//!
//! Change detection is content-hash based, not timestamp based.

use crate::bytes::crc32;
use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct FileRecord {
    pub path: String,
    pub size: usize,
    pub hash: String,
    pub modified: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub id: String,
    pub created_at: i64,
    pub files: Vec<FileRecord>,
}

/// Fast, deterministic content hash: CRC-32 over the bytes plus the length.
pub fn hash_content(bytes: &[u8]) -> String {
    format!("{:08x}-{:x}", crc32(bytes, 0), bytes.len())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChangePlan {
    pub added: Vec<FileRecord>,
    pub updated: Vec<FileRecord>,
    pub unchanged: Vec<FileRecord>,
    pub removed: Vec<String>,
}

/// What an incremental backup needs to transfer, given the previous snapshot.
pub fn plan_incremental(
    previous: Option<&Snapshot>,
    current: &[FileRecord],
) -> Result<ChangePlan, String> {
    let mut plan = ChangePlan::default();
    let mut seen_paths: Vec<&str> = Vec::new();
    for file in current {
        if seen_paths.contains(&file.path.as_str()) {
            return Err(format!("duplicate path {}", file.path));
        }
        seen_paths.push(&file.path);
    }
    let previous = match previous {
        None => {
            plan.added = current.to_vec();
            return Ok(plan);
        }
        Some(snapshot) => snapshot,
    };

    let mut seen: Vec<&str> = Vec::new();
    for file in current {
        seen.push(&file.path);
        match previous.files.iter().find(|old| old.path == file.path) {
            None => plan.added.push(file.clone()),
            Some(old) if old.hash != file.hash => plan.updated.push(file.clone()),
            Some(_) => plan.unchanged.push(file.clone()),
        }
    }
    for file in &previous.files {
        if !seen.contains(&file.path.as_str()) {
            plan.removed.push(file.path.clone());
        }
    }

    plan.added.sort_by(|a, b| a.path.cmp(&b.path));
    plan.updated.sort_by(|a, b| a.path.cmp(&b.path));
    plan.removed.sort();
    Ok(plan)
}

#[derive(Clone, Debug, PartialEq)]
pub struct RetentionPolicy {
    /// Keep the newest snapshot of each of the last N days.
    pub daily: i64,
    /// Keep the newest snapshot of each of the last N ISO weeks.
    pub weekly: i64,
    /// Keep the newest snapshot of each of the last N months.
    pub monthly: i64,
}

pub const DEFAULT_RETENTION: RetentionPolicy = RetentionPolicy {
    daily: 7,
    weekly: 4,
    monthly: 6,
};

fn day_key(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}-{d:02}")
}

fn week_key(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    let weekday = weekday_of(y, m, d); // 0 = Sunday
    day_key(ms - ((weekday + 6) % 7) * 86_400_000)
}

fn month_key(ms: i64) -> String {
    let (y, m, _) = civil_from_days(ms.div_euclid(86_400_000));
    format!("{y:04}-{m:02}")
}

/// Chooses which snapshots to keep. The newest snapshot is always kept even if
/// the policy is empty — deleting everything because a setting was zero would be
/// a data-loss bug, not a policy.
pub fn select_retention(
    snapshots: &[Snapshot],
    policy: &RetentionPolicy,
) -> (Vec<String>, Vec<String>) {
    let mut ordered: Vec<&Snapshot> = snapshots.iter().collect();
    ordered.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    if ordered.is_empty() {
        return (Vec::new(), Vec::new());
    }

    let mut keep: Vec<String> = vec![ordered[0].id.clone()];

    take_buckets(&ordered, policy.daily, day_key, &mut keep);
    take_buckets(&ordered, policy.weekly, week_key, &mut keep);
    take_buckets(&ordered, policy.monthly, month_key, &mut keep);

    let kept: Vec<String> = ordered
        .iter()
        .filter(|s| keep.contains(&s.id))
        .map(|s| s.id.clone())
        .collect();
    let deleted: Vec<String> = ordered
        .iter()
        .filter(|s| !keep.contains(&s.id))
        .map(|s| s.id.clone())
        .collect();
    (kept, deleted)
}

fn take_buckets(ordered: &[&Snapshot], limit: i64, key: fn(i64) -> String, keep: &mut Vec<String>) {
    let limit = limit.max(0);
    let mut buckets: Vec<String> = Vec::new();
    for snapshot in ordered {
        if buckets.len() as i64 >= limit {
            break;
        }
        let bucket = key(snapshot.created_at);
        if buckets.contains(&bucket) {
            continue;
        }
        buckets.push(bucket);
        if !keep.contains(&snapshot.id) {
            keep.push(snapshot.id.clone());
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RestoreCheck {
    pub ok: bool,
    pub missing: Vec<String>,
    pub corrupt: Vec<String>,
}

/// Verifies a restore against the snapshot manifest before trusting it.
pub fn verify_restore(snapshot: &Snapshot, restored: &[FileRecord]) -> RestoreCheck {
    let mut missing = Vec::new();
    let mut corrupt = Vec::new();
    for file in &snapshot.files {
        let got = restored.iter().find(|candidate| candidate.path == file.path);
        match got {
            None => missing.push(file.path.clone()),
            Some(got) if got.hash != file.hash || got.size != file.size => {
                corrupt.push(file.path.clone())
            }
            Some(_) => {}
        }
    }
    RestoreCheck {
        ok: missing.is_empty() && corrupt.is_empty(),
        missing,
        corrupt,
    }
}

fn file(path: &str, content: &str, modified: i64) -> FileRecord {
    let bytes: Vec<u8> = content.chars().map(|ch| ch as u32 as u8).collect();
    FileRecord {
        path: path.to_string(),
        size: bytes.len(),
        hash: hash_content(&bytes),
        modified,
    }
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn weekday_of(y: i64, m: i64, d: i64) -> i64 {
    ((days_from_civil(y, m, d) + 4) % 7 + 7) % 7
}

fn utc_ms(y: i64, month: i64, d: i64, h: i64, min: i64, s: i64) -> i64 {
    let mm = month - 1;
    let y = y + mm.div_euclid(12);
    let m = mm.rem_euclid(12) + 1;
    days_from_civil(y, m, d) * 86_400_000 + h * 3_600_000 + min * 60_000 + s * 1000
}

pub struct BackupApp;

impl crate::AppFeature for BackupApp {
    fn id(&self) -> u32 {
        7
    }
    fn key(&self) -> &'static str {
        "backup"
    }
    fn name(&self) -> &'static str {
        "Backup"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["planIncremental", "selectRetention", "verifyRestore", "hashContent"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Computes the plan; the host performs the copy and the upload."
    }
    fn run(&self, c: &mut Checks) {
        let three = [1u8, 2, 3];
        c.eq_str(
            "hashing is stable",
            &hash_content(&three),
            &hash_content(&three),
        );
        c.ok(
            "a changed byte changes the hash",
            hash_content(&three) != hash_content(&[1, 2, 4]),
        );
        c.ok(
            "trailing bytes are included",
            hash_content(&[1, 2, 3, 0]) != hash_content(&three),
        );

        let doc_a = file("docs/a.txt", "alpha", 1000);
        let doc_b = file("docs/b.txt", "beta", 1000);
        let photo = file("photos/c.jpg", "gamma", 1000);

        let first = plan_incremental(None, &[doc_a.clone(), doc_b.clone(), photo.clone()])
            .unwrap_or_default();
        c.eq_usize("a first backup adds everything", first.added.len(), 3);
        c.eq_usize("nothing is an update on a first run", first.updated.len(), 0);

        let snapshot = Snapshot {
            id: "s1".to_string(),
            created_at: 1000,
            files: vec![doc_a.clone(), doc_b.clone(), photo.clone()],
        };
        let b_changed = file("docs/b.txt", "beta revised", 2000);
        let second =
            plan_incremental(Some(&snapshot), &[doc_a.clone(), b_changed.clone()]).unwrap();
        c.eq_str(
            "unchanged set has no additions",
            &paths(&second.added),
            "",
        );
        c.eq_str(
            "a changed hash is an update",
            &paths(&second.updated),
            "docs/b.txt",
        );
        c.eq_str(
            "an identical hash is skipped",
            &paths(&second.unchanged),
            "docs/a.txt",
        );
        c.eq_str(
            "a missing path is a deletion",
            &second.removed.join(","),
            "photos/c.jpg",
        );

        // A touched but identical file is not re-uploaded.
        let mut touched = doc_a.clone();
        touched.modified = 9999;
        c.eq_usize(
            "timestamps alone do not cause an upload",
            plan_incremental(Some(&snapshot), &[touched]).unwrap().unchanged.len(),
            1,
        );

        // Retention: newest stays even with an empty policy.
        let day = 86_400_000i64;
        let snaps: Vec<Snapshot> = (0..10)
            .map(|i| Snapshot {
                id: format!("d{i}"),
                created_at: utc_ms(2026, 1, 1, 0, 0, 0) + i * day,
                files: Vec::new(),
            })
            .collect();
        let (keep, deleted) = select_retention(
            &snaps,
            &RetentionPolicy {
                daily: 3,
                weekly: 0,
                monthly: 0,
            },
        );
        c.eq_usize("the daily window is respected", keep.len(), 3);
        c.ok("the newest snapshot is kept", keep.iter().any(|id| id == "d9"));
        c.ok(
            "old snapshots beyond the window are pruned",
            deleted.iter().any(|id| id == "d0"),
        );
        let (empty_keep, _) = select_retention(
            &snaps,
            &RetentionPolicy {
                daily: 0,
                weekly: 0,
                monthly: 0,
            },
        );
        c.eq_str("an empty policy keeps the newest only", &empty_keep.join(","), "d9");

        let (none_keep, none_delete) = select_retention(&[], &DEFAULT_RETENTION);
        c.eq_str(
            "no snapshots, no decisions",
            &format!("keep={} delete={}", none_keep.join(","), none_delete.join(",")),
            "keep= delete=",
        );

        // Monthly buckets collapse many days into one kept snapshot.
        let months = vec![
            Snapshot {
                id: "jan".to_string(),
                created_at: utc_ms(2026, 1, 15, 0, 0, 0),
                files: Vec::new(),
            },
            Snapshot {
                id: "feb".to_string(),
                created_at: utc_ms(2026, 2, 15, 0, 0, 0),
                files: Vec::new(),
            },
            Snapshot {
                id: "mar".to_string(),
                created_at: utc_ms(2026, 3, 15, 0, 0, 0),
                files: Vec::new(),
            },
        ];
        let (monthly_keep, _) = select_retention(
            &months,
            &RetentionPolicy {
                daily: 0,
                weekly: 0,
                monthly: 2,
            },
        );
        c.eq_usize(
            "one snapshot per month bucket is kept",
            monthly_keep.len(),
            2,
        );

        // Restore verification.
        let intact = verify_restore(&snapshot, &[doc_a.clone(), doc_b.clone(), photo.clone()]);
        c.ok("an identical restore verifies", intact.ok);
        let missing = verify_restore(&snapshot, &[doc_a.clone(), doc_b.clone()]);
        c.ok("a missing file fails verification", !missing.ok);
        c.eq_str("the missing path is named", &missing.missing.join(","), "photos/c.jpg");
        let corrupt = verify_restore(&snapshot, &[doc_a.clone(), b_changed, photo]);
        c.eq_str(
            "a changed file is reported as corrupt",
            &corrupt.corrupt.join(","),
            "docs/b.txt",
        );

        c.ok(
            "duplicate paths are rejected",
            plan_incremental(None, &[doc_a.clone(), doc_a.clone()]).is_err(),
        );
        c.close("sizes are recorded", doc_a.size as f64, 5.0, 1e-9);
    }
}

fn paths(files: &[FileRecord]) -> String {
    files
        .iter()
        .map(|f| f.path.as_str())
        .collect::<Vec<&str>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::BackupApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
