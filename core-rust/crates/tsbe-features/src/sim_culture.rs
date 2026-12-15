//! Cultural evolution, ported from `games/sim/culture.ts`.
//!
//! Contact pulls each axis toward the midpoint in proportion to how open each
//! side is, then lets traits diffuse only as far as the receiver accepts them.

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

pub const AXES: [&str; 5] = ["tradition", "innovation", "martial", "mercantile", "pluralism"];

#[derive(Clone, Debug)]
pub struct CultureValues {
    pub tradition: f64,
    pub innovation: f64,
    pub martial: f64,
    pub mercantile: f64,
    pub pluralism: f64,
}

impl Default for CultureValues {
    fn default() -> CultureValues {
        CultureValues {
            tradition: 0.5,
            innovation: 0.5,
            martial: 0.5,
            mercantile: 0.5,
            pluralism: 0.5,
        }
    }
}

impl CultureValues {
    pub fn with(mut self, axis: &str, value: f64) -> CultureValues {
        self.set(axis, value);
        self
    }

    pub fn get(&self, axis: &str) -> f64 {
        match axis {
            "tradition" => self.tradition,
            "innovation" => self.innovation,
            "martial" => self.martial,
            "mercantile" => self.mercantile,
            "pluralism" => self.pluralism,
            _ => 0.0,
        }
    }

    pub fn set(&mut self, axis: &str, value: f64) {
        match axis {
            "tradition" => self.tradition = value,
            "innovation" => self.innovation = value,
            "martial" => self.martial = value,
            "mercantile" => self.mercantile = value,
            "pluralism" => self.pluralism = value,
            _ => {}
        }
    }
}

#[derive(Clone, Debug)]
pub struct CulturalTrait {
    pub id: String,
    pub name: String,
    pub resistance: f64,
    pub origin: String,
}

#[derive(Clone, Debug)]
pub struct CultureState {
    pub id: String,
    pub values: CultureValues,
    pub openness: f64,
    pub traits: Vec<(String, f64)>,
}

impl CultureState {
    pub fn trait_level(&self, trait_id: &str) -> f64 {
        self.traits
            .iter()
            .find(|(id, _)| id == trait_id)
            .map(|(_, level)| *level)
            .unwrap_or(0.0)
    }

    fn set_trait(&mut self, trait_id: &str, level: f64) {
        if let Some((_, current)) = self.traits.iter_mut().find(|(id, _)| id == trait_id) {
            *current = level;
        } else {
            self.traits.push((trait_id.to_string(), level));
        }
    }
}

#[derive(Default)]
pub struct CultureSim {
    pub cultures: Vec<CultureState>,
    traits: Vec<CulturalTrait>,
}

impl CultureSim {
    pub fn new() -> CultureSim {
        CultureSim::default()
    }

    fn culture(&self, id: &str) -> Option<&CultureState> {
        self.cultures.iter().find(|culture| culture.id == id)
    }

    fn culture_mut(&mut self, id: &str) -> Option<&mut CultureState> {
        self.cultures.iter_mut().find(|culture| culture.id == id)
    }

    pub fn define_trait(&mut self, trait_: CulturalTrait) -> CulturalTrait {
        self.traits.retain(|existing| existing.id != trait_.id);
        self.traits.push(trait_.clone());
        trait_
    }

    pub fn create(
        &mut self,
        id: &str,
        values: CultureValues,
        openness: f64,
    ) -> Result<CultureState, String> {
        if self.culture(id).is_some() {
            return Err(format!("duplicate culture {id}"));
        }
        let mut values = values;
        for axis in AXES {
            values.set(axis, clamp01(values.get(axis)));
        }
        let state = CultureState {
            id: id.to_string(),
            values,
            openness: clamp01(openness),
            traits: Vec::new(),
        };
        self.cultures.push(state.clone());
        Ok(state)
    }

    pub fn learn(&mut self, culture_id: &str, trait_id: &str, amount: f64) -> Result<f64, String> {
        let culture = self
            .culture(culture_id)
            .ok_or_else(|| format!("unknown culture {culture_id}"))?;
        let trait_ = self
            .traits
            .iter()
            .find(|trait_| trait_.id == trait_id)
            .ok_or_else(|| format!("unknown trait {trait_id}"))?;
        let resistance = clamp01(trait_.resistance) * (1.0 - culture.openness * 0.6);
        let adopted = clamp01(culture.trait_level(trait_id) + amount * (1.0 - resistance));
        if let Some(culture) = self.culture_mut(culture_id) {
            culture.set_trait(trait_id, adopted);
        }
        Ok(adopted)
    }

    /// Two cultures in contact converge, and traits diffuse toward the receiver.
    pub fn contact(&mut self, a_id: &str, b_id: &str, intensity: f64) -> Result<(), String> {
        let a_index = self
            .cultures
            .iter()
            .position(|culture| culture.id == a_id)
            .ok_or_else(|| "contact needs two known cultures".to_string())?;
        let b_index = self
            .cultures
            .iter()
            .position(|culture| culture.id == b_id)
            .ok_or_else(|| "contact needs two known cultures".to_string())?;
        let k = clamp01(intensity);
        let a_openness = self.cultures[a_index].openness;
        let b_openness = self.cultures[b_index].openness;

        for axis in AXES {
            let a_value = self.cultures[a_index].values.get(axis);
            let b_value = self.cultures[b_index].values.get(axis);
            let mid = (a_value + b_value) / 2.0;
            let pull_a = k * a_openness;
            let pull_b = k * b_openness;
            self.cultures[a_index]
                .values
                .set(axis, clamp01(a_value + (mid - a_value) * pull_a));
            self.cultures[b_index]
                .values
                .set(axis, clamp01(b_value + (mid - b_value) * pull_b));
        }

        self.diffuse(a_index, b_index, k);
        self.diffuse(b_index, a_index, k);
        Ok(())
    }

    fn diffuse(&mut self, source: usize, receiver: usize, k: f64) {
        let openness = self.cultures[receiver].openness;
        let candidates: Vec<(String, f64, f64)> = self.cultures[source]
            .traits
            .iter()
            .filter(|(_, level)| *level >= 0.4)
            .filter_map(|(id, level)| {
                self.traits
                    .iter()
                    .find(|trait_| &trait_.id == id)
                    .map(|trait_| (id.clone(), *level, trait_.resistance))
            })
            .collect();
        for (id, level, resistance) in candidates {
            let share = level * k * openness * (1.0 - resistance * 0.8);
            if share <= 0.0 {
                continue;
            }
            // Same formula as `learn`: resistance is softened by the receiver's
            // openness, then clamped, and the transfer is the doubled share.
            let resistance = clamp01(resistance) * (1.0 - openness * 0.6);
            let current = self.cultures[receiver].trait_level(&id);
            let next = clamp01(current + share * 2.0 * (1.0 - resistance));
            self.cultures[receiver].set_trait(&id, next);
        }
    }

    pub fn drift(&mut self, culture_id: &str, delta: &[(&str, f64)]) -> Result<(), String> {
        let culture = self
            .culture_mut(culture_id)
            .ok_or_else(|| format!("unknown culture {culture_id}"))?;
        for (axis, amount) in delta {
            let next = clamp01(culture.values.get(axis) + amount);
            culture.values.set(axis, next);
        }
        Ok(())
    }

    pub fn dominant(&self, culture_id: &str) -> Result<&'static str, String> {
        let culture = self
            .culture(culture_id)
            .ok_or_else(|| format!("unknown culture {culture_id}"))?;
        let mut best = "tradition";
        for axis in AXES {
            if culture.values.get(axis) > culture.values.get(best) {
                best = axis;
            }
        }
        Ok(best)
    }

    pub fn distance(&self, a_id: &str, b_id: &str) -> Result<f64, String> {
        let a = self
            .culture(a_id)
            .ok_or_else(|| "distance needs two cultures".to_string())?;
        let b = self
            .culture(b_id)
            .ok_or_else(|| "distance needs two cultures".to_string())?;
        let sum: f64 = AXES
            .iter()
            .map(|axis| (a.values.get(axis) - b.values.get(axis)).abs())
            .sum();
        Ok(sum / AXES.len() as f64)
    }
}

pub struct CultureFeature;

impl Feature for CultureFeature {
    fn key(&self) -> &'static str {
        "culture"
    }

    fn name(&self) -> &'static str {
        "Cultural evolution"
    }

    fn id(&self) -> u32 {
        21
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "CultureSim.create",
            "defineTrait",
            "learn",
            "contact",
            "drift",
            "dominant",
            "distance",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut sim = CultureSim::new();
        for (id, name, resistance, origin) in [
            ("writing", "Writing", 0.2, "uruk"),
            ("cavalry", "Cavalry", 0.8, "steppe"),
        ] {
            sim.define_trait(CulturalTrait {
                id: id.into(),
                name: name.into(),
                resistance,
                origin: origin.into(),
            });
        }
        sim.create(
            "uruk",
            CultureValues::default()
                .with("innovation", 0.8)
                .with("tradition", 0.4),
            0.8,
        )
        .unwrap();
        sim.create(
            "steppe",
            CultureValues::default()
                .with("martial", 0.9)
                .with("innovation", 0.2),
            0.3,
        )
        .unwrap();

        c.close("open culture adopts easily", sim.learn("uruk", "writing", 1.0).unwrap(), 0.896, 1e-9);
        let slow_openness = 0.1;
        sim.create("slow", CultureValues::default(), slow_openness).unwrap();
        c.close(
            "resistant trait is hard to adopt",
            sim.learn("slow", "cavalry", 1.0).unwrap(),
            0.248,
            1e-9,
        );

        let before = sim.distance("uruk", "steppe").unwrap();
        sim.contact("uruk", "steppe", 0.5).unwrap();
        c.ok(
            "contact brings cultures closer",
            sim.distance("uruk", "steppe").unwrap() < before,
        );
        c.ok(
            "values move toward the neighbour",
            sim.culture("uruk").unwrap().values.innovation < 0.8,
        );
        c.ok(
            "influence runs both ways",
            sim.culture("steppe").unwrap().values.innovation > 0.2,
        );
        c.ok(
            "traits diffuse with contact",
            sim.culture("steppe").unwrap().trait_level("writing") > 0.0,
        );
        c.close(
            "uncontacted culture is unchanged",
            sim.culture("slow").unwrap().trait_level("writing"),
            0.0,
            0.0,
        );

        sim.drift("slow", &[("martial", 5.0)]).unwrap();
        c.close("drift clamps to one", sim.culture("slow").unwrap().values.martial, 1.0, 1e-9);
        sim.drift("slow", &[("martial", -9.0)]).unwrap();
        c.close("drift clamps to zero", sim.culture("slow").unwrap().values.martial, 0.0, 1e-9);

        c.eq_str("dominant value is reported", sim.dominant("steppe").unwrap(), "martial");
        c.ok(
            "traits are stored",
            sim.culture("uruk").unwrap().traits.len() >= 1,
        );

        c.ok("unknown culture is rejected", sim.learn("nowhere", "writing", 1.0).is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contact_converges_values() {
        let mut sim = CultureSim::new();
        sim.create("a", CultureValues::default().with("martial", 1.0), 1.0).unwrap();
        sim.create("b", CultureValues::default().with("martial", 0.0), 1.0).unwrap();
        sim.contact("a", "b", 1.0).unwrap();
        assert!((sim.culture("a").unwrap().values.martial - 0.5).abs() < 1e-12);
        assert!((sim.culture("b").unwrap().values.martial - 0.5).abs() < 1e-12);
    }
}
