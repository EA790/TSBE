//! Utility AI.
//!
//! Each candidate action scores itself from weighted considerations; the highest
//! score wins. Scores are compared with an epsilon and ties break on the action
//! name, so a decision is reproducible even when two actions are equally urgent —
//! a coin flip in AI behaviour is untestable and feels unfair to a player.
//!
//! The consideration curve is smoothstep, not linear: an action that is only
//! slightly more urgent should not flip the decision on a rounding difference.

use crate::feature::{Checks, Feature};
use crate::math::{clamp, clamp01, smoothstep};

/// One input to a score, normalised to 0..1 by the caller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Consideration {
    pub name: &'static str,
    pub weight: f64,
    pub input: f64,
}

impl Consideration {
    pub fn new(name: &'static str, weight: f64, input: f64) -> Consideration {
        Consideration { name, weight, input }
    }

    /// Weighted, eased contribution. A zero weight contributes nothing; a
    /// negative weight would make an input a deterrent, so it is clamped.
    pub fn contribution(&self) -> f64 {
        let weight = clamp(self.weight, 0.0, 1.0);
        weight * smoothstep(clamp01(self.input))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub name: &'static str,
    /// A baseline score, so an action can be worth taking with no inputs.
    pub base: f64,
    pub considerations: Vec<Consideration>,
}

impl Action {
    pub fn new(name: &'static str, base: f64) -> Action {
        Action {
            name,
            base: clamp(base, 0.0, 1.0),
            considerations: Vec::new(),
        }
    }

    pub fn with(mut self, consideration: Consideration) -> Action {
        self.considerations.push(consideration);
        self
    }

    /// Base plus the sum of weighted contributions, kept inside 0..1.
    ///
    /// Weight is a multiplier, not a share: two considerations each at full
    /// strength can saturate an action, which is what makes urgency additive.
    pub fn score(&self) -> f64 {
        let total: f64 = self.considerations.iter().map(Consideration::contribution).sum();
        clamp01(self.base + total)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    pub name: &'static str,
    pub score: f64,
}

/// Highest score, ties broken alphabetically. `None` when there is nothing to do.
pub fn decide(actions: &[Action]) -> Option<Decision> {
    let mut best: Option<Decision> = None;
    for action in actions {
        let score = action.score();
        let candidate = Decision {
            name: action.name,
            score,
        };
        best = match best {
            None => Some(candidate),
            Some(current) => {
                if score > current.score + 1e-9
                    || ((score - current.score).abs() <= 1e-9 && candidate.name < current.name)
                {
                    Some(candidate)
                } else {
                    Some(current)
                }
            }
        };
    }
    best
}

/// Actions within `margin` of the best, best first — a UI can show three options
/// without the AI becoming indecisive on its own.
pub fn ranked(actions: &[Action], margin: f64) -> Vec<Decision> {
    let mut scored: Vec<Decision> = actions
        .iter()
        .map(|action| Decision {
            name: action.name,
            score: action.score(),
        })
        .collect();
    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.cmp(b.name))
    });
    let top = scored.first().map(|d| d.score).unwrap_or(0.0);
    scored.retain(|decision| top - decision.score <= margin);
    scored
}

pub struct AiFeature;

impl Feature for AiFeature {
    fn key(&self) -> &'static str {
        "ai"
    }

    fn name(&self) -> &'static str {
        "AI"
    }

    fn run(&self, c: &mut Checks) {
        let attack = Action::new("attack", 0.1)
            .with(Consideration::new("weakness", 0.9, 0.9))
            .with(Consideration::new("supply", 0.5, 0.6));
        let fortify = Action::new("fortify", 0.1).with(Consideration::new("threat", 0.8, 0.2));

        c.ok("a weighted consideration raises the score", attack.score() > 0.1);
        c.ok("the more pressing action wins", decide(&[attack.clone(), fortify.clone()]).map(|d| d.name) == Some("attack"));

        let weak = Action::new("attack", 0.1).with(Consideration::new("weakness", 1.0, 0.0));
        c.close("a zero input contributes nothing", weak.score(), 0.1, 1e-9);
        let full = Action::new("march", 0.0).with(Consideration::new("order", 1.0, 1.0));
        c.close("a full input contributes everything", full.score(), 1.0, 1e-9);
        let over = Action::new("march", 0.0).with(Consideration::new("order", 1.0, 5.0));
        c.close("an out-of-range input is clamped", over.score(), 1.0, 1e-9);
        let negative = Action::new("retreat", 0.0).with(Consideration::new("fear", -3.0, 1.0));
        c.close("a negative weight cannot invert a score", negative.score(), 0.0, 1e-9);
        let unweighted = Action::new("idle", 0.25).with(Consideration::new("nothing", 0.0, 1.0));
        c.close("an unweighted consideration is inert", unweighted.score(), 0.25, 1e-9);

        let alpha = Action::new("alpha", 0.6);
        let beta = Action::new("beta", 0.6);
        c.eq_str("a tie breaks alphabetically", decide(&[alpha, beta]).map(|d| d.name).unwrap_or(""), "alpha");

        c.ok("no actions means no decision", decide(&[]).is_none());
        let single = decide(&[Action::new("hold", 0.4)]);
        c.eq_str("one action is chosen", single.as_ref().map(|d| d.name).unwrap_or(""), "hold");
        c.close("a chosen score is the action score", single.map(|d| d.score).unwrap_or(-1.0), 0.4, 1e-9);

        let ranked_list = ranked(
            &[
                Action::new("attack", 0.8),
                Action::new("fortify", 0.7),
                Action::new("rest", 0.05),
            ],
            0.15,
        );
        c.ok("ranking keeps the best first", ranked_list.first().map(|d| d.name) == Some("attack"));
        c.ok("ranking drops distant options", ranked_list.iter().all(|d| d.name != "rest"));
        c.ok("ranking keeps close options", ranked_list.len() >= 2);

        // A weight of 0.5 versus 1.0 on the same input must score differently.
        let half = Action::new("half", 0.0).with(Consideration::new("x", 0.5, 0.8));
        let whole = Action::new("whole", 0.0).with(Consideration::new("x", 1.0, 0.8));
        c.close("weight scales the contribution", half.score(), smoothstep(0.8) * 0.5, 1e-9);
        c.close("a full weight uses the whole curve", whole.score(), smoothstep(0.8), 1e-9);

        let repeat = decide(&[Action::new("a", 0.3), Action::new("b", 0.7)]);
        let again = decide(&[Action::new("a", 0.3), Action::new("b", 0.7)]);
        c.eq_str("decisions are reproducible", &format!("{repeat:?}"), &format!("{again:?}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_action_wins() {
        let low = Action::new("low", 0.2);
        let high = Action::new("high", 0.9);
        assert_eq!(decide(&[low, high]).unwrap().name, "high");
    }

    #[test]
    fn ranking_respects_the_margin() {
        let list = ranked(&[Action::new("a", 0.9), Action::new("b", 0.5)], 0.1);
        assert_eq!(list.len(), 1);
    }
}
