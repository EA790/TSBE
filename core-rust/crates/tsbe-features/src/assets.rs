//! Asset loader, ported from `games/core/assets.ts`.
//!
//! Deduplicates requests, reference counts entries, and evicts only
//! unreferenced assets when the cache is over budget. Decoding is injected: the
//! host supplies image/audio decoding, checks supply a stub, so this module never
//! assumes a browser.
//!
//! The TypeScript original is async because a fetch is. The contract that
//! matters — one load per key, shared references, and eviction gated on refs —
//! does not need a future, so the Rust port takes a synchronous source and keeps
//! the same observable state.

use std::cell::Cell;
use std::rc::Rc;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub value: String,
    pub refs: u32,
    pub touched: u64,
}

pub struct AssetLoader<F: FnMut(&str) -> Result<String, String>> {
    source: F,
    pub budget: usize,
    entries: Vec<Entry>,
    failures: Vec<(String, String)>,
    clock: u64,
    loads: u64,
    hits: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub entries: usize,
    pub loads: u64,
    pub hits: u64,
    pub failures: usize,
}

impl<F: FnMut(&str) -> Result<String, String>> AssetLoader<F> {
    pub fn new(source: F, budget: usize) -> Self {
        AssetLoader {
            source,
            budget,
            entries: Vec::new(),
            failures: Vec::new(),
            clock: 0,
            loads: 0,
            hits: 0,
        }
    }

    fn id(kind: &str, key: &str) -> String {
        format!("{kind}:{key}")
    }

    /// Loads one asset, sharing an existing entry and incrementing its refs.
    pub fn load(&mut self, kind: &str, key: &str) -> Result<String, String> {
        let id = Self::id(kind, key);
        self.clock += 1;
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.key == id) {
            entry.refs += 1;
            entry.touched = self.clock;
            self.hits += 1;
            return Ok(entry.value.clone());
        }
        self.loads += 1;
        match (self.source)(&id) {
            Ok(value) => {
                self.entries.push(Entry {
                    key: id,
                    value: value.clone(),
                    refs: 1,
                    touched: self.clock,
                });
                Ok(value)
            }
            Err(message) => {
                self.failures.push((id, message.clone()));
                Err(message)
            }
        }
    }

    /// Loads many assets, reporting failures instead of failing the batch.
    pub fn prefetch(&mut self, requests: &[(&str, &str)]) -> (usize, usize) {
        let (mut ok, mut failed) = (0, 0);
        for (kind, key) in requests {
            match self.load(kind, key) {
                Ok(_) => ok += 1,
                Err(_) => failed += 1,
            }
        }
        (ok, failed)
    }

    pub fn release(&mut self, kind: &str, key: &str) {
        let id = Self::id(kind, key);
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.key == id) {
            entry.refs = entry.refs.saturating_sub(1);
        }
    }

    /// Drops unreferenced entries, oldest first, until inside the budget.
    pub fn prune(&mut self) -> usize {
        let mut removed = 0;
        while self.entries.len() > self.budget {
            let victim = self
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.refs == 0)
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(index, _)| index);
            match victim {
                Some(index) => {
                    self.entries.remove(index);
                    removed += 1;
                }
                None => break,
            }
        }
        removed
    }

    pub fn stats(&self) -> Stats {
        Stats {
            entries: self.entries.len(),
            loads: self.loads,
            hits: self.hits,
            failures: self.failures.len(),
        }
    }

    pub fn ref_count(&self) -> u32 {
        self.entries.iter().map(|entry| entry.refs).sum()
    }
}

pub struct AssetsFeature;

impl Feature for AssetsFeature {
    fn key(&self) -> &'static str {
        "assets"
    }

    fn name(&self) -> &'static str {
        "Asset loader (images, audio)"
    }

    fn id(&self) -> u32 {
        6
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &["AssetLoader.load", "prefetch", "release", "prune", "stats"]
    }

    fn run(&self, c: &mut Checks) {
        let calls = Rc::new(Cell::new(0u32));
        let counter = Rc::clone(&calls);
        let mut loader = AssetLoader::new(
            move |id: &str| {
                counter.set(counter.get() + 1);
                if id.ends_with("missing") {
                    Err("404".to_string())
                } else {
                    Ok(id.to_string())
                }
            },
            64,
        );

        let a = loader.load("image", "tree").unwrap();
        let b = loader.load("image", "tree").unwrap();
        c.eq_str("loads the asset", &a, "image:tree");
        c.eq_str("second request shares the value", &b, &a);
        c.eq_usize("the source is called once", calls.get() as usize, 1);
        c.eq_usize("second request is a cache hit", loader.stats().hits as usize, 1);

        let (ok, failed) = loader.prefetch(&[("audio", "drum"), ("image", "missing")]);
        c.eq_usize("prefetch reports both outcomes", ok * 10 + failed, 11);
        c.eq_usize("failure is recorded", loader.stats().failures, 1);

        let mut small = AssetLoader::new(|id: &str| Ok(id.to_string()), 1);
        small.load("text", "held").unwrap();
        small.load("text", "other").unwrap();
        c.eq_usize("referenced entry is not pruned", small.prune(), 0);
        small.release("text", "held");
        small.release("text", "other");
        c.ok("unreferenced entry is pruned", small.prune() >= 1);
        c.ok("cache respects its budget", small.stats().entries <= 1);

        let empty = AssetLoader::new(|_id: &str| Ok(String::new()), 64);
        c.eq_usize("starts empty", empty.stats().entries, 0);
        c.eq_usize("no references", empty.ref_count() as usize, 0);
    }
}
