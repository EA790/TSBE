//! Social memory, ported from `games/sim/socialMemory.ts`.
//!
//! Each memory decays by half-life, so a betrayal stays sharp for far longer than
//! a gift. Opinion is rounded to one decimal the way JS `Math.round` does it —
//! half up, not half away from zero — because the grudge threshold is a
//! comparison, not a display value.

use std::collections::BTreeMap;

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryKind {
    Gift,
    Aid,
    Marriage,
    Insult,
    Betrayal,
    War,
}

impl MemoryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MemoryKind::Gift => "gift",
            MemoryKind::Aid => "aid",
            MemoryKind::Marriage => "marriage",
            MemoryKind::Insult => "insult",
            MemoryKind::Betrayal => "betrayal",
            MemoryKind::War => "war",
        }
    }

    fn weight(self) -> f64 {
        match self {
            MemoryKind::Gift => 1.0,
            MemoryKind::Aid => 0.8,
            MemoryKind::Marriage => 1.4,
            MemoryKind::Insult => -1.2,
            MemoryKind::Betrayal => -3.0,
            MemoryKind::War => -2.2,
        }
    }

    fn half_life(self) -> f64 {
        match self {
            MemoryKind::Gift => 120.0,
            MemoryKind::Aid => 90.0,
            MemoryKind::Marriage => 400.0,
            MemoryKind::Insult => 160.0,
            MemoryKind::Betrayal => 600.0,
            MemoryKind::War => 300.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Memory {
    pub id: u32,
    pub kind: MemoryKind,
    pub intensity: f64,
    pub tick: f64,
}

impl Memory {
    /// Absolute weight after decay; used by both `dominant` and `prune`.
    fn value_at(&self, now: f64) -> f64 {
        let age = (now - self.tick).max(0.0);
        (self.kind.weight() * self.intensity * 0.5f64.powf(age / self.kind.half_life())).abs()
    }
}

/// JS `Math.round`: half-way values round toward positive infinity.
fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

#[derive(Default)]
pub struct SocialMemory {
    book: BTreeMap<(String, String), Vec<Memory>>,
    next: u32,
}

impl SocialMemory {
    pub fn new() -> SocialMemory {
        SocialMemory {
            next: 1,
            ..SocialMemory::default()
        }
    }

    pub fn remember(
        &mut self,
        from: &str,
        to: &str,
        kind: MemoryKind,
        intensity: f64,
        tick: f64,
    ) -> Result<Memory, String> {
        if from == to {
            return Err("a character cannot remember itself".into());
        }
        let memory = Memory {
            id: self.next,
            kind,
            intensity: clamp(intensity, 0.0, 5.0),
            tick,
        };
        self.next += 1;
        self.book
            .entry((from.to_string(), to.to_string()))
            .or_default()
            .push(memory.clone());
        Ok(memory)
    }

    pub fn opinion(&self, from: &str, to: &str, now: f64) -> f64 {
        let Some(list) = self.book.get(&(from.to_string(), to.to_string())) else {
            return 0.0;
        };
        let mut total = 0.0;
        for memory in list {
            let age = (now - memory.tick).max(0.0);
            let decay = 0.5f64.powf(age / memory.kind.half_life());
            total += memory.kind.weight() * memory.intensity * decay;
        }
        clamp(js_round(total * 10.0) / 10.0, -100.0, 100.0)
    }

    pub fn dominant(&self, from: &str, to: &str, now: f64) -> Option<&Memory> {
        let list = self.book.get(&(from.to_string(), to.to_string()))?;
        let mut best: Option<&Memory> = None;
        let mut best_value = 0.0;
        for memory in list {
            let value = memory.value_at(now);
            if value > best_value {
                best_value = value;
                best = Some(memory);
            }
        }
        best
    }

    pub fn holds_grudge(&self, from: &str, to: &str, now: f64) -> bool {
        self.opinion(from, to, now) <= -20.0
    }

    /// Drops memories fainter than `floor`; returns how many were removed.
    pub fn prune(&mut self, now: f64, floor: f64) -> usize {
        let mut removed = 0;
        let mut emptied = Vec::new();
        for (key, list) in &mut self.book {
            let before = list.len();
            list.retain(|memory| {
                let value = memory.value_at(now);
                value >= floor
            });
            removed += before - list.len();
            if list.is_empty() {
                emptied.push(key.clone());
            }
        }
        for key in emptied {
            self.book.remove(&key);
        }
        removed
    }

    pub fn count(&mut self, now: f64) -> usize {
        let total: usize = self.book.values().map(Vec::len).sum();
        // `prune` with a zero floor removes only values below zero, which cannot
        // happen, so this is the live count.
        total - self.prune(now, 0.0)
    }
}

pub struct SocialMemoryFeature;

impl Feature for SocialMemoryFeature {
    fn key(&self) -> &'static str {
        "social-memory"
    }

    fn name(&self) -> &'static str {
        "Social memory"
    }

    fn id(&self) -> u32 {
        20
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "SocialMemory.remember",
            "opinion",
            "holdsGrudge",
            "dominant",
            "prune",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut memory = SocialMemory::new();
        memory.remember("ada", "zoe", MemoryKind::Gift, 1.0, 0.0).unwrap();
        c.close("a gift warms opinion", memory.opinion("ada", "zoe", 0.0), 1.0, 1e-9);
        c.close("memory is asymmetric", memory.opinion("zoe", "ada", 0.0), 0.0, 0.0);

        memory.remember("ada", "zoe", MemoryKind::Betrayal, 5.0, 0.0).unwrap();
        memory.remember("ada", "zoe", MemoryKind::Betrayal, 5.0, 0.0).unwrap();
        c.ok(
            "betrayal outweighs a gift",
            memory.opinion("ada", "zoe", 0.0) < 0.0,
        );
        c.ok("repeated betrayal creates a grudge", memory.holds_grudge("ada", "zoe", 0.0));
        c.ok(
            "the other side has no grudge",
            !memory.holds_grudge("zoe", "ada", 0.0),
        );

        let later = memory.opinion("ada", "zoe", 1000.0);
        c.ok(
            "opinion recovers over time",
            later > memory.opinion("ada", "zoe", 0.0),
        );
        let mut fresh = SocialMemory::new();
        fresh.remember("a", "b", MemoryKind::Gift, 1.0, 0.0).unwrap();
        let mut old = SocialMemory::new();
        old.remember("a", "b", MemoryKind::Betrayal, 1.0, 0.0).unwrap();
        let gift_left = fresh.opinion("a", "b", 200.0) / fresh.opinion("a", "b", 0.0);
        let betrayal_left = old.opinion("a", "b", 200.0) / old.opinion("a", "b", 0.0);
        c.ok("betrayal decays more slowly", betrayal_left > gift_left);

        c.eq_str(
            "the strongest memory dominates",
            memory.dominant("ada", "zoe", 0.0).unwrap().kind.as_str(),
            "betrayal",
        );
        c.close("all memories are held", memory.count(0.0) as f64, 3.0, 0.0);
        c.ok("faint memories are pruned", memory.prune(100_000.0, 0.05) >= 1);
        c.ok(
            "opinion fades",
            memory.opinion("ada", "zoe", 100_000.0) < 1.0,
        );

        c.ok(
            "self-memory is rejected",
            memory.remember("ada", "ada", MemoryKind::Gift, 1.0, 0.0).is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decay_follows_the_half_life() {
        let mut memory = SocialMemory::new();
        memory.remember("a", "b", MemoryKind::Gift, 1.0, 0.0).unwrap();
        // A gift's half-life is 120 ticks, so half the opinion remains there.
        assert!((memory.opinion("a", "b", 120.0) - 0.5).abs() < 0.06);
    }
}
