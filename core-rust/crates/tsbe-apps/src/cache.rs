//! Ported from `apps/system/cache.ts`.
//!
//! An LRU with a byte budget, per-entry TTL and a stale window. The stale window
//! lets a reading screen repaint instantly and refresh behind the user; without
//! it every expiry is a blank frame. Accounting is by bytes when a size function
//! is supplied, because "200 entries" says nothing when one is a decoded photo.

use std::collections::HashMap;
use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct CacheEntry<V> {
    pub value: V,
    pub bytes: f64,
    pub stored_at: f64,
    pub ttl_ms: f64,
    pub stale_ms: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CacheRead<V> {
    pub value: V,
    /// Past its TTL but inside the stale window: usable while a refresh runs.
    pub stale: bool,
    pub age_ms: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CacheStats {
    pub hits: usize,
    pub misses: usize,
    pub stale_hits: usize,
    pub hit_rate: f64,
}

/// Insertion order doubles as recency order, so eviction is the front of `order`.
pub struct LruCache<V> {
    entries: HashMap<String, CacheEntry<V>>,
    order: Vec<String>,
    max_entries: usize,
    max_bytes: f64,
    size_of: Box<dyn Fn(&V) -> f64>,
    bytes: f64,
    hits: usize,
    misses: usize,
    stale_hits: usize,
}

impl<V: Clone> LruCache<V> {
    pub fn new(
        max_entries: Option<usize>,
        max_bytes: Option<f64>,
        size_of: Option<Box<dyn Fn(&V) -> f64>>,
    ) -> LruCache<V> {
        LruCache {
            entries: HashMap::new(),
            order: Vec::new(),
            max_entries: max_entries.unwrap_or(100).max(1),
            max_bytes: max_bytes.unwrap_or(f64::MAX).max(0.0),
            size_of: size_of.unwrap_or_else(|| Box::new(|_| 1.0)),
            bytes: 0.0,
            hits: 0,
            misses: 0,
            stale_hits: 0,
        }
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    pub fn byte_size(&self) -> f64 {
        self.bytes
    }

    pub fn stats(&self) -> CacheStats {
        let total = self.hits + self.misses + self.stale_hits;
        CacheStats {
            hits: self.hits,
            misses: self.misses,
            stale_hits: self.stale_hits,
            hit_rate: if total == 0 {
                0.0
            } else {
                (self.hits + self.stale_hits) as f64 / total as f64
            },
        }
    }

    /// Moves a key to the newest position, which is the end of `order`.
    fn touch(&mut self, key: &str) {
        self.order.retain(|existing| existing != key);
        self.order.push(key.to_string());
    }

    pub fn get(&mut self, key: &str, now: f64) -> Option<CacheRead<V>> {
        let entry = match self.entries.get(key) {
            Some(entry) => entry,
            None => {
                self.misses += 1;
                return None;
            }
        };
        let age = now - entry.stored_at;
        if age >= entry.ttl_ms + entry.stale_ms {
            let removed = self.entries.remove(key).expect("entry exists");
            self.order.retain(|existing| existing != key);
            self.bytes -= removed.bytes;
            self.misses += 1;
            return None;
        }
        let stale = age >= entry.ttl_ms;
        let read = CacheRead {
            value: entry.value.clone(),
            stale,
            age_ms: age,
        };
        self.touch(key);
        if stale {
            self.stale_hits += 1;
        } else {
            self.hits += 1;
        }
        Some(read)
    }

    pub fn set(
        &mut self,
        key: &str,
        value: V,
        now: f64,
        ttl_ms: f64,
        stale_ms: f64,
    ) -> Result<CacheEntry<V>, String> {
        if key.is_empty() {
            return Err("a cache key is required".to_string());
        }
        if ttl_ms < 0.0 || stale_ms < 0.0 {
            return Err("TTL and stale window cannot be negative".to_string());
        }
        let bytes = (self.size_of)(&value).max(0.0);
        if bytes > self.max_bytes {
            return Err(format!(
                "entry of {bytes} bytes does not fit the {}-byte cache",
                self.max_bytes
            ));
        }

        if let Some(existing) = self.entries.get(key) {
            self.bytes -= existing.bytes;
        }
        let entry = CacheEntry {
            value,
            bytes,
            stored_at: now,
            ttl_ms,
            stale_ms,
        };
        self.entries.insert(key.to_string(), entry.clone());
        self.touch(key);
        self.bytes += bytes;

        while self.entries.len() > self.max_entries || self.bytes > self.max_bytes {
            let oldest = match self.order.first() {
                Some(key) => key.clone(),
                None => break,
            };
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.bytes -= evicted.bytes;
            }
            self.order.remove(0);
        }
        Ok(entry)
    }

    pub fn has(&self, key: &str) -> bool {
        self.entries.contains_key(key)
    }

    pub fn delete(&mut self, key: &str) -> bool {
        match self.entries.remove(key) {
            Some(entry) => {
                self.order.retain(|existing| existing != key);
                self.bytes -= entry.bytes;
                true
            }
            None => false,
        }
    }

    /// Drops entries past their stale window; returns how many went.
    pub fn purge(&mut self, now: f64) -> usize {
        let expired: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| now - entry.stored_at >= entry.ttl_ms + entry.stale_ms)
            .map(|(key, _)| key.clone())
            .collect();
        for key in &expired {
            self.delete(key);
        }
        expired.len()
    }

    /// Extends an entry's freshness in place, for a revalidation that found
    /// nothing new.
    pub fn refresh(&mut self, key: &str, now: f64, ttl_ms: Option<f64>) -> bool {
        match self.entries.get_mut(key) {
            Some(entry) => {
                entry.stored_at = now;
                if let Some(ttl) = ttl_ms {
                    entry.ttl_ms = ttl;
                }
                self.touch(key);
                true
            }
            None => false,
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
        self.bytes = 0.0;
    }

    /// Keys from oldest to newest, which is the eviction order.
    pub fn keys(&self) -> Vec<String> {
        self.order.clone()
    }
}

fn sized(value: &String) -> f64 {
    value.chars().count() as f64 * 2.0 // UTF-16, the honest in-memory cost
}

fn text_cache(max_entries: usize, max_bytes: f64) -> LruCache<String> {
    LruCache::new(Some(max_entries), Some(max_bytes), Some(Box::new(sized)))
}

fn number_cache() -> LruCache<f64> {
    LruCache::new(None, None, None)
}

pub struct CacheApp;

impl crate::AppFeature for CacheApp {
    fn id(&self) -> u32 {
        32
    }
    fn key(&self) -> &'static str {
        "cache"
    }
    fn name(&self) -> &'static str {
        "Cache"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &["LruCache.get", "set", "purge", "refresh", "stats"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["files"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Policy and accounting are pure; the host stores the bytes if it wants persistence."
    }
    fn run(&self, c: &mut Checks) {
        let mut cache = text_cache(3, 24.0);
        let _ = cache.set("a", "one".to_string(), 0.0, 1000.0, 0.0);
        let _ = cache.set("b", "two".to_string(), 0.0, 1000.0, 0.0);
        let _ = cache.set("c", "three".to_string(), 0.0, 1000.0, 0.0);
        c.eq_usize("entries are stored", cache.size(), 3);

        // Reading 'a' makes it newest, so 'b' is evicted next.
        c.eq_str(
            "a hit returns the value",
            cache.get("a", 10.0).map(|read| read.value).as_deref().unwrap_or(""),
            "one",
        );
        let _ = cache.set("d", "four".to_string(), 20.0, 1000.0, 0.0);
        c.eq_usize("the entry cap holds", cache.size(), 3);
        c.ok("the least recently used entry is evicted", !cache.has("b"));
        c.ok("the recently read key survives", cache.has("a"));

        // Byte budget evicts too: each entry is 10 bytes, so two fit in 20.
        let mut bytes = LruCache::new(Some(10), Some(20.0), Some(Box::new(|_: &String| 10.0)));
        let _ = bytes.set("x", "1".to_string(), 0.0, 1000.0, 0.0);
        let _ = bytes.set("y", "2".to_string(), 0.0, 1000.0, 0.0);
        let _ = bytes.set("z", "3".to_string(), 0.0, 1000.0, 0.0);
        c.eq_usize("the byte budget bounds the entry count", bytes.size(), 2);
        c.close("byte accounting matches the budget", bytes.byte_size(), 20.0, 1e-9);
        let mut tiny = LruCache::new(None, Some(5.0), Some(Box::new(|_: &String| 10.0)));
        c.ok(
            "an entry larger than the whole budget is refused",
            tiny.set("huge", "x".to_string(), 0.0, 1000.0, 0.0).is_err(),
        );

        // TTL and stale window.
        let mut ttl = number_cache();
        let _ = ttl.set("k", 7.0, 1000.0, 500.0, 1000.0);
        c.ok(
            "inside the TTL the entry is fresh",
            !ttl.get("k", 1200.0).map(|read| read.stale).unwrap_or(true),
        );
        c.ok(
            "past the TTL it is stale but usable",
            ttl.get("k", 1600.0).map(|read| read.stale).unwrap_or(false),
        );
        c.ok("past the stale window it is gone", ttl.get("k", 2600.0).is_none());
        c.eq_usize("an expired entry is removed on read", ttl.size(), 0);

        // Refreshing restarts the clock without rewriting the value.
        let _ = ttl.set("k", 7.0, 3000.0, 500.0, 0.0);
        c.ok("refresh succeeds for a live key", ttl.refresh("k", 3400.0, None));
        c.ok(
            "a refreshed entry is fresh again",
            !ttl.get("k", 3700.0).map(|read| read.stale).unwrap_or(true),
        );
        c.ok("refresh reports a miss", !ttl.refresh("missing", 3700.0, None));

        // Updating a key replaces rather than duplicates.
        let mut replace = LruCache::new(Some(3), None, Some(Box::new(|_: &f64| 1.0)));
        let _ = replace.set("k", 1.0, 0.0, 1000.0, 0.0);
        let _ = replace.set("k", 2.0, 0.0, 1000.0, 0.0);
        c.eq_usize("a repeated key does not duplicate", replace.size(), 1);
        c.close(
            "the newer value wins",
            replace.get("k", 10.0).map(|read| read.value).unwrap_or(0.0),
            2.0,
            1e-9,
        );

        // Stats and purge.
        let mut stats = number_cache();
        let _ = stats.set("hit", 1.0, 0.0, 1000.0, 0.0);
        stats.get("hit", 10.0);
        stats.get("miss", 10.0);
        c.eq_usize("hits are counted", stats.stats().hits, 1);
        c.eq_usize("misses are counted", stats.stats().misses, 1);
        c.close("hit rate is derived", stats.stats().hit_rate, 0.5, 1e-9);
        c.eq_usize("purge drops expired entries", stats.purge(5000.0), 1);
        c.eq_usize("purge leaves the cache empty", stats.size(), 0);

        // Deletion and clearing.
        let mut del = text_cache(100, f64::MAX);
        let _ = del.set("a", "x".to_string(), 0.0, 1000.0, 0.0);
        c.ok("delete reports success", del.delete("a"));
        c.ok("deleting twice is harmless", !del.delete("a"));
        let _ = del.set("b", "y".to_string(), 0.0, 1000.0, 0.0);
        del.clear();
        c.close("clear resets the byte count", del.byte_size(), 0.0, 1e-9);

        c.ok(
            "an empty key is refused",
            del.set("", "x".to_string(), 0.0, 1.0, 0.0).is_err(),
        );
        c.ok(
            "a negative TTL is refused",
            del.set("k", "x".to_string(), 0.0, -1.0, 0.0).is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CacheApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
