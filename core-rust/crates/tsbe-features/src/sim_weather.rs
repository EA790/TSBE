//! Weather, ported from `games/sim/weather.ts`.
//!
//! The system is a Markov chain over six kinds. A kind holds for a minimum number
//! of hours (six by default) before the table is consulted, and one RNG draw per
//! transition keeps a seed replayable across both implementations.

use tsbe_core::feature::{Checks, Feature};

use crate::rng::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeatherKind {
    Clear,
    Cloud,
    Rain,
    Storm,
    Fog,
    Snow,
}

impl WeatherKind {
    pub fn as_str(self) -> &'static str {
        match self {
            WeatherKind::Clear => "clear",
            WeatherKind::Cloud => "cloud",
            WeatherKind::Rain => "rain",
            WeatherKind::Storm => "storm",
            WeatherKind::Fog => "fog",
            WeatherKind::Snow => "snow",
        }
    }

    fn index(self) -> usize {
        match self {
            WeatherKind::Clear => 0,
            WeatherKind::Cloud => 1,
            WeatherKind::Rain => 2,
            WeatherKind::Storm => 3,
            WeatherKind::Fog => 4,
            WeatherKind::Snow => 5,
        }
    }
}

#[derive(Clone, Debug)]
pub struct WeatherProfile {
    pub movement: f64,
    pub visibility: f64,
    pub morale: f64,
    pub next: Vec<(WeatherKind, f64)>,
    pub min_hours: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeatherModifiers {
    pub movement: f64,
    pub visibility: f64,
    pub morale: f64,
}

/// The default temperate table, matching `WET_CLIMATE`.
pub fn wet_climate() -> [WeatherProfile; 6] {
    [
        WeatherProfile { movement: 1.0, visibility: 1.0, morale: 1.0, next: vec![(WeatherKind::Cloud, 4.0), (WeatherKind::Clear, 6.0)], min_hours: None },
        WeatherProfile { movement: 1.0, visibility: 0.95, morale: 1.0, next: vec![(WeatherKind::Clear, 3.0), (WeatherKind::Rain, 5.0), (WeatherKind::Fog, 1.0)], min_hours: None },
        WeatherProfile { movement: 0.85, visibility: 0.7, morale: 0.95, next: vec![(WeatherKind::Cloud, 4.0), (WeatherKind::Storm, 2.0)], min_hours: None },
        WeatherProfile { movement: 0.6, visibility: 0.4, morale: 0.8, next: vec![(WeatherKind::Rain, 5.0), (WeatherKind::Cloud, 2.0)], min_hours: Some(2.0) },
        WeatherProfile { movement: 0.8, visibility: 0.3, morale: 0.95, next: vec![(WeatherKind::Cloud, 5.0), (WeatherKind::Clear, 2.0)], min_hours: Some(2.0) },
        WeatherProfile { movement: 0.55, visibility: 0.5, morale: 0.85, next: vec![(WeatherKind::Clear, 3.0), (WeatherKind::Cloud, 3.0)], min_hours: Some(3.0) },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

pub struct WeatherSystem {
    rng: Rng,
    table: [WeatherProfile; 6],
    current: WeatherKind,
    held: f64,
}

impl WeatherSystem {
    pub fn new(rng: Rng, table: [WeatherProfile; 6], start: WeatherKind) -> WeatherSystem {
        WeatherSystem {
            rng,
            table,
            current: start,
            held: 0.0,
        }
    }

    pub fn kind(&self) -> WeatherKind {
        self.current
    }

    pub fn profile(&self) -> &WeatherProfile {
        &self.table[self.current.index()]
    }

    /// Adds hours and consults the transition table once the minimum hold has
    /// elapsed. A hold that is not yet over returns the current kind unchanged.
    pub fn advance(&mut self, hours: f64) -> WeatherKind {
        self.held += hours;
        let min = self.profile().min_hours.unwrap_or(6.0);
        if self.held < min {
            return self.current;
        }
        self.held = 0.0;
        let entries = self.profile().next.clone();
        let total: f64 = entries.iter().map(|(_, weight)| weight).sum();
        if total <= 0.0 {
            return self.current;
        }
        if let Some(next) = self.rng.weighted(&entries) {
            self.current = next;
        }
        self.current
    }

    pub fn modifiers(&self) -> WeatherModifiers {
        let profile = self.profile();
        WeatherModifiers {
            movement: profile.movement,
            visibility: profile.visibility,
            morale: profile.morale,
        }
    }

    /// The kind a season opens with. Separate from `advance` so content can pick
    /// a plausible first day without simulating a week of weather.
    pub fn seasonal(rng: &mut Rng, season: Season) -> WeatherKind {
        let entries: &[(WeatherKind, f64)] = match season {
            Season::Spring => &[(WeatherKind::Clear, 4.0), (WeatherKind::Cloud, 4.0), (WeatherKind::Rain, 3.0)],
            Season::Summer => &[(WeatherKind::Clear, 7.0), (WeatherKind::Cloud, 2.0), (WeatherKind::Storm, 1.0)],
            Season::Autumn => &[(WeatherKind::Cloud, 4.0), (WeatherKind::Rain, 4.0), (WeatherKind::Fog, 2.0)],
            Season::Winter => &[(WeatherKind::Snow, 4.0), (WeatherKind::Fog, 3.0), (WeatherKind::Clear, 2.0), (WeatherKind::Cloud, 3.0)],
        };
        rng.weighted(entries).unwrap_or(WeatherKind::Clear)
    }
}

pub struct WeatherFeature;

impl Feature for WeatherFeature {
    fn key(&self) -> &'static str {
        "weather"
    }

    fn name(&self) -> &'static str {
        "Weather system"
    }

    fn id(&self) -> u32 {
        38
    }

    fn group(&self) -> &'static str {
        "systems"
    }

    fn api(&self) -> &'static [&'static str] {
        &["WeatherSystem.advance", "modifiers", "WeatherSystem.seasonal"]
    }

    fn run(&self, c: &mut Checks) {
        let mut weather = WeatherSystem::new(Rng::new(12), wet_climate(), WeatherKind::Clear);
        c.eq_str("starts clear", weather.kind().as_str(), "clear");
        let clear = weather.modifiers();
        c.ok(
            "clear has no penalty",
            clear == (WeatherModifiers { movement: 1.0, visibility: 1.0, morale: 1.0 }),
        );

        let stayed = weather.advance(1.0);
        c.eq_str("weather holds for the minimum duration", stayed.as_str(), "clear");
        let changed = weather.advance(6.0);
        c.ok("weather eventually changes", changed != WeatherKind::Clear);
        c.ok(
            "transition follows the table",
            matches!(changed, WeatherKind::Cloud | WeatherKind::Clear),
        );

        let mut storm = WeatherSystem::new(Rng::new(1), wet_climate(), WeatherKind::Storm);
        c.ok("storm slows movement", storm.modifiers().movement < 1.0);
        c.ok("storm hurts visibility", storm.modifiers().visibility < 0.5);
        c.eq_str("storm has a two-hour minimum", storm.advance(1.0).as_str(), "storm");
        c.ok("storm passes after its hold", storm.advance(2.0) != WeatherKind::Storm);

        let mut a = WeatherSystem::new(Rng::new(99), wet_climate(), WeatherKind::Clear);
        let mut b = WeatherSystem::new(Rng::new(99), wet_climate(), WeatherKind::Clear);
        let seq_a: Vec<WeatherKind> = (0..12).map(|_| a.advance(4.0)).collect();
        let seq_b: Vec<WeatherKind> = (0..12).map(|_| b.advance(4.0)).collect();
        c.ok("same seed produces the same weather", seq_a == seq_b);

        let winter = WeatherSystem::seasonal(&mut Rng::new(3), Season::Winter);
        c.ok(
            "winter picks a winter state",
            matches!(
                winter,
                WeatherKind::Snow | WeatherKind::Fog | WeatherKind::Clear | WeatherKind::Cloud
            ),
        );
        let fog = WeatherSystem::new(Rng::new(1), wet_climate(), WeatherKind::Fog);
        c.close("fog visibility", fog.modifiers().visibility, 0.3, 1e-12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kind_holds_before_transitioning() {
        let mut weather = WeatherSystem::new(Rng::new(4), wet_climate(), WeatherKind::Snow);
        // Snow has a three-hour minimum.
        assert_eq!(weather.advance(2.0), WeatherKind::Snow);
        assert_ne!(weather.advance(1.5), WeatherKind::Snow);
    }
}
