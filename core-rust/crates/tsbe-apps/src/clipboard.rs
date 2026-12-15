//! Ported from `apps/system/clipboard.ts`.
//!
//! A clipboard history with the three behaviours that make one safe on a phone:
//! consecutive duplicates collapse, sensitive entries expire, and masked previews
//! never put a password on screen. Pinned entries survive the size cap.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct ClipboardEntry {
    pub id: usize,
    pub text: String,
    pub at: i64,
    pub pinned: bool,
    pub sensitive: bool,
    /// Absolute expiry for sensitive entries; None when not sensitive.
    pub expires_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    pub id: usize,
    /// Masked for sensitive entries: the screen is not a safe place.
    pub text: String,
    pub at: i64,
    pub pinned: bool,
    pub sensitive: bool,
    pub expired: bool,
}

const MASK: &str = "••••";

pub struct ClipboardHistory {
    entries: Vec<ClipboardEntry>,
    next_id: usize,
    capacity: usize,
    ttl: i64,
}

impl ClipboardHistory {
    pub fn new(capacity: Option<usize>, sensitive_ttl_ms: Option<i64>) -> ClipboardHistory {
        ClipboardHistory {
            entries: Vec::new(),
            next_id: 1,
            capacity: capacity.unwrap_or(50).max(1),
            ttl: sensitive_ttl_ms.unwrap_or(60_000).max(1000),
        }
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    /// Adds an entry at the front, collapsing a consecutive duplicate.
    pub fn add(
        &mut self,
        text: &str,
        at: i64,
        sensitive: bool,
    ) -> Result<ClipboardEntry, String> {
        if text.is_empty() {
            return Err("an empty clipboard entry is not useful".to_string());
        }

        if let Some(head) = self.entries.first_mut() {
            if head.text == text && head.sensitive == sensitive {
                head.at = at;
                head.expires_at = if sensitive { Some(at + self.ttl) } else { None };
                return Ok(head.clone());
            }
        }

        let entry = ClipboardEntry {
            id: self.next_id,
            text: text.to_string(),
            at,
            pinned: false,
            sensitive,
            expires_at: if sensitive { Some(at + self.ttl) } else { None },
        };
        self.next_id += 1;
        self.entries.insert(0, entry.clone());
        self.enforce_capacity();
        Ok(entry)
    }

    fn enforce_capacity(&mut self) {
        while self.entries.len() > self.capacity {
            // Drop the oldest unpinned entry; only fall back to pinned if everything is.
            let victim = self.entries.iter().rposition(|entry| !entry.pinned);
            match victim {
                Some(index) => {
                    self.entries.remove(index);
                }
                None => {
                    self.entries.pop();
                }
            }
        }
    }

    /// Removes expired sensitive entries.
    pub fn purge(&mut self, now: i64) -> usize {
        let mut removed = 0;
        let mut index = self.entries.len();
        while index > 0 {
            index -= 1;
            let expired = match self.entries[index].expires_at {
                Some(expires_at) => expires_at <= now,
                None => false,
            };
            if expired {
                self.entries.remove(index);
                removed += 1;
            }
        }
        removed
    }

    /// Masked list for the UI, newest first. Expired entries are purged first.
    pub fn list(&mut self, now: i64, limit: Option<usize>) -> Vec<Preview> {
        self.purge(now);
        let limit = limit.unwrap_or(self.capacity);
        self.entries
            .iter()
            .take(limit)
            .map(|entry| Preview {
                id: entry.id,
                text: if entry.sensitive {
                    MASK.to_string()
                } else {
                    entry.text.clone()
                },
                at: entry.at,
                pinned: entry.pinned,
                sensitive: entry.sensitive,
                expired: match entry.expires_at {
                    Some(expires_at) => expires_at <= now,
                    None => false,
                },
            })
            .collect()
    }

    /// The actual text, for a paste. Sensitive entries refuse once expired.
    pub fn get(&mut self, id: usize, now: i64) -> Option<String> {
        let entry = self.entries.iter().find(|candidate| candidate.id == id)?;
        if let Some(expires_at) = entry.expires_at {
            if expires_at <= now {
                self.purge(now);
                return None;
            }
        }
        Some(entry.text.clone())
    }

    pub fn toggle_pin(&mut self, id: usize) -> bool {
        match self.entries.iter_mut().find(|candidate| candidate.id == id) {
            Some(entry) => {
                entry.pinned = !entry.pinned;
                entry.pinned
            }
            None => false,
        }
    }

    pub fn remove(&mut self, id: usize) -> bool {
        match self.entries.iter().position(|candidate| candidate.id == id) {
            Some(index) => {
                self.entries.remove(index);
                true
            }
            None => false,
        }
    }

    /// Case-insensitive substring search, masked like `list`.
    pub fn search(&mut self, query: &str, now: i64) -> Vec<Preview> {
        let needle = query.trim().to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.purge(now);
        self.entries
            .iter()
            .filter(|entry| !entry.sensitive && entry.text.to_lowercase().contains(&needle))
            .map(|entry| Preview {
                id: entry.id,
                text: entry.text.clone(),
                at: entry.at,
                pinned: entry.pinned,
                sensitive: entry.sensitive,
                expired: false,
            })
            .collect()
    }

    /// Clears history; pinned entries stay unless `include_pinned`.
    pub fn clear(&mut self, include_pinned: bool) -> usize {
        let before = self.entries.len();
        if include_pinned {
            self.entries.clear();
        } else {
            self.entries.retain(|entry| entry.pinned);
        }
        before - self.entries.len()
    }
}

fn texts(previews: &[Preview]) -> String {
    previews
        .iter()
        .map(|preview| preview.text.as_str())
        .collect::<Vec<&str>>()
        .join(",")
}

pub struct ClipboardApp;

impl crate::AppFeature for ClipboardApp {
    fn id(&self) -> u32 {
        18
    }
    fn key(&self) -> &'static str {
        "clipboard"
    }
    fn name(&self) -> &'static str {
        "Clipboard"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "ClipboardHistory.add",
            "list",
            "get",
            "togglePin",
            "purge",
            "search",
            "clear",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "History and policy are pure; the host binds the system clipboard and storage."
    }
    fn run(&self, c: &mut Checks) {
        let mut clip = ClipboardHistory::new(Some(3), Some(5000));
        clip.add("first", 1000, false).unwrap();
        clip.add("second", 2000, false).unwrap();
        clip.add("third", 3000, false).unwrap();
        c.eq_usize("entries are kept", clip.size(), 3);

        // Newest first.
        c.eq_str(
            "newest entry is first",
            &texts(&clip.list(3000, None)),
            "third,second,first",
        );

        // Consecutive duplicate collapses instead of filling the history.
        let again = clip.add("third", 3500, false).unwrap();
        c.eq_usize(
            "a repeat reuses the entry",
            again.id,
            clip.list(3500, None)[0].id,
        );
        c.eq_usize("a repeat does not grow the history", clip.size(), 3);
        c.eq_usize(
            "a repeat refreshes the timestamp",
            clip.list(3500, None)[0].at as usize,
            3500,
        );

        // Capacity evicts the oldest.
        clip.add("fourth", 4000, false).unwrap();
        c.eq_usize("the cap holds", clip.size(), 3);
        c.eq_str(
            "the oldest unpinned entry is evicted",
            &texts(&clip.list(4000, None)),
            "fourth,third,second",
        );

        // Pinning protects an entry from eviction.
        let second_id = clip
            .list(4000, None)
            .iter()
            .find(|preview| preview.text == "second")
            .unwrap()
            .id;
        clip.toggle_pin(second_id);
        clip.add("fifth", 5000, false).unwrap();
        clip.add("sixth", 6000, false).unwrap();
        c.ok(
            "a pinned entry survives the cap",
            clip.list(6000, None)
                .iter()
                .any(|preview| preview.text == "second"),
        );
        c.eq_usize("the cap still holds", clip.list(6000, None).len(), 3);

        // Expiry and masking.
        let secret = clip.add("hunter2", 7000, true).unwrap();
        let preview = clip
            .list(7100, None)
            .into_iter()
            .find(|preview| preview.id == secret.id)
            .unwrap();
        c.ok(
            "a sensitive entry is masked in the list",
            preview.text != "hunter2",
        );
        c.eq_str("the mask is visible", &preview.text, MASK);
        c.eq_str(
            "the real text is available before expiry",
            &clip.get(secret.id, 7100).unwrap_or_default(),
            "hunter2",
        );
        c.eq_str(
            "the real text is gone after expiry",
            &clip.get(secret.id, 12_001).unwrap_or_default(),
            "",
        );
        c.ok(
            "an expired entry leaves the list",
            !clip
                .list(12_001, None)
                .iter()
                .any(|preview| preview.id == secret.id),
        );
        c.eq_usize("purging twice removes nothing more", clip.purge(13_000), 0);

        // Search ignores sensitive content, so a query cannot confirm a password.
        clip.add("meeting notes", 14_000, false).unwrap();
        c.eq_usize(
            "search finds plain text",
            clip.search("meeting", 14_000).len(),
            1,
        );
        c.eq_str(
            "search cannot see sensitive entries",
            &texts(&clip.search("hunter", 14_000)),
            "",
        );
        c.eq_str(
            "a blank query returns nothing",
            &texts(&clip.search("   ", 14_000)),
            "",
        );

        // Removal and clearing.
        let to_remove = clip.list(14_000, None)[0].id;
        c.ok("removal reports success", clip.remove(to_remove));
        c.ok("removing twice is harmless", !clip.remove(to_remove));
        c.ok(
            "an unknown id is null, not a throw",
            clip.get(999_999, 14_000).is_none(),
        );

        let cleared = clip.clear(false);
        c.ok("clear removes entries", cleared > 0);
        c.ok("pinned entries survive a normal clear", clip.size() >= 1);
        let before_full_clear = clip.size();
        c.eq_usize(
            "a full clear removes every remaining entry",
            clip.clear(true),
            before_full_clear,
        );
        c.eq_usize("the history is empty", clip.size(), 0);

        c.ok("empty text is refused", clip.add("", 0, false).is_err());
        c.eq_usize(
            "a fresh history is empty",
            ClipboardHistory::new(None, None).size(),
            0,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::ClipboardApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
