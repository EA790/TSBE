//! Legacy engine, ported from `games/narrative/legacy.ts`.
//!
//! The dynasty outlives its rulers. Deeds add prestige; prestige and stored
//! ancestor traits pass to the heir with a decay per generation. The legacy
//! score is what the chronicle reads at the end of a run.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct Deed {
    pub id: String,
    pub label: String,
    pub prestige: f64,
    pub generation: u32,
}

#[derive(Clone, Debug)]
pub struct Ancestor {
    pub name: String,
    pub generation: u32,
    pub prestige: f64,
    pub traits: Vec<String>,
    pub reign_years: f64,
}

pub struct Dynasty {
    pub house: String,
    pub ancestors: Vec<Ancestor>,
    pub deeds: Vec<Deed>,
    generation: u32,
}

impl Dynasty {
    pub fn new(house: &str) -> Self {
        Dynasty {
            house: house.to_string(),
            ancestors: Vec::new(),
            deeds: Vec::new(),
            generation: 0,
        }
    }

    pub fn current_generation(&self) -> u32 {
        self.generation
    }

    /// Closes a reign and moves to the next generation.
    pub fn record_reign(&mut self, name: &str, reign_years: f64, traits: &[&str]) -> Ancestor {
        let prestige: f64 = self
            .deeds
            .iter()
            .filter(|deed| deed.generation == self.generation)
            .map(|deed| deed.prestige)
            .sum();
        let ancestor = Ancestor {
            name: name.to_string(),
            generation: self.generation,
            prestige,
            traits: traits.iter().map(|trait_name| (*trait_name).to_string()).collect(),
            reign_years: reign_years.max(0.0),
        };
        self.ancestors.push(ancestor.clone());
        self.generation += 1;
        ancestor
    }

    pub fn add_deed(&mut self, label: &str, prestige: f64) -> Deed {
        let deed = Deed {
            id: format!("deed-{}", self.deeds.len() + 1),
            label: label.to_string(),
            prestige: prestige.max(0.0).round(),
            generation: self.generation,
        };
        self.deeds.push(deed.clone());
        deed
    }

    /// Total prestige, decayed by 12% per generation since it was earned.
    pub fn prestige(&self) -> f64 {
        let mut total = 0.0;
        for deed in &self.deeds {
            let age = (self.generation - deed.generation) as i32;
            total += deed.prestige * 0.88_f64.powi(age.max(0));
        }
        (total * 100.0).round() / 100.0
    }

    /// Traits carried by the current generation, strongest memory first.
    pub fn inherited_traits(&self, limit: usize) -> Vec<String> {
        let mut scored: Vec<(String, f64)> = Vec::new();
        for ancestor in &self.ancestors {
            let weight = 1.0 / (1.0 + (self.generation - ancestor.generation) as f64);
            for trait_name in &ancestor.traits {
                if let Some(entry) = scored.iter_mut().find(|(name, _)| name == trait_name) {
                    entry.1 += weight;
                } else {
                    scored.push((trait_name.clone(), weight));
                }
            }
        }
        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored
            .into_iter()
            .take(limit)
            .map(|(trait_name, _)| trait_name)
            .collect()
    }

    /// 0..100 score shown in the end-of-run chronicle.
    pub fn legacy_score(&self) -> f64 {
        let reigns = self.ancestors.len() as f64;
        let years: f64 = self.ancestors.iter().map(|ancestor| ancestor.reign_years).sum();
        clamp((self.prestige() * 0.6 + reigns * 4.0 + years * 0.3).round(), 0.0, 100.0)
    }

    /// The ancestor a chronicler would name first.
    pub fn most_renowned(&self) -> Option<&Ancestor> {
        let mut best: Option<&Ancestor> = None;
        for ancestor in &self.ancestors {
            if best.map(|held| ancestor.prestige > held.prestige).unwrap_or(true) {
                best = Some(ancestor);
            }
        }
        best
    }
}

pub struct LegacyFeature;

impl Feature for LegacyFeature {
    fn key(&self) -> &'static str {
        "legacy"
    }

    fn name(&self) -> &'static str {
        "Legacy engine (dynasty)"
    }

    fn id(&self) -> u32 {
        14
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Dynasty.addDeed",
            "recordReign",
            "prestige",
            "inheritedTraits",
            "legacyScore",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut d = Dynasty::new("House of Ashur");
        c.eq_usize("starts at the founding generation", d.current_generation() as usize, 0);
        d.add_deed("built the great wall", 40.0);
        d.add_deed("won the salt war", 25.0);
        c.close("deeds add prestige", d.prestige(), 65.0, 1e-9);

        let founder = d.record_reign("Ashur", 31.0, &["builder", "stern"]);
        c.close("reign captures its generation prestige", founder.prestige, 65.0, 1e-9);
        c.eq_usize("generation advances", d.current_generation() as usize, 1);
        c.eq_str(
            "founder is remembered",
            d.most_renowned().map(|a| a.name.as_str()).unwrap_or(""),
            "Ashur",
        );

        c.close("old prestige decays", d.prestige(), 65.0 * 0.88, 1e-9);
        d.add_deed("founded a library", 30.0);
        c.close(
            "new deeds stack on the decayed total",
            d.prestige(),
            65.0 * 0.88 + 30.0,
            1e-9,
        );

        d.record_reign("Bel", 12.0, &["builder", "scholar"]);
        c.eq_str(
            "shared trait ranks first",
            d.inherited_traits(3).first().map(String::as_str).unwrap_or(""),
            "builder",
        );
        c.ok(
            "heir traits are remembered",
            d.inherited_traits(3).iter().any(|trait_name| trait_name == "scholar"),
        );
        c.eq_usize("trait limit is honoured", d.inherited_traits(1).len(), 1);

        let score = d.legacy_score();
        c.ok("legacy score is bounded", score > 0.0 && score <= 100.0);

        let mut quiet = Dynasty::new("House of Reed");
        quiet.record_reign("Reed", 60.0, &[]);
        c.ok("years alone count for something", quiet.legacy_score() > 0.0);

        let empty = Dynasty::new("Nameless");
        c.close("no history scores zero", empty.legacy_score(), 0.0, 1e-12);
        c.ok("no renowned ancestor yet", empty.most_renowned().is_none());
    }
}
