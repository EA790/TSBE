//! Ported from `apps/system/memoryCleaner.ts`.
//!
//! Deciding what to reclaim and in what order. Caches are evicted least-recently
//! used first, pinned entries are never touched, and the plan reports whether the
//! target was reached instead of claiming success. Kills follow the low-memory
//! killer rule: importance decides first, size only breaks ties.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug)]
pub struct CacheEntry {
    pub id: String,
    pub bytes: f64,
    pub last_used: f64,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EvictionPlan {
    pub evicted: Vec<String>,
    pub freed: f64,
    pub satisfied: bool,
}

fn cache(id: &str, bytes: f64, last_used: f64, pinned: bool) -> CacheEntry {
    CacheEntry {
        id: id.to_string(),
        bytes,
        last_used,
        pinned,
    }
}

/// Evicts the oldest unpinned caches until the target is met or they run out.
pub fn plan_eviction(entries: &[CacheEntry], target_bytes: f64) -> Result<EvictionPlan, String> {
    if target_bytes < 0.0 {
        return Err("a target cannot be negative".to_string());
    }
    for entry in entries {
        if entry.bytes < 0.0 {
            return Err(format!("a cache size cannot be negative: {}", entry.id));
        }
    }
    if target_bytes == 0.0 {
        return Ok(EvictionPlan {
            evicted: Vec::new(),
            freed: 0.0,
            satisfied: true,
        });
    }

    let mut candidates: Vec<&CacheEntry> = entries.iter().filter(|entry| !entry.pinned).collect();
    candidates.sort_by(|a, b| {
        a.last_used
            .partial_cmp(&b.last_used)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });

    let mut evicted = Vec::new();
    let mut freed = 0.0;
    for entry in candidates {
        if freed >= target_bytes {
            break;
        }
        evicted.push(entry.id.clone());
        freed += entry.bytes;
    }
    Ok(EvictionPlan {
        evicted,
        freed,
        satisfied: freed >= target_bytes,
    })
}

/// Everything that could be reclaimed without touching a pinned entry.
pub fn reclaimable_bytes(entries: &[CacheEntry]) -> f64 {
    entries
        .iter()
        .map(|entry| if entry.pinned { 0.0 } else { entry.bytes })
        .sum()
}

/// Free plus reclaimable cache: what an app could actually allocate after a trim.
pub fn available_bytes(free_bytes: f64, cached_bytes: f64) -> f64 {
    free_bytes + cached_bytes
}

/// Pressure from the share of memory that is free or reclaimable.
pub fn pressure_level(available: f64, total_bytes: f64) -> Result<&'static str, String> {
    if total_bytes <= 0.0 {
        return Err("a total memory size must be positive".to_string());
    }
    if available < 0.0 {
        return Err("available memory cannot be negative".to_string());
    }
    let ratio = available / total_bytes;
    if ratio < 0.05 {
        Ok("critical")
    } else if ratio < 0.15 {
        Ok("moderate")
    } else {
        Ok("normal")
    }
}

/// Compression saving as a percentage; zero input has nothing to save.
pub fn compression_gain_percent(original: f64, compressed: f64) -> Result<f64, String> {
    if original < 0.0 || compressed < 0.0 {
        return Err("byte counts cannot be negative".to_string());
    }
    if original == 0.0 {
        return Ok(0.0);
    }
    Ok((1.0 - compressed / original) * 100.0)
}

/// Original divided by compressed, the factor a zram device reports.
pub fn compression_ratio(original: f64, compressed: f64) -> Result<f64, String> {
    if original <= 0.0 || compressed <= 0.0 {
        return Err("a compression ratio needs positive sizes".to_string());
    }
    Ok(original / compressed)
}

#[derive(Clone, Debug)]
pub struct ProcessInfo {
    pub id: String,
    pub rss_bytes: f64,
    /// 0 cached, 1 background, 2 service, 3 visible, 4 foreground.
    pub importance: f64,
}

fn process(id: &str, rss_bytes: f64, importance: f64) -> ProcessInfo {
    ProcessInfo {
        id: id.to_string(),
        rss_bytes,
        importance,
    }
}

/// Higher means kill sooner: less important classes first, then larger memory.
pub fn kill_score(process: &ProcessInfo) -> f64 {
    let importance = process.importance.round().clamp(0.0, 4.0);
    (4.0 - importance) * 1e12 + process.rss_bytes
}

/// Orders kills until `need_bytes` is freed. A process that would overshoot is
/// still included — the kernel cannot free half a process.
pub fn kill_order(processes: &[ProcessInfo], need_bytes: f64) -> Result<Vec<String>, String> {
    if need_bytes < 0.0 {
        return Err("a reclaim target cannot be negative".to_string());
    }
    if need_bytes == 0.0 {
        return Ok(Vec::new());
    }
    let mut ranked: Vec<&ProcessInfo> = processes.iter().collect();
    ranked.sort_by(|a, b| {
        kill_score(b)
            .partial_cmp(&kill_score(a))
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut killed = Vec::new();
    let mut freed = 0.0;
    for process in ranked {
        if freed >= need_bytes {
            break;
        }
        killed.push(process.id.clone());
        freed += process.rss_bytes.max(0.0);
    }
    Ok(killed)
}

/// Total memory accounted for by processes, for a usage bar.
pub fn resident_bytes(processes: &[ProcessInfo]) -> f64 {
    processes.iter().map(|process| process.rss_bytes.max(0.0)).sum()
}

pub struct MemoryCleanerApp;

impl crate::AppFeature for MemoryCleanerApp {
    fn id(&self) -> u32 {
        43
    }
    fn key(&self) -> &'static str {
        "memory-cleaner"
    }
    fn name(&self) -> &'static str {
        "Memory Cleaner"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "planEviction",
            "reclaimableBytes",
            "availableBytes",
            "pressureLevel",
            "compressionRatio",
            "compressionGainPercent",
            "killOrder",
            "residentBytes",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Eviction and kill ordering are real; the host frees memory and kills processes."
    }
    fn run(&self, c: &mut Checks) {
        let caches = vec![
            cache("a", 100.0, 300.0, false),
            cache("b", 200.0, 100.0, false),
            cache("c", 400.0, 200.0, true),
            cache("d", 50.0, 400.0, false),
        ];
        let names = |plan: &EvictionPlan| plan.evicted.join(",");
        let plan = plan_eviction(&caches, 250.0).unwrap_or(EvictionPlan {
            evicted: vec![],
            freed: 0.0,
            satisfied: false,
        });
        c.eq_str(
            "the least recently used caches are evicted first",
            &names(&plan),
            "b,a",
        );
        c.close("eviction may overshoot the target", plan.freed, 300.0, 1e-9);
        c.ok("the target was met", plan.satisfied);
        let unreachable = plan_eviction(&caches, 1000.0).unwrap();
        c.ok("an unreachable target is reported honestly", !unreachable.satisfied);
        c.close("only unpinned bytes count", unreachable.freed, 350.0, 1e-9);
        let zero = plan_eviction(&caches, 0.0).unwrap();
        c.ok(
            "a zero target needs no eviction",
            zero.evicted.is_empty() && zero.freed == 0.0 && zero.satisfied,
        );
        c.ok(
            "nothing to evict cannot meet a target",
            !plan_eviction(&[], 10.0).unwrap().satisfied,
        );
        c.ok(
            "a pinned entry is never evicted",
            plan_eviction(&[cache("p", 500.0, 0.0, true)], 1.0).unwrap().evicted.is_empty(),
        );
        // Ties are broken by id so the plan is reproducible.
        c.eq_str(
            "equal ages evict in id order",
            &names(&plan_eviction(&[cache("z", 10.0, 5.0, false), cache("y", 10.0, 5.0, false)], 5.0).unwrap()),
            "y",
        );
        c.ok("a negative target is rejected", plan_eviction(&caches, -1.0).is_err());
        c.ok(
            "a negative cache size is rejected",
            plan_eviction(&[cache("x", -1.0, 0.0, false)], 1.0).is_err(),
        );

        c.close("pinned bytes are excluded from reclaimable", reclaimable_bytes(&caches), 350.0, 1e-9);
        c.close("free and reclaimable add up", available_bytes(200.0, 300.0), 500.0, 1e-9);
        c.eq_str("under five percent is critical", pressure_level(300.0, 8000.0).unwrap(), "critical");
        c.eq_str("under fifteen percent is moderate", pressure_level(1000.0, 8000.0).unwrap(), "moderate");
        c.eq_str("half free is normal", pressure_level(4000.0, 8000.0).unwrap(), "normal");
        c.eq_str(
            "exactly five percent is the moderate boundary",
            pressure_level(400.0, 8000.0).unwrap(),
            "moderate",
        );
        c.eq_str(
            "pressure is stable",
            pressure_level(400.0, 8000.0).unwrap(),
            pressure_level(400.0, 8000.0).unwrap(),
        );
        c.ok("a zero total is rejected", pressure_level(1.0, 0.0).is_err());
        c.ok("negative available memory is rejected", pressure_level(-1.0, 100.0).is_err());

        c.close("four to one compresses to a quarter", compression_ratio(1000.0, 250.0).unwrap(), 4.0, 1e-9);
        c.close("and saves three quarters", compression_gain_percent(1000.0, 250.0).unwrap(), 75.0, 1e-9);
        c.close("nothing compresses to nothing", compression_gain_percent(0.0, 0.0).unwrap(), 0.0, 1e-9);
        c.close("no compression is no gain", compression_gain_percent(1000.0, 1000.0).unwrap(), 0.0, 1e-9);
        c.ok("a zero original cannot be a ratio", compression_ratio(0.0, 10.0).is_err());
        c.ok("a negative size is rejected", compression_gain_percent(-1.0, 0.0).is_err());

        let processes = vec![
            process("foreground", 500.0, 4.0),
            process("service", 300.0, 2.0),
            process("cached", 100.0, 0.0),
            process("background", 50.0, 1.0),
        ];
        let order = |need: f64| kill_order(&processes, need).unwrap().join(",");
        c.eq_str(
            "a cached process is killed first and can satisfy the target alone",
            &order(100.0),
            "cached",
        );
        c.eq_str(
            "the next least important process follows",
            &order(120.0),
            "cached,background",
        );
        c.eq_str(
            "importance outranks size",
            &order(200.0),
            "cached,background,service",
        );
        c.eq_str("a zero target kills nothing", &order(0.0), "");
        c.eq_usize("no processes means nothing to kill", kill_order(&[], 100.0).unwrap().len(), 0);
        c.eq_usize("an impossible target takes everything", order(10_000.0).split(',').count(), 4);
        c.ok(
            "a cached process scores above a foreground one",
            kill_score(&processes[2]) > kill_score(&processes[0]),
        );
        // Two processes in the same class: the larger one frees more per kill.
        let same_class = vec![process("small", 10.0, 1.0), process("large", 500.0, 1.0)];
        c.eq_str(
            "within a class the larger process is chosen first",
            &kill_order(&same_class, 10.0).unwrap().join(","),
            "large",
        );
        c.close("resident totals add up", resident_bytes(&processes), 950.0, 1e-9);
        c.ok("a negative reclaim target is rejected", kill_order(&processes, -1.0).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::MemoryCleanerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
