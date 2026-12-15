//! Historical codex, ported from `games/narrative/codex.ts`.
//!
//! Entries unlock from play: a seen event id, a visited region or a completed
//! quest. Unlocking is idempotent, progress is observable by era and tag, and
//! search covers title, body and tags. Locked entries are never returned by
//! search, so a spoiler cannot leak through the index.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, Default)]
pub struct Unlock {
    pub events: Vec<String>,
    pub regions: Vec<String>,
    pub quests: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CodexEntry {
    pub id: String,
    pub title: String,
    pub body: String,
    pub era: String,
    pub tags: Vec<String>,
    /// Any of these unlock the entry. `None` means always available.
    pub unlock: Option<Unlock>,
}

impl CodexEntry {
    pub fn always(id: &str, title: &str, body: &str, era: &str, tags: &[&str]) -> Self {
        CodexEntry {
            id: id.to_string(),
            title: title.to_string(),
            body: body.to_string(),
            era: era.to_string(),
            tags: tags.iter().map(|tag| (*tag).to_string()).collect(),
            unlock: None,
        }
    }

    pub fn gated(mut self, unlock: Unlock) -> Self {
        self.unlock = Some(unlock);
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CodexProgress {
    pub unlocked: usize,
    pub total: usize,
    pub percent: usize,
}

pub struct Codex {
    entries: Vec<CodexEntry>,
    unlocked: Vec<String>,
    events: Vec<String>,
    regions: Vec<String>,
    quests: Vec<String>,
}

impl Codex {
    pub fn new(entries: Vec<CodexEntry>) -> Result<Self, String> {
        for (index, entry) in entries.iter().enumerate() {
            if entries[..index].iter().any(|seen| seen.id == entry.id) {
                return Err(format!("duplicate codex entry {}", entry.id));
            }
        }
        let unlocked = entries
            .iter()
            .filter(|entry| entry.unlock.is_none())
            .map(|entry| entry.id.clone())
            .collect();
        Ok(Codex {
            entries,
            unlocked,
            events: Vec::new(),
            regions: Vec::new(),
            quests: Vec::new(),
        })
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    /// Records a sighting and unlocks anything gated on it.
    pub fn see_event(&mut self, id: &str) -> Vec<String> {
        if !self.events.iter().any(|seen| seen == id) {
            self.events.push(id.to_string());
        }
        self.refresh()
    }

    pub fn visit_region(&mut self, id: &str) -> Vec<String> {
        if !self.regions.iter().any(|seen| seen == id) {
            self.regions.push(id.to_string());
        }
        self.refresh()
    }

    pub fn complete_quest(&mut self, id: &str) -> Vec<String> {
        if !self.quests.iter().any(|seen| seen == id) {
            self.quests.push(id.to_string());
        }
        self.refresh()
    }

    fn refresh(&mut self) -> Vec<String> {
        let mut fresh = Vec::new();
        for entry in &self.entries {
            if self.unlocked.iter().any(|id| id == &entry.id) {
                continue;
            }
            if !self.satisfied(entry) {
                continue;
            }
            self.unlocked.push(entry.id.clone());
            fresh.push(entry.id.clone());
        }
        fresh
    }

    fn satisfied(&self, entry: &CodexEntry) -> bool {
        let Some(unlock) = &entry.unlock else { return true };
        unlock.events.iter().any(|id| self.events.contains(id))
            || unlock.regions.iter().any(|id| self.regions.contains(id))
            || unlock.quests.iter().any(|id| self.quests.contains(id))
    }

    pub fn is_unlocked(&self, id: &str) -> bool {
        self.unlocked.iter().any(|seen| seen == id)
    }

    pub fn read(&self, id: &str) -> Option<&CodexEntry> {
        if !self.is_unlocked(id) {
            return None;
        }
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn progress(&self) -> CodexProgress {
        let total = self.entries.len();
        let unlocked = self.unlocked.len();
        CodexProgress {
            unlocked,
            total,
            percent: if total == 0 {
                0
            } else {
                ((unlocked as f64 / total as f64) * 100.0).round() as usize
            },
        }
    }

    /// Unlocked entries matching a query, across title, body and tags.
    pub fn search(&self, query: &str) -> Vec<&CodexEntry> {
        let needle = query.trim().to_lowercase();
        let mut pool: Vec<&CodexEntry> = self
            .unlocked
            .iter()
            .filter_map(|id| self.entries.iter().find(|entry| &entry.id == id))
            .collect();
        if needle.is_empty() {
            pool.sort_by(|a, b| a.title.cmp(&b.title));
            return pool;
        }
        pool.retain(|entry| {
            entry.title.to_lowercase().contains(&needle)
                || entry.body.to_lowercase().contains(&needle)
                || entry
                    .tags
                    .iter()
                    .any(|tag| tag.to_lowercase().contains(&needle))
        });
        pool.sort_by(|a, b| a.title.cmp(&b.title));
        pool
    }

    pub fn by_era(&self) -> Vec<(String, usize)> {
        let mut out: Vec<(String, usize)> = Vec::new();
        for id in &self.unlocked {
            if let Some(entry) = self.entries.iter().find(|entry| &entry.id == id) {
                if let Some(slot) = out.iter_mut().find(|(era, _)| era == &entry.era) {
                    slot.1 += 1;
                } else {
                    out.push((entry.era.clone(), 1));
                }
            }
        }
        out
    }

    pub fn snapshot(&self) -> (Vec<String>, Vec<String>, Vec<String>) {
        (self.events.clone(), self.regions.clone(), self.quests.clone())
    }
}

fn entries() -> Vec<CodexEntry> {
    vec![
        CodexEntry::always(
            "e1",
            "The Salt Road",
            "Caravans crossed the desert for salt.",
            "antiquity",
            &["trade"],
        ),
        CodexEntry::always(
            "e2",
            "Siege of the Gate",
            "The eastern gate held for forty days.",
            "antiquity",
            &["war"],
        )
        .gated(Unlock {
            events: vec!["siege-1".to_string()],
            ..Unlock::default()
        }),
        CodexEntry::always(
            "e3",
            "Library of Ashur",
            "Tablets were copied by lamplight.",
            "antiquity",
            &["culture"],
        )
        .gated(Unlock {
            regions: vec!["ashur".to_string()],
            ..Unlock::default()
        }),
    ]
}

pub struct CodexFeature;

impl Feature for CodexFeature {
    fn key(&self) -> &'static str {
        "codex"
    }

    fn name(&self) -> &'static str {
        "Historical codex"
    }

    fn id(&self) -> u32 {
        15
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Codex.seeEvent",
            "visitRegion",
            "read",
            "search",
            "progress",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut codex = Codex::new(entries()).unwrap();
        let start = codex.progress();
        c.eq_usize("starts with always-available entries", start.unlocked, 1);
        c.eq_usize("total entries are counted", start.total, 3);
        c.eq_usize("percent is rounded", start.percent, 33);
        c.ok("locked entry cannot be read", codex.read("e2").is_none());
        c.ok(
            "locked entries never leak into search",
            !codex.search("siege").iter().any(|entry| entry.id == "e2"),
        );

        let fresh = codex.see_event("siege-1");
        c.eq_str("event unlocks its entry", &fresh.join(","), "e2");
        c.ok("entry is unlocked", codex.is_unlocked("e2"));
        c.ok("unlocking is idempotent", codex.see_event("siege-1").is_empty());
        c.eq_str(
            "unlocked entry is readable",
            codex.read("e2").map(|entry| entry.title.as_str()).unwrap_or(""),
            "Siege of the Gate",
        );

        c.eq_str(
            "region unlocks the library",
            &codex.visit_region("ashur").join(","),
            "e3",
        );
        c.eq_usize("all entries unlocked", codex.progress().unlocked, 3);
        c.eq_usize("progress reaches 100", codex.progress().percent, 100);
        c.eq_usize(
            "era counts unlocked entries",
            codex
                .by_era()
                .iter()
                .find(|(era, _)| era == "antiquity")
                .map(|(_, count)| *count)
                .unwrap_or(0),
            3,
        );

        let salt: Vec<&str> = codex.search("salt").iter().map(|entry| entry.id.as_str()).collect();
        c.eq_str("search matches the body", &salt.join(","), "e1");
        let trade: Vec<&str> = codex.search("trade").iter().map(|entry| entry.id.as_str()).collect();
        c.eq_str("search matches tags", &trade.join(","), "e1");
        c.eq_usize("empty query lists everything", codex.search("").len(), 3);
        c.ok("no false matches", codex.search("dragons").is_empty());

        let (_, regions, _) = codex.snapshot();
        c.ok("snapshot copies progress", regions.iter().any(|id| id == "ashur"));
        let all = entries();
        let duplicate = Codex::new(vec![all[0].clone(), all[0].clone()]);
        c.ok("duplicate ids are rejected", duplicate.is_err());
        c.eq_usize(
            "empty codex is zero percent",
            Codex::new(Vec::new()).unwrap().progress().percent,
            0,
        );
    }
}
