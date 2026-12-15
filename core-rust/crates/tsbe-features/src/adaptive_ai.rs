//! Adaptive AI, ported from `games/core/adaptiveAi.ts`.
//!
//! Two layers: a UCB1 bandit that learns which action earns the best response
//! in a situation, and a difficulty dial that follows results with hysteresis.
//! Selection is seeded, so a replay chooses the same actions.

use crate::rng::Rng;
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug)]
struct Arm {
    id: String,
    plays: u32,
    reward: f64,
}

#[derive(Clone, Debug)]
pub struct AiOptions {
    /// Exploration weight for UCB1.
    pub explore: f64,
    /// How far one result moves the difficulty dial.
    pub adapt_rate: f64,
}

impl Default for AiOptions {
    fn default() -> Self {
        AiOptions {
            explore: 1.2,
            adapt_rate: 0.06,
        }
    }
}

pub struct AdaptiveAi {
    rng: Rng,
    arms: Vec<Arm>,
    explore: f64,
    adapt_rate: f64,
    pulls: u32,
    dial: f64,
}

impl AdaptiveAi {
    pub fn new(rng: Rng, actions: &[&str], opts: AiOptions) -> Result<AdaptiveAi, String> {
        if actions.is_empty() {
            return Err("adaptive AI needs at least one action".into());
        }
        Ok(AdaptiveAi {
            rng,
            arms: actions
                .iter()
                .map(|id| Arm {
                    id: (*id).to_string(),
                    plays: 0,
                    reward: 0.0,
                })
                .collect(),
            explore: opts.explore,
            adapt_rate: opts.adapt_rate,
            pulls: 0,
            dial: 0.5,
        })
    }

    /// Current difficulty, 0 = gentle, 1 = ruthless.
    pub fn difficulty(&self) -> f64 {
        self.dial
    }

    fn score(&self, arm: &Arm, log_total: f64) -> f64 {
        if arm.plays == 0 {
            return f64::INFINITY;
        }
        arm.reward / arm.plays as f64
            + self.explore * (log_total / arm.plays as f64).sqrt()
    }

    /// UCB1. Unplayed arms are tried first in action order; once every arm has
    /// a pull, a seeded draw breaks exact ties.
    pub fn choose(&mut self) -> String {
        if let Some(index) = self.arms.iter().position(|arm| arm.plays == 0) {
            self.arms[index].plays += 1;
            self.pulls += 1;
            return self.arms[index].id.clone();
        }

        let log_total = (self.pulls.max(1) as f64).ln();
        let mut best = f64::NEG_INFINITY;
        for arm in &self.arms {
            best = best.max(self.score(arm, log_total));
        }
        let tied: Vec<usize> = self
            .arms
            .iter()
            .enumerate()
            .filter(|(_, arm)| self.score(arm, log_total) >= best - 1e-12)
            .map(|(index, _)| index)
            .collect();
        let choice = if tied.len() > 1 {
            self.rng.pick(&tied).unwrap_or(tied[0])
        } else {
            tied[0]
        };
        self.arms[choice].plays += 1;
        self.pulls += 1;
        self.arms[choice].id.clone()
    }

    /// Records a payoff in `[0, 1]` for an action.
    pub fn reward(&mut self, action: &str, value: f64) -> Result<(), String> {
        let arm = self
            .arms
            .iter_mut()
            .find(|arm| arm.id == action)
            .ok_or_else(|| format!("unknown action {action}"))?;
        arm.reward += clamp01(value);
        Ok(())
    }

    /// Nudges difficulty from a match result.
    pub fn observe(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Win => self.dial = clamp01(self.dial + self.adapt_rate),
            Outcome::Loss => self.dial = clamp01(self.dial - self.adapt_rate),
            Outcome::Draw => {}
        }
    }

    /// Mean payoff for an arm, or 0 if never pulled.
    pub fn mean(&self, action: &str) -> f64 {
        self.arms
            .iter()
            .find(|arm| arm.id == action)
            .map(|arm| if arm.plays > 0 { arm.reward / arm.plays as f64 } else { 0.0 })
            .unwrap_or(0.0)
    }

    /// The arm with the best observed mean, ignoring exploration.
    pub fn best_known(&self) -> Option<&str> {
        let mut best: Option<&Arm> = None;
        for arm in &self.arms {
            let mean = if arm.plays > 0 { arm.reward / arm.plays as f64 } else { -1.0 };
            let best_mean = best
                .map(|current| {
                    if current.plays > 0 {
                        current.reward / current.plays as f64
                    } else {
                        -1.0
                    }
                })
                .unwrap_or(f64::NEG_INFINITY);
            if mean > best_mean {
                best = Some(arm);
            }
        }
        best.map(|arm| arm.id.as_str())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Outcome {
    Win,
    Loss,
    Draw,
}

pub struct AdaptiveAiFeature;

impl Feature for AdaptiveAiFeature {
    fn key(&self) -> &'static str {
        "adaptive-ai"
    }

    fn name(&self) -> &'static str {
        "Adaptive AI"
    }

    fn id(&self) -> u32 {
        1
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "AdaptiveAi.choose",
            "AdaptiveAi.reward",
            "AdaptiveAi.observe",
            "AdaptiveAi.difficulty",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut ai = AdaptiveAi::new(Rng::new(7), &["hold", "flank", "charge"], AiOptions::default()).unwrap();
        c.eq_str("first choice explores in order", &ai.choose(), "hold");
        c.eq_str("second choice is a new arm", &ai.choose(), "flank");
        c.eq_str("third choice is the last new arm", &ai.choose(), "charge");

        let mut learning = AdaptiveAi::new(
            Rng::new(11),
            &["a", "b"],
            AiOptions {
                explore: 0.2,
                ..AiOptions::default()
            },
        )
        .unwrap();
        for _ in 0..120 {
            let pick = learning.choose();
            learning
                .reward(&pick, if pick == "b" { 1.0 } else { 0.1 })
                .unwrap();
        }
        c.eq_str("bandit finds the better arm", learning.best_known().unwrap_or(""), "b");
        c.ok("better arm keeps most of the payoff", learning.mean("b") > 0.75);

        let mut dial = AdaptiveAi::new(Rng::new(1), &["x"], AiOptions::default()).unwrap();
        for _ in 0..40 {
            dial.observe(Outcome::Win);
        }
        c.close("difficulty saturates on wins", dial.difficulty(), 1.0, 1e-9);
        for _ in 0..40 {
            dial.observe(Outcome::Loss);
        }
        c.close("difficulty bottoms out on losses", dial.difficulty(), 0.0, 1e-9);
        let before = dial.difficulty();
        dial.observe(Outcome::Draw);
        c.close("a draw is neutral", dial.difficulty(), before, 1e-12);

        let mut a = AdaptiveAi::new(Rng::new(99), &["p", "q", "r"], AiOptions::default()).unwrap();
        let mut b = AdaptiveAi::new(Rng::new(99), &["p", "q", "r"], AiOptions::default()).unwrap();
        let seq_a = [a.choose(), a.choose(), a.choose(), a.choose()];
        let seq_b = [b.choose(), b.choose(), b.choose(), b.choose()];
        c.ok("choices are reproducible", seq_a == seq_b);
    }
}
