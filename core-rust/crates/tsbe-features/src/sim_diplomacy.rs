//! Diplomacy, ported from `games/sim/diplomacy.ts`.
//!
//! Relations are stored per direction, exactly as the TS map is: the two entries
//! are written together, and `drift` walks each once, which is what makes the
//! allied opinion hold rather than halve.

use std::collections::BTreeMap;

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Treaty {
    None,
    War,
    Truce,
    Trade,
    Alliance,
}

impl Treaty {
    pub fn as_str(self) -> &'static str {
        match self {
            Treaty::None => "none",
            Treaty::War => "war",
            Treaty::Truce => "truce",
            Treaty::Trade => "trade",
            Treaty::Alliance => "alliance",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Relation {
    pub opinion: f64,
    pub treaty: Treaty,
    pub truce_until: u64,
    pub casus_belli: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct DiplomaticAction {
    pub ok: bool,
    pub reason: Option<&'static str>,
    pub treaty: Treaty,
}

fn action(ok: bool, reason: Option<&'static str>, treaty: Treaty) -> DiplomaticAction {
    DiplomaticAction { ok, reason, treaty }
}

#[derive(Default)]
pub struct Diplomacy {
    relations: BTreeMap<(String, String), Relation>,
    /// Month counter; the TS constructor took a clock closure, this is its value.
    pub clock: u64,
}

impl Diplomacy {
    pub fn new() -> Diplomacy {
        Diplomacy::default()
    }

    fn key(a: &str, b: &str) -> (String, String) {
        (a.to_string(), b.to_string())
    }

    pub fn init(&mut self, a: &str, b: &str, opinion: f64) {
        let relation = Relation {
            opinion,
            treaty: Treaty::None,
            truce_until: 0,
            casus_belli: Vec::new(),
        };
        self.relations.insert(Self::key(a, b), relation.clone());
        self.relations.insert(Self::key(b, a), relation);
    }

    pub fn relation(&self, a: &str, b: &str) -> Result<&Relation, String> {
        self.relations
            .get(&Self::key(a, b))
            .ok_or_else(|| format!("no relations between {a} and {b}"))
    }

    fn relation_mut(&mut self, a: &str, b: &str) -> Result<&mut Relation, String> {
        self.relations
            .get_mut(&Self::key(a, b))
            .ok_or_else(|| format!("no relations between {a} and {b}"))
    }

    fn both<F>(&mut self, a: &str, b: &str, mut patch: F) -> Result<(), String>
    where
        F: FnMut(&mut Relation),
    {
        patch(self.relation_mut(a, b)?);
        patch(self.relation_mut(b, a)?);
        Ok(())
    }

    pub fn adjust_opinion(&mut self, a: &str, b: &str, amount: f64) -> Result<(), String> {
        let opinion = clamp(self.relation(a, b)?.opinion + amount, -100.0, 100.0);
        self.both(a, b, |relation| relation.opinion = opinion)
    }

    pub fn add_casus_belli(&mut self, a: &str, b: &str, reason: &str) -> Result<(), String> {
        let relation = self.relation_mut(a, b)?;
        if !relation.casus_belli.iter().any(|existing| existing == reason) {
            relation.casus_belli.push(reason.to_string());
        }
        Ok(())
    }

    pub fn declare_war(&mut self, a: &str, b: &str) -> Result<DiplomaticAction, String> {
        let relation = self.relation(a, b)?;
        if relation.treaty == Treaty::Alliance {
            return Ok(action(false, Some("alliance"), relation.treaty));
        }
        if relation.treaty == Treaty::Truce && self.clock < relation.truce_until {
            return Ok(action(false, Some("truce"), relation.treaty));
        }
        self.both(a, b, |relation| {
            relation.treaty = Treaty::War;
            relation.casus_belli.clear();
        })?;
        self.adjust_opinion(a, b, -40.0)?;
        Ok(action(true, None, Treaty::War))
    }

    pub fn offer_peace(&mut self, a: &str, b: &str) -> Result<DiplomaticAction, String> {
        let relation = self.relation(a, b)?;
        if relation.treaty != Treaty::War {
            return Ok(action(false, Some("not at war"), relation.treaty));
        }
        let until = self.clock + 10;
        self.both(a, b, |relation| {
            relation.treaty = Treaty::Truce;
            relation.truce_until = until;
        })?;
        self.adjust_opinion(a, b, 10.0)?;
        Ok(action(true, None, Treaty::Truce))
    }

    pub fn alliance(&mut self, a: &str, b: &str) -> Result<DiplomaticAction, String> {
        let relation = self.relation(a, b)?;
        if relation.treaty == Treaty::War {
            return Ok(action(false, Some("at war"), relation.treaty));
        }
        if relation.opinion < 30.0 {
            return Ok(action(false, Some("insufficient trust"), relation.treaty));
        }
        self.both(a, b, |relation| relation.treaty = Treaty::Alliance)?;
        Ok(action(true, None, Treaty::Alliance))
    }

    pub fn trade_pact(&mut self, a: &str, b: &str) -> Result<DiplomaticAction, String> {
        let relation = self.relation(a, b)?;
        if relation.treaty == Treaty::War || relation.treaty == Treaty::Alliance {
            let reason = if relation.treaty == Treaty::War { "war" } else { "alliance" };
            return Ok(action(false, Some(reason), relation.treaty));
        }
        self.both(a, b, |relation| relation.treaty = Treaty::Trade)?;
        Ok(action(true, None, Treaty::Trade))
    }

    pub fn can_attack(&self, a: &str, b: &str) -> Result<bool, String> {
        let relation = self.relation(a, b)?;
        Ok(relation.treaty != Treaty::Alliance
            && !(relation.treaty == Treaty::Truce && self.clock < relation.truce_until))
    }

    /// Opinion drifts toward neutral, once per month. Alliances are exempt.
    pub fn drift(&mut self) {
        for relation in self.relations.values_mut() {
            if relation.treaty == Treaty::Alliance {
                continue;
            }
            if relation.opinion > 0.0 {
                relation.opinion = (relation.opinion - 0.5).max(0.0);
            } else if relation.opinion < 0.0 {
                relation.opinion = (relation.opinion + 0.5).min(0.0);
            }
        }
    }
}

pub struct DiplomacyFeature;

impl Feature for DiplomacyFeature {
    fn key(&self) -> &'static str {
        "diplomacy"
    }

    fn name(&self) -> &'static str {
        "Diplomacy system"
    }

    fn id(&self) -> u32 {
        41
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Diplomacy.init",
            "declareWar",
            "offerPeace",
            "alliance",
            "tradePact",
            "canAttack",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut dip = Diplomacy::new();
        dip.init("ashur", "uruk", 10.0);
        c.eq_str("starts at peace", dip.relation("ashur", "uruk").unwrap().treaty.as_str(), "none");
        c.ok("peace allows war", dip.can_attack("ashur", "uruk").unwrap());

        let war = dip.declare_war("ashur", "uruk").unwrap();
        c.ok("war can be declared", war.ok);
        c.eq_str("war is mutual", dip.relation("uruk", "ashur").unwrap().treaty.as_str(), "war");
        c.ok(
            "war damages opinion",
            dip.relation("ashur", "uruk").unwrap().opinion < 0.0,
        );

        let peace = dip.offer_peace("ashur", "uruk").unwrap();
        c.eq_str("peace starts a truce", peace.treaty.as_str(), "truce");
        c.ok("truce blocks war", !dip.can_attack("ashur", "uruk").unwrap());
        dip.clock = 11;
        c.ok("truce expires", dip.can_attack("ashur", "uruk").unwrap());

        dip.init("uruk", "nippur", 50.0);
        let ally = dip.alliance("uruk", "nippur").unwrap();
        c.ok("trusted neighbours can ally", ally.ok);
        c.ok("alliance blocks war", !dip.can_attack("nippur", "uruk").unwrap());
        c.eq_str(
            "war on an ally is refused",
            dip.declare_war("nippur", "uruk").unwrap().reason.unwrap_or(""),
            "alliance",
        );
        c.ok(
            "alliance already covers trade",
            !dip.trade_pact("nippur", "uruk").unwrap().ok,
        );

        dip.init("ashur", "nippur", 5.0);
        c.eq_str(
            "low opinion blocks alliance",
            dip.alliance("ashur", "nippur").unwrap().reason.unwrap_or(""),
            "insufficient trust",
        );
        c.eq_str(
            "trade pacts are easy",
            dip.trade_pact("ashur", "nippur").unwrap().treaty.as_str(),
            "trade",
        );
        c.ok("war tears up trade", dip.declare_war("ashur", "nippur").unwrap().ok);
        c.eq_str(
            "trade is replaced by war",
            dip.relation("ashur", "nippur").unwrap().treaty.as_str(),
            "war",
        );

        let before = dip.relation("ashur", "nippur").unwrap().opinion;
        dip.drift();
        c.ok(
            "opinion drifts toward neutral",
            dip.relation("ashur", "nippur").unwrap().opinion > before,
        );
        c.close(
            "allied opinion holds",
            dip.relation("uruk", "nippur").unwrap().opinion,
            50.0,
            1e-9,
        );

        dip.add_casus_belli("ashur", "uruk", "border raid").unwrap();
        c.ok(
            "casus belli is recorded",
            dip.relation("ashur", "uruk")
                .unwrap()
                .casus_belli
                .iter()
                .any(|reason| reason == "border raid"),
        );

        c.ok("unknown nation is rejected", dip.declare_war("ashur", "nowhere").is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_truce_expires_and_reopens_war() {
        let mut dip = Diplomacy::new();
        dip.init("a", "b", 0.0);
        dip.declare_war("a", "b").unwrap();
        dip.offer_peace("a", "b").unwrap();
        assert!(!dip.can_attack("a", "b").unwrap());
        dip.clock = 10;
        assert!(dip.can_attack("a", "b").unwrap());
    }
}
