//! farming — day-stepped crop growth with soil, water, weather and seasons.
//!
//! Growth is a 0..1 scalar advanced once per day:
//! `base * (0.5+fertility) * water * (0.4+0.6*season_fit) * (0.5+0.5*health)`.
//! Water below 0.2 throttles growth to 20%; rain refills moisture, drought drains
//! it, storms cost health. A crop is harvestable at growth >= 0.85 with health
//! above 0.2. Yield is closed-form `base * (0.6+0.4*fertility) * season_fit *
//! health * variance`, with the variance from a deterministic LCG so replays
//! match. Harvest resets the plant to seed.
//!
//! Simplified: one crop per plot, no pests, no crop rotation, no soil nutrient
//! chemistry, and weather is supplied by the caller rather than simulated.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Season {
    Spring,
    Summer,
    Autumn,
    Winter,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weather {
    Clear,
    Rain,
    Storm,
    Drought,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CropKind {
    Wheat,
    Corn,
    Pumpkin,
    Berry,
}

impl CropKind {
    /// Units at ideal fertility and season before variance.
    pub fn base_yield(self) -> u32 {
        match self {
            CropKind::Wheat => 5,
            CropKind::Corn => 3,
            CropKind::Pumpkin => 1,
            CropKind::Berry => 8,
        }
    }
    /// Growth per day at neutral fertility/water/health.
    pub fn base_growth(self) -> f64 {
        match self {
            CropKind::Wheat => 0.16,
            CropKind::Corn => 0.14,
            CropKind::Pumpkin => 0.09,
            CropKind::Berry => 0.12,
        }
    }
    /// 1.0 in the preferred season down to 0.1 in winter.
    pub fn season_fit(self, season: Season) -> f64 {
        use CropKind::*;
        use Season::*;
        match (self, season) {
            (Wheat, Summer) | (Corn, Summer) => 1.0,
            (Pumpkin, Autumn) => 1.0,
            (Berry, Spring) => 1.0,
            (Wheat, Spring) | (Berry, Summer) | (Pumpkin, Summer) => 0.8,
            (Corn, Autumn) | (Wheat, Autumn) | (Berry, Autumn) => 0.6,
            (Pumpkin, Spring) => 0.5,
            (_, Winter) => 0.1,
            _ => 0.5,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Soil {
    pub fertility: f64,
}

impl Soil {
    pub fn new(fertility: f64) -> Self {
        Soil { fertility: fertility.clamp(0.0, 1.0) }
    }
    pub fn fertilise(&mut self, amount: f64) {
        self.fertility = (self.fertility + amount).clamp(0.0, 1.0);
    }
}

#[derive(Clone, Debug)]
pub struct Crop {
    pub kind: CropKind,
    pub growth: f64,
    pub health: f64,
    pub moisture: f64,
    pub stage: usize,
    pub planted_day: u32,
}

pub const STAGE_NAMES: [&str; 5] = ["seed", "sprout", "growing", "ripening", "mature"];

pub fn stage_for(growth: f64) -> usize {
    if growth >= 0.85 {
        4
    } else if growth >= 0.6 {
        3
    } else if growth >= 0.25 {
        2
    } else if growth > 0.0 {
        1
    } else {
        0
    }
}

impl Crop {
    pub fn new(kind: CropKind) -> Self {
        Crop { kind, growth: 0.0, health: 1.0, moisture: 0.6, stage: 0, planted_day: 0 }
    }

    pub fn mature(&self) -> bool {
        self.growth >= 0.85 && self.health > 0.2
    }

    pub fn stage_name(&self) -> &'static str {
        STAGE_NAMES[self.stage.min(4)]
    }

    pub fn water(&mut self, amount: f64) -> f64 {
        self.moisture = (self.moisture + amount.max(0.0)).clamp(0.0, 1.0);
        self.moisture
    }

    /// Advances one day; returns the growth added. Weather is applied before the
    /// growth calculation, which is why rain helps on the day it falls.
    pub fn advance_day(&mut self, soil: &Soil, weather: Weather, season: Season) -> f64 {
        let (water_delta, growth_mult, health_delta) = match weather {
            Weather::Clear => (-0.12, 1.0, 0.01),
            Weather::Rain => (0.35, 1.05, 0.01),
            Weather::Storm => (0.25, 0.8, -0.05),
            Weather::Drought => (-0.3, 0.4, -0.03),
        };
        self.moisture = (self.moisture + water_delta).clamp(0.0, 1.0);
        let water = if self.moisture < 0.2 { 0.2 } else { 1.0 };
        let fit = self.kind.season_fit(season);
        let rate = self.kind.base_growth()
            * (0.5 + soil.fertility.clamp(0.0, 1.0))
            * water
            * (0.4 + 0.6 * fit)
            * (0.5 + 0.5 * self.health)
            * growth_mult;
        self.growth = (self.growth + rate).min(1.0);
        self.health = (self.health + health_delta).clamp(0.0, 1.0);
        self.stage = stage_for(self.growth);
        rate
    }

    /// Deterministic 0..1 roll from a seed, used only for harvest variance.
    pub fn harvest(&mut self, soil: &Soil, season: Season, seed: u64) -> Result<Harvest, &'static str> {
        if !self.mature() {
            return Err("not mature");
        }
        let base = self.kind.base_yield() as f64;
        let units = (base
            * (0.6 + 0.4 * soil.fertility.clamp(0.0, 1.0))
            * self.kind.season_fit(season)
            * (0.7 + 0.3 * self.health)
            * (0.9 + 0.2 * roll01(seed)))
            .floor();
        if units < 1.0 {
            return Err("no yield");
        }
        self.growth = 0.0;
        self.stage = 0;
        self.health = 1.0;
        self.moisture = 0.5;
        Ok(Harvest { kind: self.kind, units: units as u32 })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Harvest {
    pub kind: CropKind,
    pub units: u32,
}

pub fn roll01(seed: u64) -> f64 {
    let mixed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    ((mixed >> 11) as f64) / ((1u64 << 53) as f64)
}

fn grown(kind: CropKind) -> Crop {
    Crop { kind, growth: 1.0, health: 1.0, moisture: 0.8, stage: 4, planted_day: 0 }
}

pub struct FarmingFeature;

impl Feature for FarmingFeature {
    fn key(&self) -> &'static str {
        "studio.p7.farming"
    }
    fn name(&self) -> &'static str {
        "Farming"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn run(&self, c: &mut Checks) {
        c.eq_usize("zero growth is the seed stage", stage_for(0.0), 0);
        c.eq_usize("growth maps to a stage", stage_for(0.3), 2);
        c.eq_usize("ripe crops reach the last stage", stage_for(0.9), 4);

        let soil = Soil::new(0.5);
        let mut crop = Crop::new(CropKind::Wheat);
        let added = crop.advance_day(&soil, Weather::Clear, Season::Summer);
        c.close("one clear summer day grows wheat", added, 0.16, 1e-12);
        c.eq_str("the crop sprouts after a day", crop.stage_name(), "sprout");
        c.ok("growth is capped at one", crop.growth <= 1.0);

        let mut rich = Crop::new(CropKind::Wheat);
        let passed = rich.advance_day(&Soil::new(1.0), Weather::Clear, Season::Summer);
        c.ok("fertile soil grows faster", passed > added);

        let mut dry = Crop::new(CropKind::Wheat);
        dry.moisture = 0.1;
        let starved = dry.advance_day(&Soil::new(0.5), Weather::Clear, Season::Summer);
        c.ok("dry soil throttles growth", starved < added * 0.3);

        let mut wet = Crop::new(CropKind::Wheat);
        wet.moisture = 0.1;
        wet.advance_day(&Soil::new(0.5), Weather::Rain, Season::Summer);
        c.ok("rain refills moisture", wet.moisture > 0.4);

        let mut storm = Crop::new(CropKind::Wheat);
        storm.advance_day(&Soil::new(0.5), Weather::Storm, Season::Summer);
        c.ok("storms damage crop health", storm.health < 1.0);

        let mut immature = Crop::new(CropKind::Wheat);
        c.ok(
            "immature crops cannot be harvested",
            immature.harvest(&soil, Season::Summer, 1).is_err(),
        );

        let mut ready = grown(CropKind::Wheat);
        let harvest = ready.harvest(&soil, Season::Summer, 7).expect("mature");
        c.ok("a mature crop yields units", harvest.units >= 1);
        c.eq_usize("harvest resets the plant", ready.stage, 0);
        c.close("harvest resets growth", ready.growth, 0.0, 1e-12);

        let summer = grown(CropKind::Wheat).harvest(&soil, Season::Summer, 9).unwrap();
        let autumn = grown(CropKind::Wheat).harvest(&soil, Season::Autumn, 9).unwrap();
        c.ok("the preferred season yields more", summer.units > autumn.units);

        let same_seed = grown(CropKind::Wheat).harvest(&soil, Season::Summer, 11).unwrap();
        let replay = grown(CropKind::Wheat).harvest(&soil, Season::Summer, 11).unwrap();
        c.eq_usize("harvest variance is reproducible", replay.units as usize, same_seed.units as usize);

        let mut lot = Soil::new(0.4);
        lot.fertilise(0.3);
        lot.fertilise(1.0);
        c.close("fertility saturates at one", lot.fertility, 1.0, 1e-12);
        let mut watered = Crop::new(CropKind::Berry);
        watered.water(2.0);
        c.close("watering saturates moisture", watered.moisture, 1.0, 1e-12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&FarmingFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 8);
    }

    #[test]
    fn stages_are_monotonic() {
        let mut previous = 0;
        for growth in [0.0, 0.1, 0.25, 0.59, 0.6, 0.85, 1.0] {
            let stage = stage_for(growth);
            assert!(stage >= previous);
            previous = stage;
        }
        assert_eq!(stage_for(0.0), 0);
        assert_eq!(stage_for(1.0), 4);
    }

    #[test]
    fn yield_uses_season_fertility_and_seed() {
        let low = Soil::new(0.2);
        let high = Soil::new(1.0);
        let a = grown(CropKind::Wheat).harvest(&low, Season::Summer, 3).unwrap();
        let b = grown(CropKind::Wheat).harvest(&high, Season::Summer, 3).unwrap();
        assert!(b.units > a.units);
        let c = grown(CropKind::Wheat).harvest(&high, Season::Winter, 3);
        assert!(c.is_err() || c.unwrap().units < b.units);
    }

    #[test]
    fn weather_changes_moisture_and_health() {
        let mut crop = Crop::new(CropKind::Corn);
        crop.moisture = 0.5;
        crop.advance_day(&Soil::new(0.5), Weather::Drought, Season::Summer);
        assert!(crop.moisture < 0.5);
        assert!(crop.health < 1.0);
        crop.advance_day(&Soil::new(0.5), Weather::Rain, Season::Summer);
        assert!(crop.moisture > 0.5);
    }
}
