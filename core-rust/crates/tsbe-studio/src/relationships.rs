//! relationships — affinity from remembered events, jealousy and dialogue tiers.
//!
//! Affinity is `base + sum(weight * 0.96^age_days) - jealousy`, clamped to
//! -100..=100. Memories decay but never disappear, so an old betrayal still
//! colours a relationship. Gifts to one NPC make every observer jealous in
//! proportion to how fond they already were; jealousy itself decays 10% per day.
//! Milestones are fixed thresholds and each unlocks one dialogue line.
//!
//! Simplified: no gossip network, no per-event cooldowns, one jealousy value per
//! NPC, and NPCs are numeric ids rather than authored characters.

use tsbe_core::feature::{Checks, Feature};

pub const MEMORY_DECAY: f64 = 0.96;
pub const MAX_MEMORIES: usize = 32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EventKind {
    Gift,
    Compliment,
    Insult,
    Quest,
    Date,
    Betrayal,
}

impl EventKind {
    pub fn weight(self) -> f64 {
        match self {
            EventKind::Gift => 8.0,
            EventKind::Compliment => 5.0,
            EventKind::Insult => -12.0,
            EventKind::Quest => 15.0,
            EventKind::Date => 20.0,
            EventKind::Betrayal => -40.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub kind: EventKind,
    pub weight: f64,
    pub day: f64,
}

#[derive(Clone, Debug)]
pub struct Relationship {
    pub npc: u32,
    pub base: f64,
    pub memories: Vec<Memory>,
    pub jealousy: f64,
}

impl Relationship {
    pub fn new(npc: u32) -> Self {
        Relationship { npc, base: 0.0, memories: Vec::new(), jealousy: 0.0 }
    }

    /// Decayed sum of memories minus current jealousy, clamped to -100..=100.
    pub fn affinity(&self, day: f64) -> f64 {
        let remembered: f64 = self
            .memories
            .iter()
            .map(|m| m.weight * MEMORY_DECAY.powf((day - m.day).max(0.0)))
            .sum();
        (self.base + remembered - self.jealousy).clamp(-100.0, 100.0)
    }

    pub fn remember(&mut self, kind: EventKind, day: f64) {
        self.memories.push(Memory { kind, weight: kind.weight(), day });
        if self.memories.len() > MAX_MEMORIES {
            self.memories.remove(0);
        }
    }

    pub fn add_jealousy(&mut self, amount: f64) -> f64 {
        self.jealousy = (self.jealousy + amount.max(0.0)).clamp(0.0, 100.0);
        self.jealousy
    }

    pub fn decay_jealousy(&mut self, days: f64) {
        self.jealousy *= 0.9_f64.powf(days.max(0.0));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Milestone {
    Hostile,
    Stranger,
    Acquaintance,
    Friend,
    Close,
    Romance,
}

pub fn milestone_for(affinity: f64) -> Milestone {
    if affinity <= -40.0 {
        Milestone::Hostile
    } else if affinity >= 80.0 {
        Milestone::Romance
    } else if affinity >= 55.0 {
        Milestone::Close
    } else if affinity >= 30.0 {
        Milestone::Friend
    } else if affinity >= 10.0 {
        Milestone::Acquaintance
    } else {
        Milestone::Stranger
    }
}

pub fn dialogue_for(milestone: Milestone) -> &'static str {
    match milestone {
        Milestone::Hostile => "Leave me alone.",
        Milestone::Stranger => "Hello there.",
        Milestone::Acquaintance => "Nice to see you.",
        Milestone::Friend => "Want to hang out?",
        Milestone::Close => "I trust you with anything.",
        Milestone::Romance => "I love you.",
    }
}

#[derive(Clone, Debug, Default)]
pub struct RelationBook {
    pub day: f64,
    pub rels: Vec<Relationship>,
}

impl RelationBook {
    pub fn new() -> Self {
        RelationBook::default()
    }

    pub fn entry(&mut self, npc: u32) -> &mut Relationship {
        if let Some(index) = self.rels.iter().position(|r| r.npc == npc) {
            &mut self.rels[index]
        } else {
            self.rels.push(Relationship::new(npc));
            self.rels.last_mut().expect("just pushed")
        }
    }

    pub fn affinity(&mut self, npc: u32) -> f64 {
        let day = self.day;
        self.entry(npc).affinity(day)
    }

    pub fn apply(&mut self, npc: u32, kind: EventKind) -> f64 {
        let day = self.day;
        let rel = self.entry(npc);
        rel.remember(kind, day);
        rel.affinity(day)
    }

    /// Gifts the target and makes observers jealous. The jealousy bump grows with
    /// the observer's current positive affinity: 4 + 12 * closeness.
    pub fn gift_to(&mut self, target: u32, observers: &[u32]) -> f64 {
        let day = self.day;
        for npc in observers {
            if *npc == target {
                continue;
            }
            let closeness = (self.entry(*npc).affinity(day).max(0.0) / 100.0).min(1.0);
            self.entry(*npc).add_jealousy(4.0 + 12.0 * closeness);
        }
        self.apply(target, EventKind::Gift)
    }

    pub fn advance_days(&mut self, days: f64) {
        let dt = days.max(0.0);
        for rel in &mut self.rels {
            rel.decay_jealousy(dt);
        }
        self.day += dt;
    }

    pub fn milestone(&mut self, npc: u32) -> Milestone {
        let day = self.day;
        milestone_for(self.entry(npc).affinity(day))
    }

    pub fn dialogue(&mut self, npc: u32) -> &'static str {
        dialogue_for(self.milestone(npc))
    }
}

pub struct RelationshipsFeature;

impl Feature for RelationshipsFeature {
    fn key(&self) -> &'static str {
        "studio.p7.relationships"
    }
    fn name(&self) -> &'static str {
        "Relationships"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        c.eq_usize("a gift adds eight affinity", {
            let mut book = RelationBook::new();
            book.apply(1, EventKind::Gift);
            book.affinity(1) as usize
        }, 8);
        c.ok("gifts are positive", EventKind::Gift.weight() > 0.0);
        c.ok("insults are negative", EventKind::Insult.weight() < 0.0);

        let mut book = RelationBook::new();
        book.apply(1, EventKind::Gift);
        let after_gift = book.affinity(1);
        book.apply(1, EventKind::Insult);
        c.ok("an insult outweighs a gift", book.affinity(1) < after_gift);
        for _ in 0..20 {
            book.apply(1, EventKind::Betrayal);
        }
        c.close("affinity clamps at -100", book.affinity(1), -100.0, 1e-9);
        c.eq_str("a clamps milestone is hostile", dialogue_for(book.milestone(1)), "Leave me alone.");

        let mut decay = Relationship::new(2);
        decay.remember(EventKind::Gift, 0.0);
        let fresh = decay.affinity(0.0);
        let old = decay.affinity(10.0);
        c.ok("memories fade with age", old < fresh && old > 0.0);
        c.close(
            "memory decay is closed form",
            old,
            8.0 * 0.96_f64.powi(10),
            1e-9,
        );

        c.eq_str("10 affinity is an acquaintance", dialogue_for(milestone_for(10.0)), "Nice to see you.");
        c.eq_str("30 affinity is a friend", dialogue_for(milestone_for(30.0)), "Want to hang out?");
        c.eq_str("55 affinity is close", dialogue_for(milestone_for(55.0)), "I trust you with anything.");
        c.eq_str("80 affinity is romance", dialogue_for(milestone_for(80.0)), "I love you.");
        c.eq_str("thresholds are inclusive", dialogue_for(milestone_for(29.99)), "Nice to see you.");
        c.eq_str("negative affinity is hostile", dialogue_for(milestone_for(-40.0)), "Leave me alone.");

        let mut social = RelationBook::new();
        social.apply(2, EventKind::Quest);
        social.apply(2, EventKind::Quest);
        let before = social.affinity(2);
        social.gift_to(1, &[2]);
        c.ok("a rival's gift provokes jealousy", social.affinity(2) < before);
        c.ok("jealousy is recorded", social.entry(2).jealousy > 0.0);
        let jealous = social.entry(2).jealousy;
        social.advance_days(5.0);
        c.ok("jealousy cools over days", social.entry(2).jealousy < jealous);
        c.eq_str("the recipient still warms", dialogue_for(social.milestone(1)), "Hello there.");

        let mut betrayal = RelationBook::new();
        for _ in 0..2 {
            betrayal.apply(3, EventKind::Quest);
        }
        c.eq_str("quests make a friend", dialogue_for(betrayal.milestone(3)), "Want to hang out?");
        betrayal.apply(3, EventKind::Betrayal);
        c.ok("betrayal drops the tier", betrayal.milestone(3) != Milestone::Friend);

        let mut a = RelationBook::new();
        let mut b = RelationBook::new();
        for kind in [EventKind::Gift, EventKind::Quest, EventKind::Date] {
            a.apply(4, kind);
            b.apply(4, kind);
        }
        c.close("event sequences replay identically", a.affinity(4), b.affinity(4), 1e-12);
        c.eq_usize("each npc has one relationship", a.rels.len(), 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&RelationshipsFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 8);
    }

    #[test]
    fn memory_decay_matches_the_formula() {
        let mut rel = Relationship::new(1);
        rel.remember(EventKind::Quest, 0.0);
        assert!((rel.affinity(0.0) - 15.0).abs() < 1e-12);
        assert!((rel.affinity(5.0) - 15.0 * 0.96_f64.powi(5)).abs() < 1e-12);
        rel.decay_jealousy(1.0);
        assert_eq!(rel.jealousy, 0.0);
    }

    #[test]
    fn milestones_do_not_overlap() {
        assert_eq!(milestone_for(-100.0), Milestone::Hostile);
        assert_eq!(milestone_for(9.99), Milestone::Stranger);
        assert_eq!(milestone_for(10.0), Milestone::Acquaintance);
        assert_eq!(milestone_for(30.0), Milestone::Friend);
        assert_eq!(milestone_for(55.0), Milestone::Close);
        assert_eq!(milestone_for(79.99), Milestone::Close);
        assert_eq!(milestone_for(80.0), Milestone::Romance);
    }

    #[test]
    fn jealousy_scales_with_closeness_and_fades() {
        let mut book = RelationBook::new();
        for _ in 0..2 {
            book.apply(2, EventKind::Quest);
        }
        let before = book.affinity(2);
        book.gift_to(1, &[2]);
        let jealousy = book.entry(2).jealousy;
        assert!((jealousy - 7.6).abs() < 1e-9);
        assert!(book.affinity(2) < before);
        book.advance_days(1.0);
        assert!((book.entry(2).jealousy - jealousy * 0.9).abs() < 1e-9);
    }
}
