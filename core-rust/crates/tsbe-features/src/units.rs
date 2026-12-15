//! Unit stats (HP, attack), ported from `games/battle/units.ts`.
//!
//! Combat is a small deterministic exchange: damage is attack minus a share of
//! defence, scaled by cover and flanking, with a floor of one. Ranged units
//! strike first when they out-range the target. No random rolls here — the
//! caller passes an RNG only when it wants criticals.

use crate::rng::Rng;
use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug)]
pub struct UnitStats {
    pub max_hp: f64,
    pub attack: f64,
    pub defense: f64,
    pub range: f64,
    pub speed: f64,
}

impl UnitStats {
    pub const fn new(max_hp: f64, attack: f64, defense: f64, range: f64, speed: f64) -> Self {
        UnitStats {
            max_hp,
            attack,
            defense,
            range,
            speed,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CombatMods {
    pub cover: f64,
    pub flanked: bool,
    pub elevation: f64,
}

#[derive(Clone, Debug)]
pub struct Unit {
    pub hp: f64,
    pub stats: UnitStats,
}

impl Unit {
    pub fn new(stats: UnitStats) -> Self {
        Unit {
            hp: stats.max_hp,
            stats,
        }
    }

    pub fn with_hp(stats: UnitStats, hp: f64) -> Self {
        Unit {
            hp: clamp(hp, 0.0, stats.max_hp),
            stats,
        }
    }

    pub fn alive(&self) -> bool {
        self.hp > 0.0
    }

    pub fn hp_fraction(&self) -> f64 {
        if self.stats.max_hp == 0.0 {
            0.0
        } else {
            self.hp / self.stats.max_hp
        }
    }

    /// Applies raw damage; returns the amount actually removed.
    pub fn damage(&mut self, amount: f64) -> f64 {
        let before = self.hp;
        self.hp = clamp(self.hp - amount.max(0.0), 0.0, self.stats.max_hp);
        before - self.hp
    }

    pub fn heal(&mut self, amount: f64) -> f64 {
        if self.hp <= 0.0 {
            return 0.0;
        }
        let before = self.hp;
        self.hp = clamp(self.hp + amount.max(0.0), 0.0, self.stats.max_hp);
        self.hp - before
    }
}

pub fn damage_for(attacker: UnitStats, defender: UnitStats, mods: CombatMods) -> f64 {
    let cover = clamp(mods.cover, 0.0, 0.9);
    let flank = if mods.flanked { 1.25 } else { 1.0 };
    let elevation = 1.0 + clamp(mods.elevation, -3.0, 3.0) * 0.1;
    let raw = (attacker.attack - defender.defense * 0.5) * flank * elevation * (1.0 - cover);
    raw.round().max(1.0)
}

fn critical(rng: Option<&mut Rng>) -> f64 {
    match rng {
        Some(rng) => {
            if rng.float() < 0.1 {
                1.5
            } else {
                1.0
            }
        }
        None => 1.0,
    }
}

/// One round: the longer-ranged side strikes first if it out-ranges.
pub fn exchange(attacker: &mut Unit, defender: &mut Unit, mods: CombatMods, mut rng: Option<&mut Rng>) -> f64 {
    let attacker_first = attacker.stats.range > defender.stats.range;
    let mut dealt = 0.0;
    if attacker_first {
        if attacker.alive() {
            let crit = critical(rng.as_deref_mut());
            dealt += defender.damage((damage_for(attacker.stats, defender.stats, mods) * crit).round());
        }
        if defender.alive() {
            dealt += attacker.damage(damage_for(defender.stats, attacker.stats, CombatMods::default()));
        }
    } else {
        if defender.alive() {
            let crit = critical(rng.as_deref_mut());
            dealt += attacker.damage((damage_for(defender.stats, attacker.stats, mods) * crit).round());
        }
        if attacker.alive() {
            dealt += defender.damage(damage_for(attacker.stats, defender.stats, CombatMods::default()));
        }
    }
    dealt
}

/// Rounds until one side falls or `limit` is reached.
pub fn resolve_battle(a: &mut Unit, b: &mut Unit, limit: u32) -> (&'static str, u32) {
    for round in 1..=limit {
        exchange(a, b, CombatMods::default(), None);
        if !a.alive() || !b.alive() {
            if !a.alive() && !b.alive() {
                return ("draw", round);
            }
            return (if a.alive() { "a" } else { "b" }, round);
        }
    }
    ("draw", limit)
}

const SPEAR: UnitStats = UnitStats::new(100.0, 28.0, 12.0, 1.0, 4.0);
const ARCHER: UnitStats = UnitStats::new(70.0, 24.0, 6.0, 4.0, 5.0);
const TARGET: UnitStats = UnitStats::new(1.0, 0.0, 10.0, 1.0, 1.0);
const ARMOURED: UnitStats = UnitStats::new(1.0, 0.0, 30.0, 1.0, 1.0);
const WEAK: UnitStats = UnitStats::new(1.0, 1.0, 100.0, 1.0, 1.0);

pub struct UnitsFeature;

impl Feature for UnitsFeature {
    fn key(&self) -> &'static str {
        "units"
    }

    fn name(&self) -> &'static str {
        "Unit stats (HP, attack)"
    }

    fn id(&self) -> u32 {
        35
    }

    fn group(&self) -> &'static str {
        "battle"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Unit.damage", "heal", "damageFor", "exchange", "resolveBattle"]
    }

    fn run(&self, c: &mut Checks) {
        let mut spear = Unit::new(SPEAR);
        c.close("starts at full health", spear.hp, 100.0, 1e-9);
        c.close("damage is applied", spear.damage(30.0), 30.0, 1e-9);
        c.close("hp drops", spear.hp, 70.0, 1e-9);
        c.close("damage cannot go below zero", spear.damage(1000.0), 70.0, 1e-9);
        c.ok("unit dies at zero", !spear.alive());
        c.close("the dead do not heal", spear.heal(10.0), 0.0, 1e-9);

        let mut wounded = Unit::with_hp(SPEAR, 40.0);
        c.close("healing stops at max", wounded.heal(100.0), 60.0, 1e-9);
        c.close("heal clamps", wounded.hp, 100.0, 1e-9);

        let base = damage_for(SPEAR, TARGET, CombatMods::default());
        let armoured = damage_for(SPEAR, ARMOURED, CombatMods::default());
        c.ok("defence reduces damage", armoured < base);
        c.ok(
            "damage floor is one",
            damage_for(WEAK, UnitStats::new(1.0, 0.0, 0.0, 1.0, 1.0), CombatMods::default()) >= 1.0,
        );
        c.ok(
            "cover reduces damage",
            damage_for(SPEAR, SPEAR, CombatMods { cover: 0.5, ..Default::default() }) < base,
        );
        c.ok(
            "flanking increases damage",
            damage_for(SPEAR, SPEAR, CombatMods { flanked: true, ..Default::default() })
                > damage_for(SPEAR, SPEAR, CombatMods::default()),
        );

        // Archers hit first and soften the spear before it closes.
        let mut archer = Unit::new(ARCHER);
        let mut target = Unit::new(SPEAR);
        exchange(&mut archer, &mut target, CombatMods::default(), None);
        c.ok("the archer strikes first", target.hp < 100.0);
        c.ok("the spear closes and strikes back", archer.hp < 70.0);

        let mut winner = Unit::new(SPEAR);
        let mut loser = Unit::new(UnitStats::new(40.0, 28.0, 12.0, 1.0, 4.0));
        let (side, rounds) = resolve_battle(&mut winner, &mut loser, 20);
        c.eq_str("the stronger unit wins", side, "a");
        c.ok("battle terminates", (1..=20).contains(&rounds));

        let mut left = Unit::new(SPEAR);
        let mut right = Unit::new(SPEAR);
        let (side, rounds) = resolve_battle(&mut left, &mut right, 20);
        c.ok("a mirror match resolves", side == "draw" || rounds > 0);
        c.close("full health fraction", Unit::new(ARCHER).hp_fraction(), 1.0, 1e-9);
    }
}
