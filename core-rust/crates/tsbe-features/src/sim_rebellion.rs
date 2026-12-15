//! Rebellion, ported from `games/sim/rebellion.ts`.
//!
//! Provinces rise once, when unrest crosses the threshold, and a crushed rising
//! spreads the grievance to its neighbours. Legitimacy softens a tax levy and
//! pays for it when a crackdown succeeds.

use tsbe_core::clamp;
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

pub const REVOLT_THRESHOLD: f64 = 60.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Province {
    pub id: String,
    pub population: i64,
    pub unrest: f64,
    pub rebellious: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rising {
    pub province: String,
    /// Non-integer because a partial force leaves a fractional remnant, exactly
    /// as the TS version does.
    pub strength: f64,
    pub leader: String,
    pub turn: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Suppression {
    pub crushed: bool,
    pub left: f64,
    pub legitimacy: f64,
}

pub struct Realm {
    pub legitimacy: f64,
    provinces: Vec<Province>,
    risings: Vec<Rising>,
    turn: u32,
    /// How much of a crushed province's unrest reaches its neighbours.
    pub contagion: f64,
}

impl Realm {
    pub fn new(legitimacy: f64) -> Realm {
        Realm {
            legitimacy: clamp01(legitimacy),
            provinces: Vec::new(),
            risings: Vec::new(),
            turn: 0,
            contagion: 0.15,
        }
    }

    pub fn add_province(&mut self, id: &str, population: f64, unrest: f64) -> Result<Province, String> {
        if self.provinces.iter().any(|province| province.id == id) {
            return Err(format!("duplicate province {id}"));
        }
        let province = Province {
            id: id.to_string(),
            population: (population.round() as i64).max(1),
            unrest: clamp(unrest, 0.0, 100.0),
            rebellious: false,
        };
        self.provinces.push(province.clone());
        Ok(province)
    }

    pub fn get(&self, id: &str) -> Option<&Province> {
        self.provinces.iter().find(|province| province.id == id)
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut Province> {
        self.provinces.iter_mut().find(|province| province.id == id)
    }

    pub fn all(&self) -> &[Province] {
        &self.provinces
    }

    pub fn active_risings(&self) -> &[Rising] {
        &self.risings
    }

    /// A tax levy. Legitimacy absorbs part of the resentment.
    pub fn levy_tax(&mut self, rate: f64) {
        let shock = clamp(rate, 0.0, 1.0) * 40.0 * (1.0 - self.legitimacy * 0.6);
        for province in &mut self.provinces {
            province.unrest = clamp(province.unrest + shock, 0.0, 100.0);
        }
    }

    /// Bread and games: direct relief.
    pub fn relieve(&mut self, amount: f64) {
        for province in &mut self.provinces {
            province.unrest = clamp(province.unrest - amount.max(0.0), 0.0, 100.0);
        }
    }

    /// Famine hits the least legitimate realms hardest.
    pub fn famine(&mut self, severity: f64) {
        for province in &mut self.provinces {
            province.unrest = clamp(
                province.unrest + severity.max(0.0) * (1.2 - self.legitimacy),
                0.0,
                100.0,
            );
        }
    }

    /// Advances one turn: provinces above the threshold rise, and existing
    /// risings grow with local unrest.
    pub fn tick(&mut self) -> Vec<Rising> {
        self.turn += 1;
        let mut spawned: Vec<String> = Vec::new();
        for province in &mut self.provinces {
            if province.unrest >= REVOLT_THRESHOLD && !province.rebellious {
                province.rebellious = true;
                spawned.push(province.id.clone());
                self.risings.push(Rising {
                    province: province.id.clone(),
                    strength: (province.population as f64 * (province.unrest / 100.0) * 0.4).round(),
                    leader: format!("Captain of {}", province.id),
                    turn: self.turn,
                });
            }
        }
        // Growth happens after recruiting, so a rising's first turn already
        // includes the unrest that spawned it — and the returned fresh list is
        // the grown object, not a snapshot taken before it.
        let unrest: Vec<(String, f64)> = self
            .provinces
            .iter()
            .map(|province| (province.id.clone(), province.unrest))
            .collect();
        for rising in &mut self.risings {
            if let Some((_, value)) = unrest.iter().find(|(id, _)| id == &rising.province) {
                rising.strength += (value * 2.0).round();
            }
        }
        spawned
            .iter()
            .filter_map(|id| self.risings.iter().find(|rising| &rising.province == id).cloned())
            .collect()
    }

    /// Sends troops. Returns whether the rising fell.
    pub fn suppress(&mut self, province_id: &str, force: f64) -> Result<Suppression, String> {
        if self.get(province_id).is_none() {
            return Err(format!("unknown province {province_id}"));
        }
        let Some(index) = self
            .risings
            .iter()
            .position(|rising| rising.province == province_id)
        else {
            return Ok(Suppression {
                crushed: false,
                left: 0.0,
                legitimacy: self.legitimacy,
            });
        };

        let spent = self.risings[index].strength.min(force.max(0.0));
        self.risings[index].strength -= spent;
        if self.risings[index].strength > 0.0 {
            let left = self.risings[index].strength;
            return Ok(Suppression {
                crushed: false,
                left,
                legitimacy: self.legitimacy,
            });
        }

        // A hard crackdown leaves a garrison and a grudge.
        let unrest = {
            let province = self.get_mut(province_id).expect("checked above");
            province.rebellious = false;
            province.unrest = clamp(province.unrest * 0.4, 0.0, 100.0);
            province.unrest
        };
        self.legitimacy = clamp01(self.legitimacy - 0.05);
        self.risings.remove(index);
        let spread = unrest * self.contagion;
        for province in &mut self.provinces {
            if province.id == province_id {
                continue;
            }
            province.unrest = clamp(province.unrest + spread, 0.0, 100.0);
        }
        Ok(Suppression {
            crushed: true,
            left: 0.0,
            legitimacy: self.legitimacy,
        })
    }

    /// A rival buys peace with reforms.
    pub fn reform(&mut self, amount: f64) {
        self.legitimacy = clamp01(self.legitimacy + amount);
        self.relieve(amount * 100.0);
    }
}

pub struct RebellionFeature;

impl Feature for RebellionFeature {
    fn key(&self) -> &'static str {
        "rebellion"
    }

    fn name(&self) -> &'static str {
        "Rebellion system"
    }

    fn id(&self) -> u32 {
        46
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Realm.levyTax",
            "famine",
            "relieve",
            "tick",
            "suppress",
            "reform",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut realm = Realm::new(0.5);
        realm.add_province("ashur", 1000.0, 0.0).unwrap();
        realm.add_province("uruk", 500.0, 10.0).unwrap();
        c.close(
            "starts calm",
            realm.get("ashur").map(|province| province.unrest).unwrap_or(-1.0),
            0.0,
            0.0,
        );

        realm.levy_tax(1.0);
        let after_tax = realm.get("ashur").unwrap().unrest;
        c.ok("tax raises unrest", after_tax > 20.0 && after_tax < 40.0);

        realm.relieve(10.0);
        c.ok(
            "relief lowers unrest",
            realm.get("ashur").unwrap().unrest < after_tax,
        );
        c.close("calm provinces do not rise", realm.tick().len() as f64, 0.0, 0.0);

        realm.famine(80.0);
        c.close("starving provinces rise", realm.tick().len() as f64, 2.0, 0.0);
        c.ok(
            "province is marked rebellious",
            realm.get("ashur").unwrap().rebellious,
        );
        let strength = realm
            .active_risings()
            .iter()
            .find(|rising| rising.province == "ashur")
            .map(|rising| rising.strength)
            .unwrap_or(0.0);
        c.ok("rising has strength", strength > 0.0);
        c.close("a province rises only once", realm.tick().len() as f64, 0.0, 0.0);

        let before = realm
            .active_risings()
            .iter()
            .find(|rising| rising.province == "ashur")
            .map(|rising| rising.strength)
            .unwrap_or(0.0);
        realm.tick();
        let after = realm
            .active_risings()
            .iter()
            .find(|rising| rising.province == "ashur")
            .map(|rising| rising.strength)
            .unwrap_or(0.0);
        c.ok("unrest feeds the rising", after > before);

        let partial = realm.suppress("ashur", 10.0).unwrap();
        c.ok("a small force is not enough", !partial.crushed && partial.left > 0.0);

        let enough = realm
            .active_risings()
            .iter()
            .find(|rising| rising.province == "ashur")
            .map(|rising| rising.strength)
            .unwrap_or(0.0);
        let result = realm.suppress("ashur", enough).unwrap();
        c.ok("sufficient force crushes the rising", result.crushed);
        c.ok(
            "province is pacified",
            !realm.get("ashur").unwrap().rebellious,
        );
        c.ok("crackdown costs legitimacy", result.legitimacy < 0.5);
        c.ok(
            "grievances spread to neighbours",
            realm.get("uruk").unwrap().unrest > 10.0,
        );

        let mut quiet = Realm::new(0.9);
        quiet.add_province("nineveh", 100.0, 0.0).unwrap();
        quiet.levy_tax(1.0);
        let legitimist = quiet.get("nineveh").unwrap().unrest;
        let mut tyrant = Realm::new(0.1);
        tyrant.add_province("nineveh", 100.0, 0.0).unwrap();
        tyrant.levy_tax(1.0);
        c.ok(
            "legitimacy softens taxes",
            tyrant.get("nineveh").unwrap().unrest > legitimist,
        );

        let mut reforms = Realm::new(0.5);
        reforms.reform(0.2);
        c.close("reform raises legitimacy", reforms.legitimacy, 0.7, 1e-12);

        c.ok("unknown province is rejected", realm.suppress("nowhere", 10.0).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crushed_rising_spreads_unrest() {
        let mut realm = Realm::new(0.5);
        realm.add_province("a", 1000.0, 90.0).unwrap();
        realm.add_province("b", 500.0, 0.0).unwrap();
        realm.tick();
        let strength = realm.active_risings()[0].strength;
        realm.suppress("a", strength).unwrap();
        assert!(realm.get("b").unwrap().unrest > 0.0);
    }
}
