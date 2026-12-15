//! Ported from `apps/net/cloudSync.ts`.
//!
//! Content-defined chunking with a buzhash rolling window, a manifest of chunk
//! hashes, the delta a remote needs, and a line-based three-way merge.

use std::collections::{BTreeMap, HashSet};

use tsbe_core::feature::Checks;

use crate::bytes::{to_hex, utf8_decode, utf8_encode};
use crate::encryption::sha256;

#[derive(Clone, Debug, PartialEq)]
pub struct Chunk {
    pub index: usize,
    pub offset: usize,
    pub length: usize,
    /// Hex SHA-256.
    pub hash: String,
}

#[derive(Clone, Copy, Debug)]
pub struct ChunkOptions {
    pub window: usize,
    pub min_size: usize,
    pub max_size: usize,
    pub mask: u32,
}

pub const DEFAULTS: ChunkOptions = ChunkOptions {
    window: 48,
    min_size: 1024,
    max_size: 64 * 1024,
    mask: (1 << 18) - 1,
};

/// Buzhash table, generated from a fixed seed so every client agrees on boundaries.
fn table() -> [u32; 256] {
    let mut table = [0u32; 256];
    let mut state: u32 = 0x9e37_79b9;
    for slot in table.iter_mut() {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *slot = state;
    }
    table
}

pub fn chunk_buffer(bytes: &[u8], options: ChunkOptions) -> Result<Vec<Chunk>, String> {
    let ChunkOptions { window, min_size, max_size, mask } = options;
    if window < 2 || min_size < 1 || max_size < min_size {
        return Err("chunk sizes must be ordered and positive".to_string());
    }
    let table = table();
    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < bytes.len() {
        let limit = bytes.len().min(start + max_size);
        let mut end = limit;
        if limit - start > min_size {
            // Seed the rolling hash with the window at the minimum boundary.
            let mut hash = 0u32;
            let mut cursor = (start + min_size).saturating_sub(window);
            for offset in 0..window {
                let byte = bytes.get(cursor + offset).copied().unwrap_or(0) as usize;
                hash = hash.rotate_left(1) ^ table[byte];
            }
            for at in start + min_size..limit {
                let drop = bytes[cursor] as usize;
                let add = bytes[at] as usize;
                hash = hash.rotate_left(1)
                    ^ table[drop].rotate_left((window % 32) as u32)
                    ^ table[add];
                cursor += 1;
                if hash & mask == 0 {
                    end = at + 1;
                    break;
                }
            }
        }
        let slice = &bytes[start..end];
        chunks.push(Chunk {
            index: chunks.len(),
            offset: start,
            length: slice.len(),
            hash: to_hex(&sha256(slice)),
        });
        start = end;
    }
    Ok(chunks)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    pub path: String,
    pub size: usize,
    pub chunks: Vec<Chunk>,
    pub digest: String,
}

pub fn build_manifest(path: &str, bytes: &[u8], options: ChunkOptions) -> Result<Manifest, String> {
    if path.is_empty() {
        return Err("a manifest needs a path".to_string());
    }
    Ok(Manifest {
        path: path.to_string(),
        size: bytes.len(),
        chunks: chunk_buffer(bytes, options)?,
        digest: to_hex(&sha256(bytes)),
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Delta {
    pub upload: Vec<Chunk>,
    pub reused: usize,
    pub unchanged: bool,
    pub upload_bytes: usize,
}

/// Compares a local file against the chunks the remote already stores, by hash.
pub fn delta(local: &Manifest, remote: &HashSet<String>) -> Delta {
    let upload: Vec<Chunk> = local
        .chunks
        .iter()
        .filter(|chunk| !remote.contains(&chunk.hash))
        .cloned()
        .collect();
    Delta {
        reused: local.chunks.len() - upload.len(),
        unchanged: upload.is_empty(),
        upload_bytes: upload.iter().map(|chunk| chunk.length).sum(),
        upload,
    }
}

/// Chunk hashes a remote is missing, deduplicated.
pub fn missing_hashes(local: &Manifest, remote: &HashSet<String>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    for chunk in &local.chunks {
        if remote.contains(&chunk.hash) || !seen.insert(chunk.hash.as_str()) {
            continue;
        }
        out.push(chunk.hash.clone());
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum MergeOutcome {
    Merged(String),
    Conflict { text: String, regions: usize },
}

fn lines_of(text: &str) -> Vec<String> {
    text.split('\n').map(|line| line.to_string()).collect()
}

/// Longest common subsequence of two line arrays, as index pairs.
fn lcs(a: &[String], b: &[String]) -> Result<Vec<(usize, usize)>, String> {
    let rows = a.len() + 1;
    let cols = b.len() + 1;
    if rows * cols > 4_000_000 {
        return Err("the file is too large for a line merge".to_string());
    }
    let mut table = vec![0u32; rows * cols];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            table[i * cols + j] = if a[i] == b[j] {
                table[(i + 1) * cols + j + 1] + 1
            } else {
                table[(i + 1) * cols + j].max(table[i * cols + j + 1])
            };
        }
    }
    let mut pairs = Vec::new();
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            pairs.push((i, j));
            i += 1;
            j += 1;
        } else if table[(i + 1) * cols + j] >= table[i * cols + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    Ok(pairs)
}

fn collect(pairs: &[(usize, usize)], source: &[String], into: &mut BTreeMap<i64, Vec<String>>) {
    let mut previous_base: i64 = -1;
    let mut previous_other: i64 = -1;
    for (i, j) in pairs {
        let start = (previous_other + 1).max(0) as usize;
        let inserted: Vec<String> = source.get(start..*j).map(|slice| slice.to_vec()).unwrap_or_default();
        if !inserted.is_empty() || (*i as i64) - previous_base > 1 {
            into.insert(previous_base + 1, inserted);
        }
        previous_base = *i as i64;
        previous_other = *j as i64;
    }
    let start = (previous_other + 1).max(0) as usize;
    let tail: Vec<String> = source.get(start..).map(|slice| slice.to_vec()).unwrap_or_default();
    if !tail.is_empty() {
        into.insert(previous_base + 1, tail);
    }
}

/// Classic three-way merge at line granularity; both-side edits conflict visibly.
pub fn merge_text(base: &str, mine: &str, theirs: &str) -> Result<MergeOutcome, String> {
    let b = lines_of(base);
    let m = lines_of(mine);
    let t = lines_of(theirs);

    let base_to_mine = lcs(&b, &m)?;
    let base_to_theirs = lcs(&b, &t)?;

    let mut mine_at: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut theirs_at: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    collect(&base_to_mine, &m, &mut mine_at);
    collect(&base_to_theirs, &t, &mut theirs_at);

    let kept_mine: HashSet<usize> = base_to_mine.iter().map(|(i, _)| *i).collect();
    let kept_theirs: HashSet<usize> = base_to_theirs.iter().map(|(i, _)| *i).collect();

    let mut output: Vec<String> = Vec::new();
    let mut conflicts = 0usize;

    for index in 0..=b.len() {
        let key = index as i64;
        let mine_insert = mine_at.get(&key);
        let theirs_insert = theirs_at.get(&key);
        let joined_mine = mine_insert.map(|list| list.join("\n")).unwrap_or_default();
        let joined_theirs = theirs_insert.map(|list| list.join("\n")).unwrap_or_default();
        let same = joined_mine == joined_theirs;
        let mine_present = mine_insert.map(|list| !list.is_empty()).unwrap_or(false);
        let theirs_present = theirs_insert.map(|list| !list.is_empty()).unwrap_or(false);
        if mine_present || theirs_present {
            if same {
                if let Some(list) = mine_insert {
                    output.extend(list.iter().cloned());
                }
            } else if let (Some(mine_list), Some(theirs_list)) = (mine_insert, theirs_insert) {
                conflicts += 1;
                output.push("<<<<<<< mine".to_string());
                output.extend(mine_list.iter().cloned());
                output.push("=======".to_string());
                output.extend(theirs_list.iter().cloned());
                output.push(">>>>>>> theirs".to_string());
            } else if let Some(list) = mine_insert.or(theirs_insert) {
                output.extend(list.iter().cloned());
            }
        }

        if index == b.len() {
            break;
        }
        let base_line = b[index].clone();
        let mine_deleted = !kept_mine.contains(&index) && !mine_at.contains_key(&key);
        let theirs_deleted = !kept_theirs.contains(&index) && !theirs_at.contains_key(&key);
        let mine_changed = !kept_mine.contains(&index);
        let theirs_changed = !kept_theirs.contains(&index);

        if !mine_changed && !theirs_changed {
            output.push(base_line);
        } else if mine_changed && !theirs_changed {
            if mine_deleted {
                continue;
            }
        } else if !mine_changed && theirs_changed {
            if theirs_deleted {
                continue;
            }
        } else if mine_deleted && theirs_deleted {
            continue;
        } else if mine_deleted || theirs_deleted {
            conflicts += 1;
            output.push("<<<<<<< mine".to_string());
            if !mine_deleted {
                output.push(base_line.clone());
            }
            output.push("=======".to_string());
            if !theirs_deleted {
                output.push(base_line.clone());
            }
            output.push(">>>>>>> theirs".to_string());
        } else {
            output.push(base_line);
        }
    }

    let text = output.join("\n");
    if conflicts > 0 {
        Ok(MergeOutcome::Conflict { text, regions: conflicts })
    } else {
        Ok(MergeOutcome::Merged(text))
    }
}

/// Builds a buffer by concatenating the chunks a manifest describes.
pub fn assemble(chunks: &[Chunk], store: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>, String> {
    let total: usize = chunks.iter().map(|chunk| chunk.length).sum();
    let mut out = Vec::with_capacity(total);
    for chunk in chunks {
        let bytes = store
            .get(&chunk.hash)
            .ok_or_else(|| format!("chunk {} is missing from the store", &chunk.hash[..8.min(chunk.hash.len())]))?;
        if bytes.len() != chunk.length {
            return Err(format!(
                "chunk {} has the wrong length",
                &chunk.hash[..8.min(chunk.hash.len())]
            ));
        }
        out.extend_from_slice(bytes);
    }
    Ok(out)
}

/// Mostly-text fixture so the file looks like something a user would sync.
pub fn source(size: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; size];
    let mut state: u32 = 12345;
    for slot in bytes.iter_mut() {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        *slot = 32 + ((state >> 16) % 90) as u8;
    }
    bytes
}

pub const SAMPLE_OPTIONS: ChunkOptions = ChunkOptions {
    window: 48,
    min_size: 256,
    max_size: 4096,
    mask: 1023,
};

pub fn outcome_text(outcome: &MergeOutcome) -> String {
    match outcome {
        MergeOutcome::Merged(text) => text.clone(),
        MergeOutcome::Conflict { text, .. } => text.clone(),
    }
}

pub fn outcome_status(outcome: &MergeOutcome) -> &'static str {
    match outcome {
        MergeOutcome::Merged(_) => "merged",
        MergeOutcome::Conflict { .. } => "conflict",
    }
}

pub struct CloudSyncApp;

impl crate::AppFeature for CloudSyncApp {
    fn id(&self) -> u32 {
        4
    }
    fn key(&self) -> &'static str {
        "cloud-sync"
    }
    fn name(&self) -> &'static str {
        "Cloud Sync"
    }
    fn group(&self) -> &'static str {
        "net"
    }
    fn api(&self) -> &'static [&'static str] {
        &["chunkBuffer", "buildManifest", "delta", "mergeText", "assemble"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["network", "files"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Chunking, diffing and merging are real; the host moves the encrypted chunks."
    }
    fn run(&self, c: &mut Checks) {
        let sample = source(120_000);
        let manifest = build_manifest("notes.txt", &sample, SAMPLE_OPTIONS).unwrap_or(Manifest {
            path: String::new(),
            size: 0,
            chunks: Vec::new(),
            digest: String::new(),
        });
        c.ok("a 120 KiB file splits into many chunks", manifest.chunks.len() > 10);
        c.ok(
            "no chunk exceeds the maximum",
            manifest.chunks.iter().all(|chunk| chunk.length <= 4096),
        );
        let count = manifest.chunks.len();
        c.ok(
            "every chunk but the last meets the minimum",
            manifest
                .chunks
                .iter()
                .enumerate()
                .all(|(index, chunk)| index == 0 || index + 1 == count || chunk.length >= 256),
        );
        c.eq_usize(
            "the chunks cover the file exactly",
            manifest.chunks.iter().map(|chunk| chunk.length).sum(),
            sample.len(),
        );
        let mut contiguous = true;
        for pair in manifest.chunks.windows(2) {
            if pair[1].offset != pair[0].offset + pair[0].length {
                contiguous = false;
            }
        }
        c.ok("chunk offsets are contiguous", contiguous);
        c.eq_usize("the manifest records the size", manifest.size, sample.len());
        c.eq_usize("the file digest is SHA-256", manifest.digest.len(), 64);
        c.eq_usize(
            "an empty file has no chunks",
            chunk_buffer(&[], DEFAULTS).unwrap_or_default().len(),
            0,
        );

        let again = build_manifest("notes.txt", &sample, SAMPLE_OPTIONS).unwrap_or(manifest.clone());
        c.ok(
            "chunking is deterministic",
            again.chunks.iter().map(|c| c.hash.clone()).collect::<Vec<_>>()
                == manifest.chunks.iter().map(|c| c.hash.clone()).collect::<Vec<_>>(),
        );

        let mut edited = Vec::with_capacity(sample.len() + 1);
        edited.extend_from_slice(&sample[..60_000]);
        edited.push(0x21);
        edited.extend_from_slice(&sample[60_000..]);
        let edited_manifest =
            build_manifest("notes.txt", &edited, SAMPLE_OPTIONS).unwrap_or(manifest.clone());
        let remote: HashSet<String> = manifest.chunks.iter().map(|chunk| chunk.hash.clone()).collect();
        let diff = delta(&edited_manifest, &remote);
        c.ok(
            "an inserted byte reuses most chunks",
            diff.reused as f64 > edited_manifest.chunks.len() as f64 * 0.8,
        );
        c.ok(
            "and uploads far fewer than a fixed-offset chunker would",
            diff.upload.len() < manifest.chunks.len() / 2,
        );
        c.ok(
            "the bytes on the wire are a fraction of the file",
            (diff.upload_bytes as f64) < edited.len() as f64 / 3.0,
        );
        c.ok("the file is known to have changed", !diff.unchanged);

        let fixed_shifted = manifest.chunks.iter().filter(|chunk| chunk.offset >= 60_000).count();
        c.ok("fewer chunks move than offsets after the edit", diff.upload.len() < fixed_shifted);

        c.ok("identical content needs no upload", delta(&manifest, &remote).unchanged);
        c.eq_usize("and moves no bytes", delta(&manifest, &remote).upload_bytes, 0);
        c.eq_usize("no hashes are missing", missing_hashes(&manifest, &remote).len(), 0);
        let none = missing_hashes(&manifest, &HashSet::new());
        let unique: HashSet<String> = manifest.chunks.iter().map(|chunk| chunk.hash.clone()).collect();
        c.eq_usize("an empty remote misses every unique chunk", none.len(), unique.len());
        let unique_missing: HashSet<String> = none.iter().cloned().collect();
        c.eq_usize("missing hashes are deduplicated", unique_missing.len(), none.len());
        c.ok(
            "invalid chunk options are rejected",
            chunk_buffer(&sample, ChunkOptions { min_size: 100, max_size: 10, ..DEFAULTS }).is_err(),
        );

        let mut store: BTreeMap<String, Vec<u8>> = BTreeMap::new();
        for chunk in &manifest.chunks {
            store.insert(
                chunk.hash.clone(),
                sample[chunk.offset..chunk.offset + chunk.length].to_vec(),
            );
        }
        let rebuilt = assemble(&manifest.chunks, &store).unwrap_or_default();
        c.eq_str(
            "assembling the chunks rebuilds the file",
            &to_hex(&sha256(&rebuilt)),
            &manifest.digest,
        );
        c.ok("a missing chunk is an error", assemble(&manifest.chunks, &BTreeMap::new()).is_err());

        let base = "alpha\nbravo\ncharlie\ndelta";
        let mine = "ALPHA\nbravo\ncharlie\ndelta";
        let theirs = "alpha\nbravo\ncharlie\nDELTA";
        let merged = merge_text(base, mine, theirs).unwrap_or(MergeOutcome::Merged(String::new()));
        c.eq_str("edits on different lines merge cleanly", outcome_status(&merged), "merged");
        c.eq_str("both edits survive", &outcome_text(&merged), "ALPHA\nbravo\ncharlie\nDELTA");

        let one_side = merge_text(base, base, "alpha\nbravo\nCHARLIE\ndelta")
            .unwrap_or(MergeOutcome::Merged(String::new()));
        c.eq_str("a one-sided change needs no merge", outcome_status(&one_side), "merged");
        c.eq_str("the changed side is kept", &outcome_text(&one_side), "alpha\nbravo\nCHARLIE\ndelta");

        let clash = merge_text(base, "alpha\nMINE\ncharlie\ndelta", "alpha\nTHEIRS\ncharlie\ndelta")
            .unwrap_or(MergeOutcome::Merged(String::new()));
        c.eq_str("the same line changed twice is a conflict", outcome_status(&clash), "conflict");
        c.ok("conflict markers name my side", outcome_text(&clash).contains("<<<<<<< mine"));
        c.ok("and theirs", outcome_text(&clash).contains(">>>>>>> theirs"));
        c.ok(
            "the conflict count is reported",
            matches!(&clash, MergeOutcome::Conflict { regions, .. } if *regions >= 1),
        );

        let insertions = merge_text("a\nb", "x\na\nb", "a\nb\ny")
            .unwrap_or(MergeOutcome::Merged(String::new()));
        c.eq_str("separate insertions merge", outcome_status(&insertions), "merged");
        c.eq_str("both insertions are present", &outcome_text(&insertions), "x\na\nb\ny");

        let deletion = merge_text("a\nb\nc", "a\nc", "a\nb\nc")
            .unwrap_or(MergeOutcome::Merged(String::new()));
        c.eq_str("a deletion is applied", &outcome_text(&deletion), "a\nc");

        let same = merge_text("a\nb", "a\nB", "a\nB").unwrap_or(MergeOutcome::Merged(String::new()));
        c.eq_str("identical changes agree", outcome_status(&same), "merged");

        let unicode = merge_text("привет\nмир", "ПРИВЕТ\nмир", "привет\nмир")
            .unwrap_or(MergeOutcome::Merged(String::new()));
        c.ok(
            "non-ASCII lines merge",
            outcome_status(&unicode) == "merged" && outcome_text(&unicode).contains("ПРИВЕТ"),
        );
        c.eq_str(
            "the byte helpers keep astral characters",
            &utf8_decode(&utf8_encode("🜂 ok")),
            "🜂 ok",
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CloudSyncApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
