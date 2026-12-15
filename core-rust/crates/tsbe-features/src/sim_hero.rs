//! Hero leveling, ported from `games/sim/hero.ts`.
//!
//! Experience is spent level by level, so one big reward can grant several levels
//! in a single call. Abilities unlock on the level they list, and stats cap at 10.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

/// Points needed to go from `level` to the next one.
pub fn xp_to_next(level: f64) -> f64 {
    // `Math.round` in the TS version rounds half up; level is an integer here, so
    // the plain round is exact.
    60.0 + level.max(1.0).round() * 40.0
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ability {
    pub id: String,
    pub name: String,
    pub level: i32,
}

impl Ability {
    pub fn new(id: &str, name: &str, level: i32) -> Ability {
        Ability {
            id: id.to_string(),
            name: name.to_string(),
            level,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LevelUp {
    pub level: i32,
    pub points: i32,
    pub abilities: Vec<Ability>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeroStat {
    Might,
    Wits,
    Command,
}

#[derive(Clone, Debug)]
pub struct Hero {
    pub name: String,
    pub level: i32,
    pub xp: f64,
    pub points: i32,
    pub max_level: i32,
    pub might: f64,
    pub wits: f64,
    pub command: f64,
    pub abilities: Vec<Ability>,
    catalog: Vec<Ability>,
}

impl Hero {
    pub fn new(name: &str, abilities: Vec<Ability>, max_level: i32) -> Hero {
        let max_level = max_level.max(1);
        let unlocked: Vec<Ability> = abilities
            .iter()
            .filter(|ability| ability.level <= 1)
            .cloned()
            .collect();
        Hero {
            name: name.to_string(),
            level: 1,
            xp: 0.0,
            points: 0,
            max_level,
            might: 1.0,
            wits: 1.0,
            command: 1.0,
            abilities: unlocked,
            catalog: abilities,
        }
    }

    pub fn add_xp(&mut self, amount: f64) -> Vec<LevelUp> {
        if amount <= 0.0 {
            return Vec::new();
        }
        self.xp += amount.round();
        let mut ups = Vec::new();
        while self.level < self.max_level && self.xp >= xp_to_next(self.level as f64) {
            self.xp -= xp_to_next(self.level as f64);
            self.level += 1;
            self.points += 1;
            let unlocked: Vec<Ability> = self
                .catalog
                .iter()
                .filter(|ability| ability.level == self.level)
                .cloned()
                .collect();
            self.abilities.extend(unlocked.iter().cloned());
            ups.push(LevelUp {
                level: self.level,
                points: self.points,
                abilities: unlocked,
            });
        }
        if self.level >= self.max_level {
            self.xp = self.xp.min(xp_to_next(self.max_level as f64));
        }
        ups
    }

    /// Fraction of the way to the next level; a capped hero is always complete.
    pub fn progress(&self) -> f64 {
        if self.level >= self.max_level {
            return 1.0;
        }
        self.xp / xp_to_next(self.level as f64)
    }

    pub fn spend(&mut self, stat: HeroStat) -> bool {
        if self.points <= 0 {
            return false;
        }
        let value = match stat {
            HeroStat::Might => self.might,
            HeroStat::Wits => self.wits,
            HeroStat::Command => self.command,
        };
        if value >= 10.0 {
            return false;
        }
        let next = clamp(value + 1.0, 0.0, 10.0);
        match stat {
            HeroStat::Might => self.might = next,
            HeroStat::Wits => self.wits = next,
            HeroStat::Command => self.command = next,
        }
        self.points -= 1;
        true
    }

    pub fn stat(&self, stat: HeroStat) -> f64 {
        match stat {
            HeroStat::Might => self.might,
            HeroStat::Wits => self.wits,
            HeroStat::Command => self.command,
        }
    }

    pub fn power(&self) -> f64 {
        self.level as f64 * 2.0 + self.might * 3.0 + self.wits * 2.0 + self.command * 4.0
    }
}

pub struct HeroFeature;

impl Feature for HeroFeature {
    fn key(&self) -> &'static str {
        "hero-leveling"
    }

    fn name(&self) -> &'static str {
        "Hero leveling"
    }

    fn id(&self) -> u32 {
        47
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Hero.addXp", "spend", "progress", "xpToNext"]
    }

    fn run(&self, c: &mut Checks) {
        let mut hero = Hero::new(
            "Ashur",
            vec![Ability::new("cleave", "Cleave", 2), Ability::new("rally", "Rally", 4)],
            20,
        );
        c.close("starts at level one", hero.level as f64, 1.0, 0.0);
        c.close("no points at level one", hero.points as f64, 0.0, 0.0);

        hero.add_xp(99.0);
        c.close("below the threshold does not level", hero.level as f64, 1.0, 0.0);
        c.close("progress tracks experience", hero.progress(), 99.0 / 100.0, 1e-9);

        let ups = hero.add_xp(1.0);
        c.close("crossing the threshold levels once", ups.len() as f64, 1.0, 0.0);
        c.close("level increases", hero.level as f64, 2.0, 0.0);
        c.close("a level grants a point", hero.points as f64, 1.0, 0.0);
        c.ok(
            "level unlocks abilities",
            ups[0]
                .abilities
                .iter()
                .map(|ability| ability.id.as_str())
                .collect::<Vec<_>>()
                == vec!["cleave"],
        );

        let level_at_two = hero.level;
        let many = hero.add_xp(2000.0);
        c.ok("large rewards grant several levels", many.len() > 1);
        c.close(
            "level count matches the gains",
            hero.level as f64,
            (level_at_two + many.len() as i32) as f64,
            0.0,
        );
        c.ok(
            "later abilities unlock",
            hero.abilities.iter().any(|ability| ability.id == "rally"),
        );

        let points_before = hero.points;
        c.ok("spending a point works", hero.spend(HeroStat::Might));
        c.close("stat increases", hero.might, 2.0, 0.0);
        c.close(
            "point is consumed",
            hero.points as f64,
            (points_before - 1) as f64,
            0.0,
        );

        let mut capped = Hero::new("Capped", Vec::new(), 20);
        capped.points = 1;
        capped.wits = 10.0;
        c.ok("a stat cap refuses the point", !capped.spend(HeroStat::Wits));
        c.close("refused point is kept", capped.points as f64, 1.0, 0.0);

        let mut poor = Hero::new("Poor", Vec::new(), 20);
        c.ok("no points means no spending", !poor.spend(HeroStat::Command));

        let mut limit = Hero::new("Limit", Vec::new(), 3);
        limit.add_xp(100_000.0);
        c.close("level is capped", limit.level as f64, 3.0, 0.0);
        c.close("capped hero reports full progress", limit.progress(), 1.0, 0.0);
        c.close("max level gains nothing", limit.add_xp(500.0).len() as f64, 0.0, 0.0);

        c.ok("power is positive", hero.power() > 0.0);
        c.close("curve at level one", xp_to_next(1.0), 100.0, 0.0);
        c.close("curve grows", xp_to_next(2.0), 140.0, 0.0);
        c.close(
            "negative xp is ignored",
            Hero::new("x", Vec::new(), 20).add_xp(-5.0).len() as f64,
            0.0,
            0.0,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_big_reward_can_grant_several_levels() {
        let mut hero = Hero::new("A", Vec::new(), 20);
        let ups = hero.add_xp(500.0);
        // 100 then 140 then 180 spend 420, leaving 80 toward level 4.
        assert_eq!(ups.len(), 3);
        assert_eq!(hero.level, 4);
        assert!((hero.xp - 80.0).abs() < 1e-9);
    }
}
