//! crime — witnessed crimes raise heat, which drives level and bounty.
//!
//! A crime only counts when an observer is inside the witness radius and the
//! stored line-of-sight callback agrees the crime scene is visible from that
//! observer. Heat is a float so decay can be smooth; the wanted level is a
//! band of that heat and the bounty is a fixed number of coins per point.
//! Decay starts only after a cooldown, so running around a corner does not
//! clear a murder instantly.
//!
//! Simplified: the line-of-sight check is a pluggable `fn` (a raycast in a real
//! level), observers are bare positions with no faction or alert state, and
//! there is no per-crime evidence or court phase. Guards are a count, not
//! spawned agents. Those are Designed rows.

use tsbe_core::feature::{Checks, Feature};

pub type Position = [f64; 3];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Crime {
    Theft,
    Assault,
    Murder,
}

impl Crime {
    pub fn heat(self) -> u32 {
        match self {
            Crime::Theft => 10,
            Crime::Assault => 25,
            Crime::Murder => 60,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Crime::Theft => "theft",
            Crime::Assault => "assault",
            Crime::Murder => "murder",
        }
    }
}

/// Returns true when the scene is visible from the observer.
pub type LineOfSight = fn(Position, Position) -> bool;

/// The default check: everything inside the radius can see.
pub fn always_visible(_scene: Position, _observer: Position) -> bool {
    true
}

pub const DEFAULT_RADIUS: f64 = 20.0;
pub const DEFAULT_COOLDOWN: f64 = 8.0;
pub const DEFAULT_DECAY_PER_SECOND: f64 = 1.0;
pub const DEFAULT_BOUNTY_PER_HEAT: f64 = 5.0;

#[derive(Clone, Debug)]
pub struct Wanted {
    heat: f64,
    /// Seconds left before decay begins.
    cooldown: f64,
    radius: f64,
    cooldown_seconds: f64,
    decay_per_second: f64,
    bounty_per_heat: f64,
    los: LineOfSight,
}

impl Default for Wanted {
    fn default() -> Wanted {
        Wanted {
            heat: 0.0,
            cooldown: 0.0,
            radius: DEFAULT_RADIUS,
            cooldown_seconds: DEFAULT_COOLDOWN,
            decay_per_second: DEFAULT_DECAY_PER_SECOND,
            bounty_per_heat: DEFAULT_BOUNTY_PER_HEAT,
            los: always_visible,
        }
    }
}

impl Wanted {
    pub fn new() -> Wanted {
        Wanted::default()
    }

    pub fn with_radius(mut self, radius: f64) -> Wanted {
        self.radius = radius.max(0.0);
        self
    }

    pub fn with_los(mut self, los: LineOfSight) -> Wanted {
        self.los = los;
        self
    }

    pub fn heat(&self) -> f64 {
        self.heat
    }

    pub fn cooldown(&self) -> f64 {
        self.cooldown
    }

    /// Testing and save-game hook: force heat without a crime.
    pub fn set_heat(&mut self, heat: f64) {
        self.heat = heat.max(0.0);
    }

    /// Number of observers that both are inside the radius and have line of
    /// sight. Kept public so a level editor can show witness cones.
    pub fn witnesses(&self, scene: Position, observers: &[Position]) -> usize {
        observers
            .iter()
            .filter(|observer| {
                distance(scene, **observer) <= self.radius && (self.los)(scene, **observer)
            })
            .count()
    }

    /// Records a crime. Returns the heat added: zero when nobody witnesses it,
    /// otherwise the crime's full heat. A witness also resets the cooldown.
    pub fn commit(&mut self, crime: Crime, scene: Position, observers: &[Position]) -> u32 {
        if self.witnesses(scene, observers) == 0 {
            return 0;
        }
        let added = crime.heat();
        self.heat += f64::from(added);
        self.cooldown = self.cooldown_seconds;
        added
    }

    /// Advances time by `dt` seconds: first the cooldown, then decay with the
    /// leftover time. Heat never goes below zero.
    pub fn tick(&mut self, dt: f64) {
        if dt <= 0.0 || self.heat <= 0.0 {
            return;
        }
        let mut decaying = dt;
        if self.cooldown > 0.0 {
            let held = decaying.min(self.cooldown);
            self.cooldown -= held;
            decaying -= held;
        }
        if decaying > 0.0 {
            self.heat = (self.heat - self.decay_per_second * decaying).max(0.0);
        }
        if self.heat == 0.0 {
            self.cooldown = 0.0;
        }
    }

    /// 0 clean, 1 at 10 heat, 2 at 40, 3 at 100.
    pub fn level(&self) -> u32 {
        if self.heat >= 100.0 {
            3
        } else if self.heat >= 40.0 {
            2
        } else if self.heat >= 10.0 {
            1
        } else {
            0
        }
    }

    /// Coins offered for the current heat, rounded down.
    pub fn bounty(&self) -> u32 {
        (self.heat * self.bounty_per_heat).floor() as u32
    }

    /// Guards sent per level: two per band, none when clean.
    pub fn guards(&self) -> u32 {
        self.level() * 2
    }
}

fn distance(a: Position, b: Position) -> f64 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

pub struct CrimeFeature;

impl Feature for CrimeFeature {
    fn key(&self) -> &'static str {
        "studio.p7.crime"
    }
    fn name(&self) -> &'static str {
        "crime"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "Wanted::commit",
            "Wanted::tick",
            "Wanted::level",
            "Wanted::bounty",
            "Wanted::witnesses",
        ]
    }
    fn run(&self, c: &mut Checks) {
        let mut wanted = Wanted::new();
        c.eq_usize("a fresh player is clean", wanted.level() as usize, 0);
        c.eq_usize("a fresh player has no heat", wanted.heat() as usize, 0);
        c.eq_usize("a fresh player owes no bounty", wanted.bounty() as usize, 0);

        // No witness, no heat.
        c.eq_usize(
            "an unwitnessed crime adds nothing",
            wanted.commit(Crime::Murder, [0.0, 0.0, 0.0], &[]) as usize,
            0,
        );
        c.eq_usize(
            "a distant witness sees nothing",
            wanted.commit(Crime::Theft, [0.0, 0.0, 0.0], &[[100.0, 0.0, 0.0]]) as usize,
            0,
        );
        c.eq_usize("heat is still zero", wanted.heat() as usize, 0);

        // A witness inside the radius adds the full amount.
        c.eq_usize(
            "a witnessed theft adds ten",
            wanted.commit(Crime::Theft, [0.0, 0.0, 0.0], &[[5.0, 0.0, 0.0]]) as usize,
            10,
        );
        c.eq_usize("heat is exactly ten", wanted.heat() as usize, 10);
        c.eq_usize("one witness is counted", wanted.witnesses([0.0; 3], &[[5.0, 0.0, 0.0]]), 1);
        c.eq_usize("ten heat is level one", wanted.level() as usize, 1);
        c.eq_usize("bounty is five per point", wanted.bounty() as usize, 50);
        c.eq_usize("level one sends two guards", wanted.guards() as usize, 2);

        // Bands: 35 is still level one, 45 is level two, 105 is level three.
        wanted.commit(Crime::Assault, [0.0; 3], &[[1.0, 0.0, 0.0]]);
        c.eq_usize("thirty-five heat stays level one", wanted.level() as usize, 1);
        wanted.commit(Crime::Theft, [0.0; 3], &[[1.0, 0.0, 0.0]]);
        c.eq_usize("forty heat reaches level two", wanted.level() as usize, 2);
        wanted.commit(Crime::Murder, [0.0; 3], &[[1.0, 0.0, 0.0]]);
        c.eq_usize("one hundred heat reaches level three", wanted.level() as usize, 3);
        c.eq_usize("bounty tracks the heat", wanted.bounty() as usize, 525);
        c.eq_usize("level three sends six guards", wanted.guards() as usize, 6);

        // The cooldown holds heat; the time after it decays.
        let mut cooling = Wanted::new();
        cooling.commit(Crime::Murder, [0.0; 3], &[[1.0, 0.0, 0.0]]);
        cooling.tick(7.0);
        c.eq_usize("heat holds during the cooldown", cooling.heat() as usize, 60);
        cooling.tick(3.0);
        c.close("decay starts after the cooldown", cooling.heat(), 58.0, 1e-9);
        cooling.tick(1000.0);
        c.eq_usize("heat stops at zero", cooling.heat() as usize, 0);
        c.eq_usize("zero heat is clean again", cooling.level() as usize, 0);
        cooling.tick(10.0);
        c.eq_usize("clean heat cannot go negative", cooling.heat() as usize, 0);

        // The line-of-sight callback can veto a witness inside the radius.
        let blocked = Wanted::new().with_los(|_scene, observer| observer[0] < 10.0);
        c.eq_usize(
            "a blocked observer does not witness",
            blocked.witnesses([0.0; 3], &[[15.0, 0.0, 0.0]]),
            0,
        );
        let mut unseen = Wanted::new().with_los(|_scene, observer| observer[0] < 10.0);
        c.eq_usize(
            "a blocked crime adds no heat",
            unseen.commit(Crime::Murder, [0.0; 3], &[[15.0, 0.0, 0.0]]) as usize,
            0,
        );
        c.eq_usize("the criminal stays clean", unseen.level() as usize, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        CrimeFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn level_bands_are_exact_at_every_edge() {
        let mut wanted = Wanted::new();
        for (heat, level) in [(0.0, 0), (9.9, 0), (10.0, 1), (39.9, 1), (40.0, 2), (99.9, 2), (100.0, 3)] {
            wanted.set_heat(heat);
            assert_eq!(wanted.level(), level, "heat {heat}");
        }
    }

    #[test]
    fn heat_decays_only_after_the_cooldown() {
        let mut wanted = Wanted::new();
        wanted.set_heat(20.0);
        wanted.commit(Crime::Theft, [0.0; 3], &[[1.0; 3]]);
        wanted.tick(8.0);
        assert_eq!(wanted.heat(), 30.0);
        wanted.tick(5.0);
        assert!((wanted.heat() - 25.0).abs() < 1e-9);
    }

    #[test]
    fn bounty_is_proportional_to_heat() {
        let mut wanted = Wanted::new();
        wanted.commit(Crime::Theft, [0.0; 3], &[[1.0; 3]]);
        assert_eq!(wanted.bounty(), 50);
        wanted.commit(Crime::Murder, [0.0; 3], &[[1.0; 3]]);
        assert_eq!(wanted.bounty(), 350);
    }

    #[test]
    fn witness_needs_radius_and_sight() {
        let wanted = Wanted::new().with_radius(10.0);
        assert_eq!(wanted.witnesses([0.0; 3], &[[9.0, 0.0, 0.0]]), 1);
        assert_eq!(wanted.witnesses([0.0; 3], &[[11.0, 0.0, 0.0]]), 0);
        let strict = Wanted::new().with_radius(10.0).with_los(|_, o| o[1] > 0.0);
        assert_eq!(strict.witnesses([0.0; 3], &[[5.0, 0.0, 0.0]]), 0);
        assert_eq!(strict.witnesses([0.0; 3], &[[5.0, 1.0, 0.0]]), 1);
    }
}
