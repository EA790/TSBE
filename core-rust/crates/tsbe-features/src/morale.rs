//! Morale system, ported from `games/battle/morale.ts`.
//!
//! Morale is a 0..100 pool with three bands. Shock lowers it immediately;
//! recovery is slow and stops once a unit has routed. Casualties, flanking and
//! the loss of a standard are the usual sources of shock.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoraleState {
    Steady,
    Shaken,
    Routing,
}

impl MoraleState {
    pub fn key(self) -> &'static str {
        match self {
            MoraleState::Steady => "steady",
            MoraleState::Shaken => "shaken",
            MoraleState::Routing => "routing",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Morale {
    pub value: f64,
    pub max: f64,
}

impl Default for Morale {
    fn default() -> Self {
        Self::new(100.0, 100.0)
    }
}

impl Morale {
    pub fn new(value: f64, max: f64) -> Self {
        Morale {
            value: clamp(value, 0.0, max),
            max,
        }
    }

    pub fn state(&self) -> MoraleState {
        let fraction = if self.max == 0.0 {
            0.0
        } else {
            self.value / self.max
        };
        if fraction <= 0.15 {
            MoraleState::Routing
        } else if fraction <= 0.4 {
            MoraleState::Shaken
        } else {
            MoraleState::Steady
        }
    }

    pub fn can_fight(&self) -> bool {
        self.state() != MoraleState::Routing
    }

    /// Immediate loss from a shock event.
    pub fn shock(&mut self, amount: f64) -> f64 {
        let before = self.value;
        self.value = clamp(self.value - amount.max(0.0), 0.0, self.max);
        before - self.value
    }

    /// Recovery over time; routed units do not recover on their own.
    pub fn update(&mut self, dt: f64) {
        if self.state() == MoraleState::Routing {
            return;
        }
        let rate = if self.state() == MoraleState::Shaken {
            4.0
        } else {
            2.0
        };
        self.value = clamp(self.value + rate * dt, 0.0, self.max);
    }

    /// A leader steadies the line.
    pub fn rally(&mut self, amount: f64) {
        self.value = clamp(self.value + amount.max(0.0), 0.0, self.max);
    }

    /// Casualties as a fraction of starting strength.
    pub fn from_casualties(&mut self, lost_fraction: f64) -> f64 {
        self.shock(clamp(lost_fraction, 0.0, 1.0) * 80.0)
    }

    /// Flanking and elevation multipliers are applied by the battle system.
    pub fn from_flank(&mut self, severity: f64) -> f64 {
        self.shock(18.0 * severity)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ShockInput {
    pub casualties: f64,
    pub flanked: bool,
    pub standard_lost: bool,
    pub general_alive: bool,
}

/// Combined shock for a round of battle.
pub fn battle_shock(input: ShockInput) -> f64 {
    let mut shock = clamp(input.casualties, 0.0, 1.0) * 60.0;
    if input.flanked {
        shock += 15.0;
    }
    if input.standard_lost {
        shock += 20.0;
    }
    if !input.general_alive {
        shock += 10.0;
    }
    shock.round()
}

pub struct MoraleFeature;

impl Feature for MoraleFeature {
    fn key(&self) -> &'static str {
        "morale"
    }

    fn name(&self) -> &'static str {
        "Morale system"
    }

    fn id(&self) -> u32 {
        37
    }

    fn group(&self) -> &'static str {
        "battle"
    }

    fn api(&self) -> &'static [&'static str] {
        &["Morale.shock", "update", "rally", "state", "battleShock"]
    }

    fn run(&self, c: &mut Checks) {
        let mut m = Morale::default();
        c.eq_str("starts steady", m.state().key(), "steady");
        c.ok("steady units fight", m.can_fight());

        m.shock(70.0);
        c.eq_str("heavy losses shake the unit", m.state().key(), "shaken");
        c.ok("shaken units still fight", m.can_fight());
        c.close("shock is subtracted", m.value, 30.0, 1e-9);

        m.update(1.0);
        c.ok("shaken units recover slowly", m.value > 30.0);

        m.shock(29.0);
        c.eq_str("low morale routs", m.state().key(), "routing");
        c.ok("routed units cannot fight", !m.can_fight());
        let before = m.value;
        m.update(10.0);
        c.close("rout does not self-recover", m.value, before, 1e-9);
        m.rally(50.0);
        c.ok("a leader can rally", m.value >= before + 50.0 - 1e-9);

        let mut ceiling = Morale::new(95.0, 100.0);
        ceiling.rally(100.0);
        c.close("rally clamps at max", ceiling.value, 100.0, 1e-9);

        let mut fallen = Morale::default();
        let lost = fallen.from_casualties(0.5);
        c.ok("casualties translate to shock", (39.0..=41.0).contains(&lost));
        let mut flanked = Morale::default();
        c.close("flanking shock scales", flanked.from_flank(2.0), 36.0, 1e-9);

        // Combined round shock.
        c.close(
            "a quiet round is no shock",
            battle_shock(ShockInput {
                casualties: 0.0,
                flanked: false,
                standard_lost: false,
                general_alive: true,
            }),
            0.0,
            1e-9,
        );
        c.ok(
            "casualties and flanking stack",
            battle_shock(ShockInput {
                casualties: 0.5,
                flanked: true,
                standard_lost: false,
                general_alive: true,
            }) > 40.0,
        );
        c.ok(
            "standard and general losses stack",
            battle_shock(ShockInput {
                casualties: 0.0,
                flanked: false,
                standard_lost: true,
                general_alive: false,
            }) == 30.0,
        );
        c.ok(
            "casualty shock is capped",
            battle_shock(ShockInput {
                casualties: 2.0,
                flanked: false,
                standard_lost: false,
                general_alive: true,
            }) <= 60.0,
        );
    }
}
