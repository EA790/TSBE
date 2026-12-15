//! Siege mechanics, ported from `games/battle/siege.ts`.
//!
//! Walls with hit points, siege engines with damage and reload, and a supply
//! clock. A breach opens the assault; starvation forces a surrender without one.
//! The resolution is a pure round function, so a campaign can fast-forward it.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
pub struct SiegeEngine {
    pub id: String,
    pub damage: f64,
    /// Rounds between shots.
    pub reload: i32,
    pub cooldown: i32,
    pub operational: bool,
}

impl SiegeEngine {
    pub fn new(id: &str, damage: f64, reload: i32, operational: bool) -> Self {
        SiegeEngine {
            id: id.to_string(),
            damage,
            reload,
            cooldown: 0,
            operational,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SiegeState {
    pub wall_hp: f64,
    pub wall_max: f64,
    pub defenders: f64,
    pub attackers: f64,
    /// Days of food left in the city.
    pub supply_days: i32,
    pub breached: bool,
    pub surrendered: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SiegeRound {
    pub wall_damage: f64,
    pub breach: bool,
    pub surrender: bool,
    pub starvation: bool,
}

pub struct Siege {
    pub state: SiegeState,
    pub engines: Vec<SiegeEngine>,
}

impl Siege {
    pub fn new(
        wall_hp: f64,
        defenders: f64,
        attackers: f64,
        supply_days: i32,
        engines: Vec<SiegeEngine>,
    ) -> Result<Self, String> {
        if wall_hp <= 0.0 {
            return Err("walls need hit points".to_string());
        }
        Ok(Siege {
            state: SiegeState {
                wall_hp,
                wall_max: wall_hp,
                defenders: defenders.max(0.0),
                attackers: attackers.max(0.0),
                supply_days: supply_days.max(0),
                breached: false,
                surrendered: false,
            },
            engines,
        })
    }

    /// One day of siege.
    pub fn round(&mut self) -> SiegeRound {
        let mut wall_damage = 0.0;
        for engine in self.engines.iter_mut() {
            if !engine.operational {
                continue;
            }
            engine.cooldown = (engine.cooldown - 1).max(0);
            if engine.cooldown > 0 {
                continue;
            }
            wall_damage += engine.damage;
            engine.cooldown = engine.reload.max(0);
        }
        let before = self.state.wall_hp;
        self.state.wall_hp = clamp(
            self.state.wall_hp - wall_damage,
            0.0,
            self.state.wall_max,
        );
        let breach = !self.state.breached && self.state.wall_hp <= self.state.wall_max * 0.34;
        if breach {
            self.state.breached = true;
        }

        self.state.supply_days = (self.state.supply_days - 1).max(0);
        let starvation = self.state.supply_days == 0;
        let mut surrender = false;
        if starvation && self.state.defenders > 0.0 {
            // Starving garrisons desert; a few days of it empties the walls.
            self.state.defenders = (self.state.defenders * 0.8).floor().max(0.0);
            surrender = self.state.defenders == 0.0;
        }
        if self.state.breached && self.state.attackers > self.state.defenders {
            surrender = true;
        }
        if surrender {
            self.state.surrendered = true;
        }

        SiegeRound {
            wall_damage: before - self.state.wall_hp,
            breach,
            surrender,
            starvation,
        }
    }

    /// Rounds until breach, surrender or the limit.
    pub fn resolve(&mut self, limit: u32) -> (u32, &'static str) {
        for i in 1..=limit {
            let result = self.round();
            if self.state.surrendered {
                return (i, "surrendered");
            }
            if result.breach {
                return (i, "breached");
            }
            if self.state.wall_hp <= 0.0 {
                return (i, "breached");
            }
        }
        (limit, "held")
    }

    /// Repair walls between assaults, consuming stone.
    pub fn repair(&mut self, amount: f64) -> f64 {
        let before = self.state.wall_hp;
        self.state.wall_hp = clamp(
            self.state.wall_hp + amount.max(0.0),
            0.0,
            self.state.wall_max,
        );
        self.state.wall_hp - before
    }

    pub fn wall_fraction(&self) -> f64 {
        if self.state.wall_max == 0.0 {
            0.0
        } else {
            self.state.wall_hp / self.state.wall_max
        }
    }
}

fn ram(damage: f64, reload: i32, operational: bool) -> Vec<SiegeEngine> {
    vec![SiegeEngine::new("ram", damage, reload, operational)]
}

pub struct SiegeFeature;

impl Feature for SiegeFeature {
    fn key(&self) -> &'static str {
        "siege"
    }

    fn name(&self) -> &'static str {
        "Siege mechanics"
    }

    fn id(&self) -> u32 {
        40
    }

    fn group(&self) -> &'static str {
        "battle"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Siege.round", "resolve", "repair", "wallFraction"]
    }

    fn run(&self, c: &mut Checks) {
        let mut siege = Siege::new(100.0, 200.0, 500.0, 30, ram(12.0, 0, true)).unwrap();
        let first = siege.round();
        c.close("ram damages the wall", first.wall_damage, 12.0, 1e-9);
        c.close("wall fraction drops", siege.wall_fraction(), 0.88, 1e-9);
        c.ok("wall is intact after one hit", !first.breach);
        c.ok("supply lasts", !first.starvation);

        let mut resolve = Siege::new(100.0, 400.0, 100.0, 30, ram(30.0, 1, true)).unwrap();
        let (rounds, outcome) = resolve.resolve(200);
        c.eq_str("repeated hits breach the wall", outcome, "breached");
        c.ok("reload slows the breach", rounds >= 2);
        c.ok("breach flag is set", resolve.state.breached);

        // Starvation forces surrender without a breach.
        let mut hungry = Siege::new(500.0, 100.0, 1000.0, 2, Vec::new()).unwrap();
        c.ok("supply lasts two days", !hungry.round().starvation);
        hungry.round();
        c.ok("supply runs out", hungry.round().starvation);
        let mut guard = 0;
        while guard < 40 && !hungry.state.surrendered {
            hungry.round();
            guard += 1;
        }
        c.ok("a starving city eventually surrenders", hungry.state.surrendered);

        // Attackers who outnumber the defenders take a breach.
        let mut assault = Siege::new(10.0, 50.0, 500.0, 10, ram(10.0, 0, true)).unwrap();
        let breach = assault.round();
        c.ok("breach is reported", breach.breach);
        c.ok(
            "breach with numbers forces surrender",
            assault.state.surrendered,
        );

        // Repairs are bounded.
        let mut repaired = Siege::new(100.0, 10.0, 10.0, 10, ram(40.0, 0, true)).unwrap();
        repaired.round();
        c.close("repair restores the damage taken", repaired.repair(500.0), 40.0, 1e-9);
        c.close("repair cannot exceed max", repaired.wall_fraction(), 1.0, 1e-9);

        // A disabled engine does nothing.
        let mut idle = Siege::new(100.0, 10.0, 10.0, 10, ram(50.0, 0, false)).unwrap();
        c.close("disabled engine is silent", idle.round().wall_damage, 0.0, 1e-9);

        let mut held = Siege::new(1000.0, 1000.0, 10.0, 365, Vec::new()).unwrap();
        c.eq_str(
            "a small force cannot take the city",
            held.resolve(5).1,
            "held",
        );
        c.ok(
            "walls need hit points",
            Siege::new(0.0, 1.0, 1.0, 1, Vec::new()).is_err(),
        );
    }
}
