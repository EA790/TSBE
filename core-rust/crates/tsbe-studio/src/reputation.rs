//! reputation — faction scores, named standing bands, rivals and decay.
//!
//! Scores are integers clamped to `[-100, 100]`. A score maps to a named band
//! at fixed boundaries, so the UI never has to decide what "mostly friendly"
//! means. Helping one faction can penalise its rivals: each started group of
//! ten positive points costs every rival two points. Scores drift back toward
//! zero by 10% per in-game day, truncated toward zero so a small positive score
//! can never become negative (or vice versa).
//!
//! Simplified: rivalry is a declared list rather than a matrix, penalties are
//! integer and one-way (only positive aid triggers them), and decay is a single
//! global rate with no per-faction drift. No quest or crime integration lives
//! here; other systems call `apply`. Those are Designed rows.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

pub const MIN_SCORE: i64 = -100;
pub const MAX_SCORE: i64 = 100;
/// Points taken from a rival for each full ten points of positive aid.
pub const RIVAL_PENALTY_PER_TEN: i64 = 2;
/// Multiplier applied per in-game day.
pub const DECAY_PER_DAY: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Standing {
    Hated,
    Hostile,
    Neutral,
    Friendly,
    Allied,
}

impl Standing {
    /// `score < -50` Hated, `-50..0` Hostile, `0..25` Neutral,
    /// `25..75` Friendly, `>= 75` Allied.
    pub fn from_score(score: i64) -> Standing {
        if score < -50 {
            Standing::Hated
        } else if score < 0 {
            Standing::Hostile
        } else if score < 25 {
            Standing::Neutral
        } else if score < 75 {
            Standing::Friendly
        } else {
            Standing::Allied
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Standing::Hated => "hated",
            Standing::Hostile => "hostile",
            Standing::Neutral => "neutral",
            Standing::Friendly => "friendly",
            Standing::Allied => "allied",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Reputation {
    /// Sorted by faction id.
    scores: BTreeMap<String, i64>,
    /// Declared rivals, mutual and de-duplicated.
    rivals: BTreeMap<String, Vec<String>>,
}

impl Reputation {
    pub fn new() -> Reputation {
        Reputation { scores: BTreeMap::new(), rivals: BTreeMap::new() }
    }

    /// Seeds a faction at a score. Existing scores are left alone.
    pub fn add_faction(&mut self, faction: &str, score: i64) {
        self.scores.entry(faction.to_string()).or_insert(clamp(score));
    }

    pub fn score(&self, faction: &str) -> i64 {
        self.scores.get(faction).copied().unwrap_or(0)
    }

    pub fn standing(&self, faction: &str) -> Standing {
        Standing::from_score(self.score(faction))
    }

    /// Declares `a` and `b` as rivals of each other.
    pub fn add_rival(&mut self, a: &str, b: &str) {
        if a == b {
            return;
        }
        link(&mut self.rivals, a, b);
        link(&mut self.rivals, b, a);
    }

    pub fn rivals(&self, faction: &str) -> &[String] {
        self.rivals.get(faction).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Applies a delta and its rival penalties, returning the faction's new
    /// score. The score is clamped; rivals are only penalised for positive aid,
    /// and never below the floor.
    pub fn apply(&mut self, faction: &str, delta: i64) -> i64 {
        let current = self.score(faction);
        let updated = clamp(current + delta);
        self.scores.insert(faction.to_string(), updated);

        if delta > 0 {
            let penalty = (delta / 10) * RIVAL_PENALTY_PER_TEN;
            if penalty > 0 {
                for rival in self.rivals(faction).to_vec() {
                    let rival_score = clamp(self.score(&rival) - penalty);
                    self.scores.insert(rival, rival_score);
                }
            }
        }
        updated
    }

    /// Exponential drift toward zero over `days` in-game days. Truncation is
    /// toward zero, so the sign never flips.
    pub fn decay(&mut self, days: u32) {
        if days == 0 {
            return;
        }
        let factor = DECAY_PER_DAY.powi(days.min(1000) as i32);
        for score in self.scores.values_mut() {
            let moved = (*score as f64 * factor).trunc() as i64;
            *score = moved;
        }
    }

    /// Hostile or worse factions refuse entry.
    pub fn can_enter(&self, faction: &str) -> bool {
        self.standing(faction) >= Standing::Neutral
    }
}

fn clamp(score: i64) -> i64 {
    score.clamp(MIN_SCORE, MAX_SCORE)
}

fn link(map: &mut BTreeMap<String, Vec<String>>, from: &str, to: &str) {
    let entry = map.entry(from.to_string()).or_default();
    if !entry.iter().any(|existing| existing == to) {
        entry.push(to.to_string());
        entry.sort();
    }
}

/// The factions used by the feature run and the tests.
pub fn sample_reputation() -> Reputation {
    let mut rep = Reputation::new();
    rep.add_faction("guild", 0);
    rep.add_faction("thieves", 0);
    rep.add_faction("town", 30);
    rep.add_faction("cult", -60);
    rep.add_rival("guild", "thieves");
    rep
}

pub struct ReputationFeature;

impl Feature for ReputationFeature {
    fn key(&self) -> &'static str {
        "studio.p7.reputation"
    }
    fn name(&self) -> &'static str {
        "reputation"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "Reputation::apply",
            "Reputation::standing",
            "Reputation::rivals",
            "Reputation::decay",
            "Reputation::can_enter",
        ]
    }
    fn run(&self, c: &mut Checks) {
        // Every boundary is pinned: the bands are half-open intervals.
        let bands = [
            (-100, Standing::Hated),
            (-51, Standing::Hated),
            (-50, Standing::Hostile),
            (-1, Standing::Hostile),
            (0, Standing::Neutral),
            (24, Standing::Neutral),
            (25, Standing::Friendly),
            (74, Standing::Friendly),
            (75, Standing::Allied),
            (100, Standing::Allied),
        ];
        for (score, expected) in bands {
            c.eq_str(
                &format!("score {score} maps to a band"),
                Standing::from_score(score).label(),
                expected.label(),
            );
        }

        let mut rep = sample_reputation();
        c.eq_usize("zero scores neutral", rep.score("guild") as usize, 0);
        c.eq_str("guild starts neutral", rep.standing("guild").label(), "neutral");
        c.eq_str("town starts friendly", rep.standing("town").label(), "friendly");
        c.eq_str("cult starts hated", rep.standing("cult").label(), "hated");
        c.eq_usize("unknown factions read as zero", rep.score("nobody") as usize, 0);

        // A delta moves the band.
        c.eq_usize("apply returns the new score", rep.apply("guild", 30) as usize, 30);
        c.eq_str("guild is now friendly", rep.standing("guild").label(), "friendly");
        rep.apply("guild", 50);
        c.eq_str("guild reaches allied", rep.standing("guild").label(), "allied");
        rep.apply("guild", 500);
        c.eq_usize("scores clamp at the ceiling", rep.score("guild") as usize, MAX_SCORE as usize);

        // Rival penalties land on the rival only.
        let mut feud = sample_reputation();
        feud.apply("guild", 10);
        c.eq_usize("the helped faction gains ten", feud.score("guild") as usize, 10);
        c.close("the rival loses two", feud.score("thieves") as f64, -2.0, 0.0);
        c.eq_usize("a third faction is untouched", feud.score("town") as usize, 30);
        c.eq_usize("rivals are mutual", feud.rivals("thieves").len(), 1);
        c.eq_str("and name the right faction", &feud.rivals("guild")[0], "thieves");

        // Decay shrinks magnitude and never crosses zero.
        let mut drifting = sample_reputation();
        drifting.apply("town", 10);
        drifting.decay(1);
        c.eq_usize("a day costs ten percent", drifting.score("town") as usize, 36);
        let mut negative = Reputation::new();
        negative.add_faction("foe", -20);
        negative.decay(1);
        c.close("negative scores drift up", negative.score("foe") as f64, -18.0, 0.0);
        negative.decay(1000);
        c.eq_usize("decay stops at zero", negative.score("foe") as usize, 0);
        let mut untouched = sample_reputation();
        untouched.decay(0);
        c.eq_usize("zero days changes nothing", untouched.score("town") as usize, 30);

        // Hostility blocks entry.
        c.ok("town allows entry", rep.can_enter("town"));
        c.ok("the cult blocks entry", !rep.can_enter("cult"));
        rep.apply("town", -60);
        c.ok("a hostile town blocks entry", !rep.can_enter("town"));
        c.ok("unknown factions allow entry", rep.can_enter("nobody"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        ReputationFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn thresholds_are_exact_at_every_edge() {
        assert_eq!(Standing::from_score(-100), Standing::Hated);
        assert_eq!(Standing::from_score(-50), Standing::Hostile);
        assert_eq!(Standing::from_score(-1), Standing::Hostile);
        assert_eq!(Standing::from_score(0), Standing::Neutral);
        assert_eq!(Standing::from_score(24), Standing::Neutral);
        assert_eq!(Standing::from_score(25), Standing::Friendly);
        assert_eq!(Standing::from_score(74), Standing::Friendly);
        assert_eq!(Standing::from_score(75), Standing::Allied);
    }

    #[test]
    fn rival_penalty_scales_per_full_ten_points() {
        let mut rep = sample_reputation();
        rep.apply("guild", 9);
        assert_eq!(rep.score("thieves"), 0);
        rep.apply("guild", 11);
        // 11 is one full ten on its own; 9+11 never combined.
        assert_eq!(rep.score("thieves"), -2);
        assert_eq!(rep.score("guild"), 20);
    }

    #[test]
    fn decay_is_toward_zero_on_both_signs() {
        let mut rep = Reputation::new();
        rep.add_faction("a", 20);
        rep.add_faction("b", -20);
        rep.decay(1);
        assert_eq!(rep.score("a"), 18);
        assert_eq!(rep.score("b"), -18);
        rep.decay(50);
        assert_eq!(rep.score("a"), 0);
        assert_eq!(rep.score("b"), 0);
    }

    #[test]
    fn entry_needs_neutral_or_better() {
        let mut rep = Reputation::new();
        rep.add_faction("gate", -1);
        assert!(!rep.can_enter("gate"));
        rep.apply("gate", 1);
        assert!(rep.can_enter("gate"));
        assert_eq!(rep.standing("gate"), Standing::Neutral);
    }
}
