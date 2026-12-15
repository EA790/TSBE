//! Dynasty succession, ported from `games/sim/succession.ts`.
//!
//! The law decides the ranking, and the ranking decides the crisis: a minor, a
//! weak claim, or a near-tied election all count. Partition reports how many
//! junior heirs take a share.

use std::cmp::Ordering;

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

pub const ADULT_AGE: i32 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuccessionLaw {
    Primogeniture,
    Elective,
    Partition,
    Tanistry,
}

impl SuccessionLaw {
    pub fn as_str(self) -> &'static str {
        match self {
            SuccessionLaw::Primogeniture => "primogeniture",
            SuccessionLaw::Elective => "elective",
            SuccessionLaw::Partition => "partition",
            SuccessionLaw::Tanistry => "tanistry",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heir {
    pub id: String,
    pub name: String,
    pub age: i32,
    pub legitimacy: f64,
    pub support: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SuccessionResult {
    pub heir: Option<Heir>,
    pub method: SuccessionLaw,
    pub regency: bool,
    pub crisis: bool,
    pub portions: usize,
    pub reason: String,
}

pub struct Succession {
    pub heirs: Vec<Heir>,
    pub law: SuccessionLaw,
}

impl Succession {
    pub fn new(law: SuccessionLaw) -> Succession {
        Succession {
            heirs: Vec::new(),
            law,
        }
    }

    pub fn add(&mut self, heir: Heir) -> Result<Heir, String> {
        if self.heirs.iter().any(|existing| existing.id == heir.id) {
            return Err(format!("duplicate heir {}", heir.id));
        }
        let stored = Heir {
            age: heir.age.max(0),
            legitimacy: clamp01(heir.legitimacy),
            support: clamp01(heir.support),
            ..heir
        };
        self.heirs.push(stored.clone());
        Ok(stored)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.heirs.len();
        self.heirs.retain(|heir| heir.id != id);
        self.heirs.len() != before
    }

    /// Ordered claim, best first for the current law. Ties fall through to age
    /// then id, so the order never depends on insertion order.
    pub fn ranking(&self) -> Vec<Heir> {
        let mut list = self.heirs.clone();
        match self.law {
            SuccessionLaw::Elective => list.sort_by(|a, b| {
                b.support
                    .partial_cmp(&a.support)
                    .unwrap_or(Ordering::Equal)
                    .then(b.age.cmp(&a.age))
                    .then_with(|| a.id.cmp(&b.id))
            }),
            SuccessionLaw::Tanistry => list.sort_by(|a, b| {
                let a_score = a.support * 0.7 + a.legitimacy * 0.3;
                let b_score = b.support * 0.7 + b.legitimacy * 0.3;
                b_score
                    .partial_cmp(&a_score)
                    .unwrap_or(Ordering::Equal)
                    .then(b.age.cmp(&a.age))
                    .then_with(|| a.id.cmp(&b.id))
            }),
            SuccessionLaw::Primogeniture | SuccessionLaw::Partition => list.sort_by(|a, b| {
                b.age
                    .cmp(&a.age)
                    .then(
                        b.legitimacy
                            .partial_cmp(&a.legitimacy)
                            .unwrap_or(Ordering::Equal),
                    )
                    .then_with(|| a.id.cmp(&b.id))
            }),
        }
        list
    }

    pub fn determine(&self) -> SuccessionResult {
        let ranking = self.ranking();
        let Some(heir) = ranking.first() else {
            return SuccessionResult {
                heir: None,
                method: self.law,
                regency: false,
                crisis: true,
                portions: 0,
                reason: "no heirs remain".into(),
            };
        };
        let regency = heir.age < ADULT_AGE;
        let contested = match self.law {
            SuccessionLaw::Elective | SuccessionLaw::Tanistry => ranking
                .get(1)
                .is_some_and(|runner_up| (heir.support - runner_up.support).abs() < 0.05),
            _ => false,
        };
        let crisis = regency || heir.legitimacy < 0.4 || contested;
        let portions = if self.law == SuccessionLaw::Partition {
            ranking.len() - 1
        } else {
            0
        };
        let reason = if regency {
            format!("{} is a minor; a regency rules", heir.name)
        } else if contested {
            "the claim is contested".to_string()
        } else if heir.legitimacy < 0.4 {
            "the claim is weak".to_string()
        } else {
            format!("{} succeeds without dispute", heir.name)
        };
        SuccessionResult {
            heir: Some(heir.clone()),
            method: self.law,
            regency,
            crisis,
            portions,
            reason,
        }
    }

    pub fn extinct(&self) -> bool {
        self.heirs.is_empty()
    }
}

fn heir(id: &str, name: &str, age: i32, legitimacy: f64, support: f64) -> Heir {
    Heir {
        id: id.to_string(),
        name: name.to_string(),
        age,
        legitimacy,
        support,
    }
}

pub struct SuccessionFeature;

impl Feature for SuccessionFeature {
    fn key(&self) -> &'static str {
        "succession"
    }

    fn name(&self) -> &'static str {
        "Dynasty succession"
    }

    fn id(&self) -> u32 {
        45
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Succession.add", "determine", "ranking", "remove"]
    }

    fn run(&self, c: &mut Checks) {
        let eldest = heir("a", "Ashur", 30, 0.9, 0.3);
        let popular = heir("b", "Bel", 22, 0.8, 0.9);
        let child = heir("c", "Nabu", 12, 0.6, 0.1);

        let mut realm = Succession::new(SuccessionLaw::Primogeniture);
        realm.add(eldest.clone()).unwrap();
        realm.add(popular).unwrap();
        realm.add(child.clone()).unwrap();
        let crown = realm.determine();
        c.eq_str("primogeniture crowns the eldest", crown.heir.as_ref().unwrap().id.as_str(), "a");
        c.ok("an adult heir needs no regency", !crown.regency);
        c.ok("a strong claim is not a crisis", !crown.crisis);
        c.close("primogeniture does not divide", crown.portions as f64, 0.0, 0.0);

        realm.law = SuccessionLaw::Elective;
        c.eq_str(
            "elective crowns the best supported",
            realm.determine().heir.as_ref().unwrap().id.as_str(),
            "b",
        );
        c.eq_str("law is remembered", realm.law.as_str(), "elective");

        realm.law = SuccessionLaw::Partition;
        let split = realm.determine();
        c.eq_str(
            "partition keeps the eldest as primary",
            split.heir.as_ref().unwrap().id.as_str(),
            "a",
        );
        c.close("junior heirs receive portions", split.portions as f64, 2.0, 0.0);

        realm.law = SuccessionLaw::Tanistry;
        c.ok("tanistry picks a candidate", realm.determine().heir.is_some());

        realm.remove("a");
        realm.remove("b");
        realm.law = SuccessionLaw::Primogeniture;
        let minor = realm.determine();
        c.eq_str("the last heir inherits", minor.heir.as_ref().unwrap().id.as_str(), "c");
        c.ok("a minor needs a regency", minor.regency);
        c.ok("a minor alone is a crisis", minor.crisis);

        let mut weak = Succession::new(SuccessionLaw::Primogeniture);
        weak.add(heir("w", "Weak", 40, 0.2, 0.5)).unwrap();
        c.ok("a weak claim is a crisis", weak.determine().crisis);

        let mut tied = Succession::new(SuccessionLaw::Elective);
        tied.add(heir("x", "X", 30, 0.8, 0.6)).unwrap();
        tied.add(heir("y", "Y", 28, 0.8, 0.58)).unwrap();
        c.ok("a close election is contested", tied.determine().crisis);

        let empty = Succession::new(SuccessionLaw::Primogeniture);
        c.ok("no heirs means no crown", empty.determine().heir.is_none());
        c.ok("an empty dynasty is extinct", empty.extinct());
        c.ok("removing an unknown heir is harmless", !realm.remove("ghost"));

        c.ok("duplicate heirs are rejected", realm.add(child).is_err());
        c.close(
            "heir stats are stored",
            realm.heirs[0].legitimacy,
            0.6,
            1e-12,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partition_divides_among_the_rest() {
        let mut realm = Succession::new(SuccessionLaw::Partition);
        realm.add(heir("a", "A", 40, 0.9, 0.5)).unwrap();
        realm.add(heir("b", "B", 30, 0.9, 0.5)).unwrap();
        realm.add(heir("c", "C", 20, 0.9, 0.5)).unwrap();
        assert_eq!(realm.determine().portions, 2);
    }
}
