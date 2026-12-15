//! combat — fixed 60 Hz melee plus turn-based initiative over one damage model.
//!
//! A swing has windup/active/recovery; only the active interval can connect, and a
//! hit needs range and arc. Damage passes `100/(100+armour)` then typed resistance;
//! turn order is `agility*2 + d20` from a deterministic LCG. Simplified: one hit
//! capsule per swing, no limb hitboxes or animation events, hp/stamina only.

use tsbe_core::feature::{Checks, Feature};

pub const TICK_HZ: f64 = 60.0;
pub const TICK_DT: f64 = 1.0 / TICK_HZ;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DamageType {
    Slash,
    Blunt,
    Pierce,
    Fire,
    Frost,
}

impl DamageType {
    pub fn resist_index(self) -> usize {
        match self {
            DamageType::Slash => 0,
            DamageType::Blunt => 1,
            DamageType::Pierce => 2,
            DamageType::Fire => 3,
            DamageType::Frost => 4,
        }
    }
}

/// Per-type resistance in 0..=1.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Resistances(pub [f64; 5]);

impl Resistances {
    pub fn get(&self, ty: DamageType) -> f64 {
        self.0[ty.resist_index()].clamp(0.0, 1.0)
    }
}

/// Diminishing armour: 0 -> 100%, 100 -> 50%, 300 -> 25% of raw damage.
pub fn armour_factor(armour: f64) -> f64 {
    100.0 / (100.0 + armour.max(0.0))
}

pub fn mitigate(raw: f64, armour: f64, resist: f64) -> f64 {
    raw.max(0.0) * armour_factor(armour) * (1.0 - resist.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StatusKind {
    Burn,
    Bleed,
    Stun,
    Slow,
}

#[derive(Clone, Copy, Debug)]
pub struct Status {
    pub kind: StatusKind,
    pub remaining: f64,
    pub magnitude: f64,
}

impl Status {
    pub fn new(kind: StatusKind, duration: f64, magnitude: f64) -> Self {
        Status { kind, remaining: duration.max(0.0), magnitude: magnitude.max(0.0) }
    }
}

#[derive(Clone, Debug)]
pub struct Combatant {
    pub id: u32,
    pub hp: f64,
    pub max_hp: f64,
    pub stamina: f64,
    pub max_stamina: f64,
    pub stamina_regen: f64,
    pub agility: f64,
    pub armour: f64,
    pub resist: Resistances,
    pub statuses: Vec<Status>,
}
impl Combatant {
    pub fn new(id: u32, hp: f64, stamina: f64, agility: f64) -> Self {
        Combatant {
            id, hp, max_hp: hp, stamina, max_stamina: stamina,
            stamina_regen: 8.0, agility, armour: 0.0,
            resist: Resistances::default(), statuses: Vec::new(),
        }
    }

    pub fn alive(&self) -> bool {
        self.hp > 0.0
    }

    /// Same-kind statuses refresh instead of stacking; the stronger effect wins.
    pub fn apply_status(&mut self, s: Status) {
        match self.statuses.iter_mut().find(|x| x.kind == s.kind) {
            Some(slot) => {
                slot.remaining = slot.remaining.max(s.remaining);
                slot.magnitude = slot.magnitude.max(s.magnitude);
            }
            None => self.statuses.push(s),
        }
    }

    /// Stun blocks actions (0.0), slow scales movement (0.6).
    pub fn speed_factor(&self) -> f64 {
        if self.statuses.iter().any(|s| s.kind == StatusKind::Stun) {
            0.0
        } else if self.statuses.iter().any(|s| s.kind == StatusKind::Slow) {
            0.6
        } else {
            1.0
        }
    }

    /// Applies burn/bleed damage and ages every status. Returns dot damage.
    pub fn tick_statuses(&mut self, dt: f64) -> f64 {
        let mut dot = 0.0;
        for s in &mut self.statuses {
            if matches!(s.kind, StatusKind::Burn | StatusKind::Bleed) {
                dot += s.magnitude * dt;
            }
            s.remaining -= dt;
        }
        self.statuses.retain(|s| s.remaining > 0.0);
        if dot > 0.0 {
            self.hp = (self.hp - dot).max(0.0);
        }
        dot
    }

    /// Real-time step quantised to whole 60 Hz ticks.
    pub fn step(&mut self, dt: f64) {
        for _ in 0..(dt.max(0.0) / TICK_DT).round() as usize {
            self.tick_statuses(TICK_DT);
            self.stamina = (self.stamina + self.stamina_regen * TICK_DT).min(self.max_stamina);
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Attack {
    pub windup: f64,
    pub active: f64,
    pub recovery: f64,
    pub range: f64,
    /// `cos` of the half-angle: 0.5 is a 120 degree cone, -1 is omnidirectional.
    pub arc_cos: f64,
    pub stamina_cost: f64,
    pub raw: f64,
    pub kind: DamageType,
}

impl Attack {
    #[allow(clippy::too_many_arguments)]
    pub fn new(windup: f64, active: f64, recovery: f64, range: f64, arc_cos: f64,
               stamina_cost: f64, raw: f64, kind: DamageType) -> Self {
        Attack { windup, active, recovery, range, arc_cos, stamina_cost, raw, kind }
    }

    pub fn window(&self) -> (f64, f64) {
        let start = self.windup.max(0.0);
        (start, start + self.active.max(0.0))
    }

    pub fn duration(&self) -> f64 {
        self.windup + self.active + self.recovery
    }
}

/// Resolves one blow; rejection reasons are stable strings for the host log.
pub fn resolve_hit(
    attacker: &mut Combatant,
    target: &mut Combatant,
    atk: &Attack,
    time: f64,
    distance: f64,
    facing_cos: f64,
) -> Result<f64, &'static str> {
    let (start, end) = atk.window();
    if time < start || time > end { return Err("outside hit window"); }
    if distance > atk.range { return Err("out of range"); }
    if facing_cos < atk.arc_cos { return Err("outside arc"); }
    if attacker.stamina + 1e-9 < atk.stamina_cost { return Err("insufficient stamina"); }
    if attacker.speed_factor() <= 0.0 { return Err("stunned"); }
    if !target.alive() { return Err("target down"); }
    attacker.stamina -= atk.stamina_cost;
    let damage = mitigate(atk.raw, target.armour, target.resist.get(atk.kind));
    target.hp = (target.hp - damage).max(0.0);
    match atk.kind {
        DamageType::Slash => target.apply_status(Status::new(StatusKind::Bleed, 2.0, damage * 0.08)),
        DamageType::Fire => target.apply_status(Status::new(StatusKind::Burn, 3.0, damage * 0.10)),
        DamageType::Frost => target.apply_status(Status::new(StatusKind::Slow, 2.0, 0.0)),
        _ => {}
    }
    Ok(damage)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Initiative {
    pub order: Vec<u32>,
    /// `(id, agility*2 + roll)`, kept for replays.
    pub scores: Vec<(u32, f64)>,
}

/// Deterministic LCG from `seed`, returning 1..=20.
pub fn d20(state: &mut u64) -> u32 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((*state >> 33) % 20) as u32 + 1
}

/// Score descending, id ascending on ties — the whole tie-break rule.
pub fn initiative_order(scores: &[(u32, f64)]) -> Vec<u32> {
    let mut list = scores.to_vec();
    list.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    list.into_iter().map(|(id, _)| id).collect()
}

/// Rolls in ascending id order, so input order cannot change a replay.
pub fn roll_initiative(combatants: &[Combatant], seed: u64) -> Initiative {
    let mut state = seed | 1;
    let mut ids: Vec<&Combatant> = combatants.iter().collect();
    ids.sort_by_key(|c| c.id);
    let scores: Vec<(u32, f64)> = ids
        .iter()
        .map(|c| (c.id, c.agility * 2.0 + d20(&mut state) as f64))
        .collect();
    let order = initiative_order(&scores);
    Initiative { order, scores }
}
pub struct CombatFeature;

impl Feature for CombatFeature {
    fn key(&self) -> &'static str {
        "studio.p7.combat"
    }
    fn name(&self) -> &'static str {
        "Combat"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        c.close("unarmoured damage is raw", mitigate(40.0, 0.0, 0.0), 40.0, 1e-9);
        c.close("100 armour halves damage", mitigate(40.0, 100.0, 0.0), 20.0, 1e-9);
        c.ok(
            "armour has diminishing returns",
            armour_factor(100.0) - armour_factor(200.0)
                > armour_factor(200.0) - armour_factor(300.0) + 1e-12,
        );
        c.close("resistance scales the remainder", mitigate(40.0, 0.0, 0.5), 20.0, 1e-9);

        let mut hero = Combatant::new(1, 100.0, 50.0, 12.0);
        let mut dummy = Combatant::new(2, 120.0, 40.0, 8.0);
        dummy.armour = 50.0;
        let atk = Attack::new(0.2, 0.1, 0.3, 2.5, 0.5, 10.0, 30.0, DamageType::Slash);
        c.ok("a blow before the active window misses",
            resolve_hit(&mut hero, &mut dummy, &atk, 0.1, 1.0, 1.0).is_err());
        c.ok("a blow past range misses",
            resolve_hit(&mut hero, &mut dummy, &atk, 0.25, 3.0, 1.0).is_err());
        c.ok("a blow behind the attacker misses",
            resolve_hit(&mut hero, &mut dummy, &atk, 0.25, 1.0, 0.0).is_err());
        c.close("hit window starts at windup", atk.window().0, 0.2, 1e-12);
        c.close("hit window spans the active phase", atk.window().1, 0.3, 1e-12);
        let dealt = resolve_hit(&mut hero, &mut dummy, &atk, 0.25, 1.0, 1.0).expect("hit");
        c.close("damage passes through armour", dealt, 20.0, 1e-9);
        c.close("stamina is charged once", hero.stamina, 40.0, 1e-9);
        c.close("target hp follows damage", dummy.hp, 100.0, 1e-9);
        c.eq_usize("slash applies a bleed status", dummy.statuses.len(), 1);
        let dot = dummy.tick_statuses(1.0);
        c.ok("bleed ticks damage over time", dot > 0.0 && dummy.hp < 100.0);
        hero.stamina = 49.0;
        hero.step(1.0);
        c.close("stamina regen caps at max", hero.stamina, 50.0, 1e-9);
        c.eq_usize("one second is 60 fixed ticks", (1.0 / TICK_DT).round() as usize, 60);
        hero.stamina = 50.0;
        hero.apply_status(Status::new(StatusKind::Stun, 0.5, 0.0));
        c.close("stun zeroes speed", hero.speed_factor(), 0.0, 1e-12);
        c.ok("stun prevents attacks",
            resolve_hit(&mut hero, &mut dummy, &atk, 0.25, 1.0, 1.0).is_err());
        hero.statuses.clear();
        let order = initiative_order(&[(1, 20.0), (3, 20.0), (2, 25.0)]);
        c.eq_str("initiative sorts by score then id", &format!("{order:?}"), "[2, 1, 3]");
        let orc = Combatant::new(7, 80.0, 30.0, 6.0);
        let elf = Combatant::new(8, 80.0, 30.0, 14.0);
        let first = roll_initiative(&[orc.clone(), elf.clone()], 42);
        let again = roll_initiative(&[orc.clone(), elf.clone()], 42);
        let (a, b) = (format!("{:?}", first.order), format!("{:?}", again.order));
        c.eq_str("initiative is reproducible for a seed", &a, &b);
        c.ok(
            "every score contains a real d20 roll",
            first.scores.iter().all(|(id, score)| {
                let agility = if *id == 7 { 6.0 } else { 14.0 };
                (1.0..=20.0).contains(&(score - agility * 2.0))
            }),
        );
        c.eq_usize("initiative covers every combatant", first.order.len(), 2);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&CombatFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 8);
    }
    #[test]
    fn armour_curve_is_monotonic_and_bounded() {
        let mut prev = 1.0;
        for armour in [0.0, 25.0, 100.0, 300.0, 1000.0] {
            let f = armour_factor(armour);
            assert!(f <= prev && f > 0.0);
            prev = f;
        }
        assert_eq!(armour_factor(-10.0), 1.0);
    }
    #[test]
    fn initiative_tie_break_and_seed_are_stable() {
        assert_eq!(initiative_order(&[(9, 10.0), (4, 10.0), (2, 10.0)]), vec![2, 4, 9]);
        let a = Combatant::new(1, 10.0, 10.0, 5.0);
        let b = Combatant::new(2, 10.0, 10.0, 5.0);
        assert_eq!(
            roll_initiative(&[a.clone(), b.clone()], 7).order,
            roll_initiative(&[b, a], 7).order
        );
    }
    #[test]
    fn statuses_expire_and_do_not_stack() {
        let mut t = Combatant::new(1, 50.0, 10.0, 5.0);
        t.apply_status(Status::new(StatusKind::Bleed, 1.0, 2.0));
        t.apply_status(Status::new(StatusKind::Bleed, 0.5, 1.0));
        assert_eq!(t.statuses.len(), 1);
        assert_eq!(t.statuses[0].remaining, 1.0);
        t.tick_statuses(1.5);
        assert!(t.statuses.is_empty());
        assert!((t.hp - 47.0).abs() < 1e-9);
    }
}
