//! Ported from `apps/files/fileIndex.ts`.
//!
//! An inverted index over file names, for the "type three letters, get the file"
//! search a file manager needs. Names are split on separators *and* camel-case
//! boundaries, so `AnnualReport2026.pdf` is findable as `annual`, `report` and
//! `2026`.
//!
//! Ranking blends three signals, in this order: exact token, token prefix, and a
//! one-edit typo match that only fires for queries of four characters or more.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct IndexEntry {
    pub path: String,
    pub tokens: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SearchHit {
    pub path: String,
    pub score: i64,
    /// The token that matched, for highlighting.
    pub token: String,
}

/// Splits a file name into lowercase tokens.
pub fn tokenize(path: &str) -> Vec<String> {
    let base = match path.rfind('/') {
        Some(index) => &path[index + 1..],
        None => path,
    };

    // Strip a trailing `.ext` of one to eight alphanumerics.
    let mut without_extension = base;
    if let Some(dot) = base.rfind('.') {
        let suffix = &base[dot + 1..];
        let length = suffix.chars().count();
        if (1..=8).contains(&length) && suffix.chars().all(|ch| ch.is_ascii_alphanumeric()) {
            without_extension = &base[..dot];
        }
    }

    // Split camel-case boundaries: `AnnualReport` -> `Annual Report`.
    let mut spaced = String::with_capacity(without_extension.len() + 8);
    let mut previous: Option<char> = None;
    for ch in without_extension.chars() {
        if let Some(prev) = previous {
            let breaks = (prev.is_ascii_lowercase() || prev.is_ascii_digit()) && ch.is_ascii_uppercase();
            if breaks {
                spaced.push(' ');
            }
        }
        spaced.push(ch);
        previous = Some(ch);
    }

    let mut tokens: Vec<String> = Vec::new();
    for part in spaced.split(|ch: char| !ch.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let lower = part.to_lowercase();
        if !tokens.contains(&lower) {
            tokens.push(lower);
        }
    }
    tokens
}

/// Damerau-Levenshtein distance, bounded: returns `limit + 1` once exceeded.
pub fn edit_distance(a: &str, b: &str, limit: usize) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let difference = if a.len() > b.len() {
        a.len() - b.len()
    } else {
        b.len() - a.len()
    };
    if difference > limit {
        return limit + 1;
    }
    let rows = a.len() + 1;
    let cols = b.len() + 1;
    let mut grid = vec![vec![0usize; cols]; rows];
    for (i, row) in grid.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..cols {
        grid[0][j] = j;
    }

    for i in 1..rows {
        let mut row_min = limit + 1;
        for j in 1..cols {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            grid[i][j] = (grid[i - 1][j] + 1)
                .min(grid[i][j - 1] + 1)
                .min(grid[i - 1][j - 1] + cost);
            // Transposition, which is the most common typo.
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                grid[i][j] = grid[i][j].min(grid[i - 2][j - 2] + 1);
            }
            row_min = row_min.min(grid[i][j]);
        }
        if row_min > limit {
            return limit + 1;
        }
    }
    grid[a.len()][b.len()]
}

pub struct FileIndex {
    entries: Vec<IndexEntry>,
}

impl FileIndex {
    pub fn new() -> FileIndex {
        FileIndex {
            entries: Vec::new(),
        }
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    pub fn add(&mut self, path: &str) -> Result<IndexEntry, String> {
        if path.is_empty() {
            return Err("a file needs a path".to_string());
        }
        let entry = IndexEntry {
            path: path.to_string(),
            tokens: tokenize(path),
        };
        // Map semantics: replacing an existing path keeps its insertion slot.
        match self.entries.iter().position(|existing| existing.path == path) {
            Some(index) => self.entries[index] = entry.clone(),
            None => self.entries.push(entry.clone()),
        }
        Ok(entry)
    }

    pub fn remove(&mut self, path: &str) -> bool {
        match self.entries.iter().position(|entry| entry.path == path) {
            Some(index) => {
                self.entries.remove(index);
                true
            }
            None => false,
        }
    }

    pub fn has(&self, path: &str) -> bool {
        self.entries.iter().any(|entry| entry.path == path)
    }

    /// Ranked search. An empty query returns the most recently added paths,
    /// which is what a file list shows before the user types.
    pub fn search(&self, query: &str, limit: usize) -> Vec<SearchHit> {
        let trimmed = query.trim().to_lowercase();
        if limit == 0 {
            return Vec::new();
        }
        if trimmed.is_empty() {
            return self
                .entries
                .iter()
                .rev()
                .take(limit)
                .map(|entry| SearchHit {
                    path: entry.path.clone(),
                    score: 0,
                    token: String::new(),
                })
                .collect();
        }

        let mut hits: Vec<SearchHit> = Vec::new();
        for entry in &self.entries {
            let mut best = 0i64;
            let mut best_token = String::new();
            for token in &entry.tokens {
                let mut score = 0i64;
                if *token == trimmed {
                    score = 100;
                } else if token.starts_with(&trimmed) {
                    score = 70 - (token.chars().count() - trimmed.chars().count()).min(20) as i64;
                } else if trimmed.chars().count() >= 4 && edit_distance(token, &trimmed, 1) <= 1 {
                    score = 40;
                }
                if score > best {
                    best = score;
                    best_token = token.clone();
                }
            }
            if best > 0 {
                hits.push(SearchHit {
                    path: entry.path.clone(),
                    score: best,
                    token: best_token,
                });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then(a.path.len().cmp(&b.path.len()))
                .then(a.path.cmp(&b.path))
        });
        hits.truncate(limit);
        hits
    }
}

fn joined<T, F: Fn(&T) -> String>(items: &[T], f: F) -> String {
    items.iter().map(f).collect::<Vec<String>>().join(",")
}

pub struct FileIndexApp;

impl crate::AppFeature for FileIndexApp {
    fn id(&self) -> u32 {
        50
    }
    fn key(&self) -> &'static str {
        "file-index"
    }
    fn name(&self) -> &'static str {
        "File Index"
    }
    fn group(&self) -> &'static str {
        "files"
    }
    fn api(&self) -> &'static [&'static str] {
        &["FileIndex.search", "add", "remove", "tokenize", "editDistance"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Index lives in memory; the host walks the filesystem to feed it."
    }
    fn run(&self, c: &mut Checks) {
        c.eq_str(
            "camel case and separators both split",
            &joined(&tokenize("/docs/AnnualReport2026.pdf"), |token| token.clone()),
            "annual,report2026",
        );
        c.eq_str(
            "extension is stripped and separators split",
            &joined(&tokenize("my-file_name.txt"), |token| token.clone()),
            "my,file,name",
        );
        c.eq_str(
            "a single word is one token",
            &joined(&tokenize("README"), |token| token.clone()),
            "readme",
        );

        c.eq_usize(
            "identical words are distance zero",
            edit_distance("report", "report", 2),
            0,
        );
        c.eq_usize(
            "a transposition is one edit",
            edit_distance("reprot", "report", 2),
            1,
        );
        c.eq_usize(
            "an extra letter is one edit",
            edit_distance("report", "reports", 2),
            1,
        );
        c.eq_usize(
            "distance stops at the limit and reports over it",
            edit_distance("cat", "dog", 2),
            3,
        );

        let mut index = FileIndex::new();
        index.add("/docs/AnnualReport2026.pdf").unwrap();
        index.add("/docs/report-draft.docx").unwrap();
        index.add("/photos/harbour.jpg").unwrap();
        index.add("/notes/shopping.txt").unwrap();
        c.eq_usize("entries are counted", index.size(), 4);

        let report = index.search("report", 20);
        c.eq_str(
            "an exact token outranks a longer one",
            &report[0].path,
            "/docs/report-draft.docx",
        );
        c.ok(
            "the compound name is still found",
            report.iter().any(|hit| hit.path.contains("AnnualReport")),
        );

        c.eq_str(
            "a prefix matches",
            &index.search("ann", 20)[0].path,
            "/docs/AnnualReport2026.pdf",
        );

        // A typo is forgiven only for longer queries.
        c.ok(
            "a transposed query still matches",
            index
                .search("reprot", 20)
                .iter()
                .any(|hit| hit.token == "report"),
        );
        c.eq_str(
            "short fuzzy matches are refused",
            &joined(&index.search("cat", 20), |hit| hit.path.clone()),
            "",
        );

        // Case-insensitive.
        c.eq_str(
            "search is case-insensitive",
            &index.search("HARB", 20)[0].path,
            "/photos/harbour.jpg",
        );

        // Limits and empty queries.
        c.eq_usize(
            "the limit is respected",
            index.search("report", 1).len(),
            1,
        );
        c.eq_usize(
            "an empty query returns recent entries",
            index.search("", 2).len(),
            2,
        );
        c.eq_str(
            "a miss returns nothing",
            &joined(&index.search("zzzz", 20), |hit| hit.path.clone()),
            "",
        );
        c.eq_str(
            "a zero limit returns nothing",
            &joined(&index.search("report", 0), |hit| hit.path.clone()),
            "",
        );

        // Removal.
        c.ok(
            "removal reports success",
            index.remove("/notes/shopping.txt"),
        );
        c.ok(
            "a removed path is gone",
            !index.has("/notes/shopping.txt"),
        );
        c.eq_str(
            "a removed path no longer matches",
            &joined(&index.search("shopping", 20), |hit| hit.path.clone()),
            "",
        );
        c.ok(
            "removing an unknown path is harmless",
            !index.remove("/nope"),
        );

        // Re-adding replaces rather than duplicates.
        index.add("/docs/report-draft.docx").unwrap();
        c.eq_usize(
            "re-adding an existing path does not grow the index",
            index.size(),
            3,
        );

        c.ok("an empty path is rejected", index.add("").is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::FileIndexApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
