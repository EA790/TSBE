//! Day/night cycle, ported from `games/sim/dayNight.ts`.
//!
//! Phase boundaries are exact comparisons, and dawn/dusk fire once per crossing:
//! a fast clock that skips a boundary in one step still fires it.

use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::lerp;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Night,
    Dawn,
    Day,
    Dusk,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Night => "night",
            Phase::Dawn => "dawn",
            Phase::Day => "day",
            Phase::Dusk => "dusk",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Tint {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct SkySample {
    pub phase: Phase,
    pub hour: f64,
    pub sun: f64,
    pub light: f64,
    pub tint: Tint,
}

const NIGHT: Tint = Tint { r: 0.08, g: 0.11, b: 0.22 };
const DAWN: Tint = Tint { r: 0.85, g: 0.55, b: 0.4 };
const DAY: Tint = Tint { r: 1.0, g: 0.97, b: 0.9 };
const DUSK: Tint = Tint { r: 0.8, g: 0.4, b: 0.35 };

/// Euclidean wrap into `[0, span)`; matches `core/math.wrap`.
fn wrap(value: f64, span: f64) -> f64 {
    ((value % span) + span) % span
}

pub struct DayNightCycle {
    pub hour: f64,
    pub rate: f64,
    dawn_fired: bool,
    dusk_fired: bool,
}

impl DayNightCycle {
    pub fn new(hour: f64, rate: f64) -> DayNightCycle {
        DayNightCycle {
            hour: wrap(hour, 24.0),
            rate: rate.max(0.0),
            dawn_fired: false,
            dusk_fired: false,
        }
    }

    pub fn phase(&self) -> Phase {
        if (5.0..8.0).contains(&self.hour) {
            Phase::Dawn
        } else if (8.0..17.0).contains(&self.hour) {
            Phase::Day
        } else if (17.0..20.0).contains(&self.hour) {
            Phase::Dusk
        } else {
            Phase::Night
        }
    }

    pub fn update(&mut self, dt: f64) -> Vec<&'static str> {
        let before = self.hour;
        self.hour = wrap(self.hour + dt * self.rate, 24.0);
        let mut events = Vec::new();
        let crossed = |target: f64| before <= target && self.hour >= target && self.hour > before;
        if crossed(5.0) && !self.dawn_fired {
            self.dawn_fired = true;
            self.dusk_fired = false;
            events.push("dawn");
        }
        if crossed(17.0) && !self.dusk_fired {
            self.dusk_fired = true;
            self.dawn_fired = false;
            events.push("dusk");
        }
        events
    }

    pub fn sample(&self) -> SkySample {
        let phase = self.phase();
        let sun = (((self.hour - 6.0) / 24.0) * std::f64::consts::PI * 2.0).sin();
        let tint = match phase {
            Phase::Dawn => {
                let t = (self.hour - 5.0) / 3.0;
                Tint {
                    r: lerp(DAWN.r, DAY.r, t),
                    g: lerp(DAWN.g, DAY.g, t),
                    b: lerp(DAWN.b, DAY.b, t),
                }
            }
            Phase::Dusk => {
                let t = (self.hour - 17.0) / 3.0;
                Tint {
                    r: lerp(DAY.r, DUSK.r, t),
                    g: lerp(DAY.g, DUSK.g, t),
                    b: lerp(DAY.b, DUSK.b, t),
                }
            }
            Phase::Day => DAY,
            Phase::Night => NIGHT,
        };
        let light = clamp01(0.15 + sun.max(0.0) * 0.85);
        SkySample {
            phase,
            hour: self.hour,
            sun,
            light,
            tint,
        }
    }

    pub fn darkness(&self) -> f64 {
        1.0 - self.sample().light
    }
}

pub struct DayNightFeature;

impl Feature for DayNightFeature {
    fn key(&self) -> &'static str {
        "day-night"
    }

    fn name(&self) -> &'static str {
        "Day/night cycle"
    }

    fn id(&self) -> u32 {
        39
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &["DayNightCycle.update", "sample", "phase", "darkness"]
    }

    fn run(&self, c: &mut Checks) {
        let noon = DayNightCycle::new(12.0, 24.0 / 600.0);
        c.eq_str("noon is day", noon.phase().as_str(), "day");
        c.ok("daylight is bright", noon.sample().light > 0.9);
        c.ok("sun is high", noon.sample().sun > 0.9);

        let midnight = DayNightCycle::new(0.0, 24.0 / 600.0);
        c.eq_str("midnight is night", midnight.phase().as_str(), "night");
        c.ok("night is dark", midnight.sample().light < 0.2);
        c.ok("darkness overlay is strong", midnight.darkness() > 0.8);

        c.eq_str("six is dawn", DayNightCycle::new(6.0, 24.0 / 600.0).phase().as_str(), "dawn");
        c.eq_str(
            "six in the evening is dusk",
            DayNightCycle::new(18.0, 24.0 / 600.0).phase().as_str(),
            "dusk",
        );
        c.ok(
            "dawn is warm",
            DayNightCycle::new(6.0, 24.0 / 600.0).sample().tint.r > 0.5,
        );

        let mut fast = DayNightCycle::new(4.9, 24.0);
        c.ok("dawn fires when crossed", fast.update(0.02) == vec!["dawn"]);
        c.ok("dawn does not repeat", fast.update(0.02).is_empty());
        c.eq_str("phase follows the clock", fast.phase().as_str(), "dawn");
        let mut wrapped = DayNightCycle::new(23.98, 1.0);
        wrapped.update(0.1);
        c.ok("clock wraps past midnight", wrapped.hour < 1.0);

        c.close("noon has no darkness", DayNightCycle::new(12.0, 1.0).darkness(), 0.0, 1e-12);
        c.ok(
            "evening darkens",
            DayNightCycle::new(20.0, 1.0).darkness() > 0.5,
        );

        let mut dusk = DayNightCycle::new(16.9, 24.0);
        c.ok("dusk fires", dusk.update(0.02) == vec!["dusk"]);
        c.close(
            "sun curve",
            DayNightCycle::new(12.0, 1.0).sample().sun,
            (((12.0 - 6.0) / 24.0) * std::f64::consts::PI * 2.0).sin(),
            1e-9,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_wraps() {
        let mut cycle = DayNightCycle::new(23.9, 1.0);
        cycle.update(1.0);
        assert!(cycle.hour < 1.0);
        assert_eq!(cycle.phase(), Phase::Night);
    }
}
