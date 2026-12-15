//! Religion, ported from `games/sim/religion.ts`.
//!
//! Shares are an insertion-ordered list, not a map, because a tie in `majority`
//! resolves to the first faith that reached the region — the same rule the TS
//! `Map` gives for free.

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct Faith {
    pub id: String,
    pub name: String,
    pub tolerance: f64,
    pub zeal: f64,
}

#[derive(Clone, Debug, Default)]
pub struct RegionFaith {
    pub shares: Vec<(String, f64)>,
    pub unrest: f64,
}

impl RegionFaith {
    pub fn share(&self, faith: &str) -> f64 {
        self.shares
            .iter()
            .find(|(id, _)| id == faith)
            .map(|(_, share)| *share)
            .unwrap_or(0.0)
    }

    fn set(&mut self, faith: &str, value: f64) {
        if let Some((_, current)) = self.shares.iter_mut().find(|(id, _)| id == faith) {
            *current = value;
        } else {
            self.shares.push((faith.to_string(), value));
        }
    }

    fn normalize(&mut self) {
        let total: f64 = self.shares.iter().map(|(_, share)| *share).sum();
        if total <= 0.0 {
            return;
        }
        for (_, share) in &mut self.shares {
            *share /= total;
        }
    }
}

#[derive(Default)]
pub struct ReligionSystem {
    faiths: Vec<Faith>,
    regions: Vec<(String, RegionFaith)>,
}

impl ReligionSystem {
    pub fn new() -> ReligionSystem {
        ReligionSystem::default()
    }

    pub fn define_faith(&mut self, faith: Faith) -> Result<Faith, String> {
        if self.faiths.iter().any(|existing| existing.id == faith.id) {
            return Err(format!("duplicate faith {}", faith.id));
        }
        let faith = Faith {
            tolerance: clamp01(faith.tolerance),
            zeal: clamp01(faith.zeal),
            ..faith
        };
        self.faiths.push(faith.clone());
        Ok(faith)
    }

    pub fn get(&self, id: &str) -> Option<&Faith> {
        self.faiths.iter().find(|faith| faith.id == id)
    }

    fn region(&self, name: &str) -> Option<&RegionFaith> {
        self.regions
            .iter()
            .find(|(region, _)| region == name)
            .map(|(_, state)| state)
    }

    fn region_mut(&mut self, name: &str) -> Option<&mut RegionFaith> {
        self.regions
            .iter_mut()
            .find(|(region, _)| region == name)
            .map(|(_, state)| state)
    }

    pub fn found_region(&mut self, region: &str, faith: &str) -> Result<RegionFaith, String> {
        if self.get(faith).is_none() {
            return Err(format!("unknown faith {faith}"));
        }
        if let Some(existing) = self.region(region) {
            return Ok(existing.clone());
        }
        let state = RegionFaith {
            shares: vec![(faith.to_string(), 1.0)],
            unrest: 0.0,
        };
        self.regions.push((region.to_string(), state.clone()));
        Ok(state)
    }

    pub fn share(&self, region: &str, faith: &str) -> f64 {
        self.region(region).map(|state| state.share(faith)).unwrap_or(0.0)
    }

    pub fn convert(&mut self, region: &str, faith: &str, pressure: f64) -> Result<f64, String> {
        if self.region(region).is_none() {
            return Err(format!("unknown region {region}"));
        }
        let incoming = self
            .get(faith)
            .ok_or_else(|| format!("unknown faith {faith}"))?
            .clone();
        let incumbent = self.majority(region);
        // A tolerant incumbent resists conversion less than a strict one.
        let resistance = incumbent
            .as_deref()
            .and_then(|id| self.get(id))
            .map(|faith| 1.0 - faith.tolerance)
            .unwrap_or(0.0);
        let effective = clamp01(pressure * incoming.zeal * (1.0 - resistance * 0.8));
        let state = self.region_mut(region).expect("checked above");
        let previous = state.share(faith);
        let mut gained = 0.0;
        for (id, value) in state.shares.clone() {
            if id == faith {
                continue;
            }
            let movement = value * effective * 0.5;
            if movement <= 0.0 {
                continue;
            }
            state.set(&id, value - movement);
            gained += movement;
        }
        state.set(faith, previous + gained);
        state.normalize();
        let switched = incumbent.as_deref() != Some(faith);
        if gained > 0.15 && switched {
            state.unrest = clamp01(state.unrest + 0.15);
        }
        Ok(gained)
    }

    pub fn majority(&self, region: &str) -> Option<String> {
        let state = self.region(region)?;
        let mut best: Option<String> = None;
        let mut best_share = 0.0;
        for (id, share) in &state.shares {
            if *share > best_share {
                best_share = *share;
                best = Some(id.clone());
            }
        }
        best
    }

    pub fn legitimacy(&self, region: &str, faith: &str) -> f64 {
        let share = self.share(region, faith);
        let unrest = self.region(region).map(|state| state.unrest).unwrap_or(0.0);
        clamp01(share * (1.0 - unrest * 0.5))
    }

    pub fn tension(&self, a: &str, b: &str) -> Result<f64, String> {
        let a = self.get(a).ok_or_else(|| "tension needs two known faiths".to_string())?;
        let b = self.get(b).ok_or_else(|| "tension needs two known faiths".to_string())?;
        Ok(clamp01(
            (1.0 - a.tolerance) * (1.0 - b.tolerance) * 0.5 + (a.zeal + b.zeal) * 0.25,
        ))
    }

    pub fn schism(&mut self, faith: &str, name: &str) -> Result<Faith, String> {
        let parent = self
            .get(faith)
            .ok_or_else(|| format!("unknown faith {faith}"))?
            .clone();
        let child = self.define_faith(Faith {
            id: format!("{faith}-reformed"),
            name: name.to_string(),
            tolerance: clamp01(parent.tolerance + 0.1),
            zeal: clamp01(parent.zeal + 0.15),
        })?;
        for (_, state) in &mut self.regions {
            let share = state.share(faith);
            if share <= 0.0 {
                continue;
            }
            state.set(faith, share * 0.7);
            let branch = state.share(&child.id);
            state.set(&child.id, branch + share * 0.3);
            state.unrest = clamp01(state.unrest + 0.1);
        }
        Ok(child)
    }

    pub fn regions_with(&self, faith: &str) -> Vec<String> {
        self.regions
            .iter()
            .filter(|(_, state)| state.share(faith) > 0.001)
            .map(|(region, _)| region.clone())
            .collect()
    }
}

pub struct ReligionFeature;

impl Feature for ReligionFeature {
    fn key(&self) -> &'static str {
        "religion"
    }

    fn name(&self) -> &'static str {
        "Religion system"
    }

    fn id(&self) -> u32 {
        44
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "ReligionSystem.defineFaith",
            "foundRegion",
            "convert",
            "majority",
            "legitimacy",
            "schism",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut faith = ReligionSystem::new();
        for (id, name, tolerance, zeal) in [
            ("sun", "Sun Cult", 0.6, 0.4),
            ("river", "River Rite", 0.2, 0.8),
        ] {
            faith
                .define_faith(Faith {
                    id: id.into(),
                    name: name.into(),
                    tolerance,
                    zeal,
                })
                .expect("new faith");
        }
        faith.found_region("ashur", "sun").unwrap();
        c.close("a new region follows one faith", faith.share("ashur", "sun"), 1.0, 0.0);
        c.eq_str("majority is reported", faith.majority("ashur").unwrap_or_default().as_str(), "sun");

        let gained = faith.convert("ashur", "river", 0.6).unwrap();
        c.ok("conversion moves share", gained > 0.0);
        c.ok("incoming faith gains", faith.share("ashur", "river") > 0.0);
        c.close(
            "shares stay normalised",
            faith.share("ashur", "sun") + faith.share("ashur", "river"),
            1.0,
            1e-9,
        );
        c.ok("intolerant incumbent resists", faith.share("ashur", "river") < 0.8);

        for (id, name, tolerance, zeal) in [
            ("star", "Star Watch", 0.5, 0.8),
            ("strict", "Strict Path", 0.05, 0.2),
        ] {
            faith
                .define_faith(Faith {
                    id: id.into(),
                    name: name.into(),
                    tolerance,
                    zeal,
                })
                .expect("new faith");
        }
        faith.found_region("uruk", "sun").unwrap();
        faith.found_region("nineveh", "strict").unwrap();
        let tolerant_gain = faith.convert("uruk", "star", 0.6).unwrap();
        let strict_gain = faith.convert("nineveh", "star", 0.6).unwrap();
        c.ok("a tolerant incumbent resists less", tolerant_gain > strict_gain);

        c.ok("tension is positive", faith.tension("sun", "river").unwrap() > 0.0);
        c.ok(
            "a faith has little tension with itself",
            faith.tension("sun", "sun").unwrap() < 0.5,
        );

        let ruler_share = faith.legitimacy("ashur", "river");
        c.ok(
            "legitimacy is bounded",
            ruler_share > 0.0 && ruler_share <= 1.0,
        );
        c.ok(
            "the majority faith legitimises more",
            faith.legitimacy("ashur", "sun") > ruler_share,
        );

        let split = faith.schism("sun", "Reformed Sun").expect("parent exists");
        c.eq_str("schism creates a branch", &split.id, "sun-reformed");
        c.ok("the branch inherits believers", faith.share("ashur", &split.id) > 0.0);
        c.ok("the parent loses believers", faith.share("ashur", "sun") < 1.0);
        c.ok(
            "branch is present in regions",
            !faith.regions_with(&split.id).is_empty(),
        );

        c.ok(
            "unknown region is rejected",
            faith.convert("nowhere", "sun", 0.1).is_err(),
        );
        let duplicate = faith.define_faith(Faith {
            id: "sun".into(),
            name: "Again".into(),
            tolerance: 0.0,
            zeal: 0.0,
        });
        c.ok("duplicate faiths are rejected", duplicate.is_err());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_stay_normalised() {
        let mut system = ReligionSystem::new();
        system
            .define_faith(Faith { id: "a".into(), name: "A".into(), tolerance: 0.5, zeal: 0.5 })
            .unwrap();
        system
            .define_faith(Faith { id: "b".into(), name: "B".into(), tolerance: 0.5, zeal: 0.5 })
            .unwrap();
        system.found_region("r", "a").unwrap();
        system.convert("r", "b", 1.0).unwrap();
        assert!((system.share("r", "a") + system.share("r", "b") - 1.0).abs() < 1e-12);
    }
}
