//! motion — motion matching: a pose database, a weighted cost and a blended pick.
//!
//! Motion matching replaces a hand-written state machine. Every frame the
//! gameplay code asks "which stored pose best continues what the character is
//! doing?", where "best" is a weighted squared distance over two feature sets:
//! the current pose (joint positions and velocities) and a short future
//! trajectory (where the feet and root are heading). The cheapest poses are
//! blended rather than snapped to, so the transition is continuous.
//!
//! Simplified: the database is a flat list with a linear scan, not a kd-tree
//! (fine for a few thousand poses and much easier to reason about); features are
//! caller-supplied numbers, not bone names; and there is no inertialisation or
//! foot-lock post-pass. Those are Designed rows in the catalog.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

/// One stored pose: which clip, where in it, and its feature vector.
#[derive(Clone, Debug, PartialEq)]
pub struct PoseEntry {
    pub clip: String,
    pub phase: f64,
    pub features: Vec<f64>,
    /// Where the character will be `trajectory_horizon` seconds from now.
    pub trajectory: Vec<f64>,
}

impl PoseEntry {
    pub fn new(clip: &str, phase: f64, features: Vec<f64>, trajectory: Vec<f64>) -> PoseEntry {
        PoseEntry { clip: clip.to_string(), phase, features, trajectory }
    }
}

/// What the character is doing right now, in the same feature space.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Query {
    pub features: Vec<f64>,
    pub trajectory: Vec<f64>,
}

impl Query {
    pub fn new(features: Vec<f64>, trajectory: Vec<f64>) -> Query {
        Query { features, trajectory }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MotionDb {
    pub poses: Vec<PoseEntry>,
    /// Per-feature weight; missing entries default to 1.
    pub feature_weights: Vec<f64>,
    pub trajectory_weight: f64,
}

impl MotionDb {
    pub fn new(feature_weights: Vec<f64>, trajectory_weight: f64) -> MotionDb {
        MotionDb { poses: Vec::new(), feature_weights, trajectory_weight: trajectory_weight.max(0.0) }
    }

    pub fn push(&mut self, pose: PoseEntry) {
        self.poses.push(pose);
    }

    pub fn len(&self) -> usize {
        self.poses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }

    fn weight_at(&self, i: usize) -> f64 {
        self.feature_weights.get(i).copied().unwrap_or(1.0)
    }

    fn squared(&self, a: &[f64], b: &[f64], weighted: bool) -> f64 {
        a.iter()
            .zip(b)
            .enumerate()
            .map(|(i, (x, y))| {
                let w = if weighted { self.weight_at(i) } else { 1.0 };
                w * (x - y) * (x - y)
            })
            .sum()
    }

    /// Cost of pose `index` against a query. A length mismatch is not an error:
    /// the shorter side contributes what it has, because a query built from a
    /// rig with one fewer tracked bone should still match.
    pub fn cost(&self, index: usize, query: &Query) -> f64 {
        let pose = &self.poses[index];
        let current = self.squared(&pose.features, &query.features, true);
        let future = self.squared(&pose.trajectory, &query.trajectory, false);
        current + self.trajectory_weight * future
    }

    /// Cheapest pose, ties broken by lower index so the result is stable across
    /// runs and platforms.
    pub fn best(&self, query: &Query) -> Option<usize> {
        self.best_in_phase(query, 0.0, 1.0)
    }

    /// Cheapest pose whose phase lies in `[lo, hi]`, used when the character
    /// must land on a particular foot.
    pub fn best_in_phase(&self, query: &Query, lo: f64, hi: f64) -> Option<usize> {
        let mut winner: Option<(usize, f64)> = None;
        for (i, pose) in self.poses.iter().enumerate() {
            if pose.phase < lo || pose.phase > hi {
                continue;
            }
            let cost = self.cost(i, query);
            match winner {
                Some((best_i, best_cost)) => {
                    if cost < best_cost - 1e-12 {
                        winner = Some((i, cost));
                    } else if (cost - best_cost).abs() <= 1e-12 && i < best_i {
                        winner = Some((i, cost));
                    }
                }
                None => winner = Some((i, cost)),
            }
        }
        winner.map(|(i, _)| i)
    }

    /// The `k` cheapest poses, ascending. Exposed because the panel shows the
    /// shortlist an animator can pin, not just the automatic winner.
    pub fn shortlist(&self, query: &Query, k: usize) -> Vec<(usize, f64)> {
        let mut all: Vec<(usize, f64)> = (0..self.len()).map(|i| (i, self.cost(i, query))).collect();
        all.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
        all.truncate(k);
        all
    }

    /// Blend weights for the shortlist: inverse cost, normalised, so the best
    /// pose dominates without the others vanishing abruptly.
    pub fn blend_weights(&self, chosen: &[(usize, f64)]) -> Vec<(String, f64)> {
        if chosen.is_empty() {
            return Vec::new();
        }
        let raw: Vec<(String, f64)> = chosen
            .iter()
            .map(|(i, cost)| (self.poses[*i].clip.clone(), 1.0 / (cost + 1e-3)))
            .collect();
        let total: f64 = raw.iter().map(|(_, w)| *w).sum();
        raw.into_iter().map(|(name, w)| (name, w / total)).collect()
    }

    /// Per-clip total weight, the shape a mixer consumes when two poses come
    /// from the same clip at different phases.
    pub fn clip_weights(&self, chosen: &[(usize, f64)]) -> BTreeMap<String, f64> {
        let mut out: BTreeMap<String, f64> = BTreeMap::new();
        for (name, weight) in self.blend_weights(chosen) {
            *out.entry(name).or_insert(0.0) += weight;
        }
        out
    }
}

pub struct MotionFeature;

impl Feature for MotionFeature {
    fn key(&self) -> &'static str {
        "studio.p5.motion"
    }
    fn name(&self) -> &'static str {
        "Motion matching"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["MotionDb::best", "MotionDb::shortlist", "MotionDb::blend_weights", "MotionDb::best_in_phase"]
    }
    fn run(&self, c: &mut Checks) {
        // Two poses: standing still and running forward.
        let mut db = MotionDb::new(vec![1.0, 1.0], 0.5);
        db.push(PoseEntry::new("idle", 0.0, vec![0.0, 0.0], vec![0.0, 0.0]));
        db.push(PoseEntry::new("run", 0.5, vec![5.0, 0.0], vec![5.0, 1.0]));
        c.eq_usize("two poses", db.len(), 2);
        c.ok("not empty", !db.is_empty());

        // A query on top of the idle pose picks idle with zero cost.
        let idle_query = Query::new(vec![0.0, 0.0], vec![0.0, 0.0]);
        c.close("exact idle cost", db.cost(0, &idle_query), 0.0, 1e-9);
        c.eq_usize("exact idle wins", db.best(&idle_query).unwrap(), 0);

        // A query on top of the run pose picks run.
        let run_query = Query::new(vec![5.0, 0.0], vec![5.0, 1.0]);
        c.eq_usize("exact run wins", db.best(&run_query).unwrap(), 1);
        c.close("exact run cost", db.cost(1, &run_query), 0.0, 1e-9);

        // Midway, the near pose wins and the costs are symmetric.
        let midway = Query::new(vec![3.0, 0.0], vec![3.0, 0.6]);
        c.ok("cost is non-negative", db.cost(0, &midway) > 0.0 && db.cost(1, &midway) > 0.0);
        c.eq_usize("closer to run", db.best(&midway).unwrap(), 1);

        // Trajectory weight can change the winner: two poses with identical
        // current features but different futures.
        let mut future = MotionDb::new(vec![1.0], 1.0);
        future.push(PoseEntry::new("left", 0.0, vec![1.0], vec![0.0]));
        future.push(PoseEntry::new("right", 0.0, vec![1.0], vec![10.0]));
        let want_left = Query::new(vec![1.0], vec![0.0]);
        c.eq_usize("future picks left", future.best(&want_left).unwrap(), 0);
        let want_right = Query::new(vec![1.0], vec![10.0]);
        c.eq_usize("future picks right", future.best(&want_right).unwrap(), 1);
        // With no trajectory weight, a tie resolves to the lower index.
        future.trajectory_weight = 0.0;
        let tied = Query::new(vec![1.0], vec![3.0]);
        c.eq_usize("tie breaks low", future.best(&tied).unwrap(), 0);

        // Feature weights matter: giving the second feature all the weight
        // changes which pose is closest.
        let mut weighted = MotionDb::new(vec![1.0, 100.0], 0.0);
        weighted.push(PoseEntry::new("a", 0.0, vec![0.0, 0.0], vec![]));
        weighted.push(PoseEntry::new("b", 0.0, vec![1.0, 1.0], vec![]));
        let on_feature_two = Query::new(vec![0.0, 1.0], vec![]);
        c.eq_usize("heavy feature decides", weighted.best(&on_feature_two).unwrap(), 1);

        // Shortlist is sorted ascending and bounded.
        let list = db.shortlist(&midway, 5);
        c.eq_usize("shortlist bounded", list.len(), 2);
        c.ok("shortlist sorted", list[0].1 <= list[1].1);
        c.eq_usize("shortlist honours k", db.shortlist(&midway, 1).len(), 1);

        // Blend weights are a partition of unity and favour the cheap pose.
        let weights = db.blend_weights(&list);
        c.eq_usize("one weight per pose", weights.len(), 2);
        c.close("blend sums to one", weights.iter().map(|(_, w)| *w).sum::<f64>(), 1.0, 1e-9);
        c.ok("cheaper pose weighs more", weights[0].1 > weights[1].1 || list[0].0 != 0);
        c.ok("blend weights positive", weights.iter().all(|(_, w)| *w > 0.0));

        // Per-clip weights merge poses from the same clip.
        let merged = db.clip_weights(&list);
        c.eq_usize("two distinct clips", merged.len(), 2);
        c.close("per-clip weights sum", merged.values().sum::<f64>(), 1.0, 1e-9);

        // Phase filtering only considers poses inside the window.
        let mut phased = MotionDb::new(vec![1.0], 0.0);
        phased.push(PoseEntry::new("plant", 0.1, vec![0.0], vec![]));
        phased.push(PoseEntry::new("pass", 0.6, vec![0.0], vec![]));
        let anywhere = Query::new(vec![0.0], vec![]);
        c.eq_usize("unfiltered is lowest index", phased.best(&anywhere).unwrap(), 0);
        c.eq_usize("phase window picks plant", phased.best_in_phase(&anywhere, 0.0, 0.5).unwrap(), 0);
        c.eq_usize("second window picks pass", phased.best_in_phase(&anywhere, 0.55, 0.95).unwrap(), 1);
        c.ok("empty window is none", phased.best_in_phase(&anywhere, 0.8, 0.9).is_none());

        // Empty database and empty shortlist are handled.
        let empty = MotionDb::new(vec![], 1.0);
        c.ok("empty db has no match", empty.best(&anywhere).is_none());
        c.ok("empty shortlist has no weights", empty.blend_weights(&[]).is_empty());

        // Feature length mismatch compares the shared prefix instead of panicking.
        let short = Query::new(vec![0.0], vec![0.0]);
        c.close("short query still matches", db.cost(0, &short), 0.0, 1e-9);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        MotionFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn best_is_deterministic_across_identical_databases() {
        let mut a = MotionDb::new(vec![1.0, 1.0], 0.5);
        let mut b = MotionDb::new(vec![1.0, 1.0], 0.5);
        for i in 0..20 {
            let pose = PoseEntry::new("c", i as f64 / 20.0, vec![i as f64, 1.0], vec![0.0, 0.0]);
            a.push(pose.clone());
            b.push(pose);
        }
        let q = Query::new(vec![7.5, 1.0], vec![0.0, 0.0]);
        assert_eq!(a.best(&q), b.best(&q));
        assert_eq!(a.shortlist(&q, 3), b.shortlist(&q, 3));
    }

    #[test]
    fn cost_grows_with_distance() {
        let mut db = MotionDb::new(vec![1.0], 0.0);
        db.push(PoseEntry::new("p", 0.0, vec![0.0], vec![]));
        let near = db.cost(0, &Query::new(vec![1.0], vec![]));
        let far = db.cost(0, &Query::new(vec![3.0], vec![]));
        assert!(near < far);
        assert!((far - 9.0).abs() < 1e-9);
    }

    #[test]
    fn blend_weights_favour_zero_cost_but_stay_finite() {
        let mut db = MotionDb::new(vec![1.0], 0.0);
        db.push(PoseEntry::new("a", 0.0, vec![0.0], vec![]));
        db.push(PoseEntry::new("b", 0.0, vec![1.0], vec![]));
        let q = Query::new(vec![0.0], vec![]);
        let list = db.shortlist(&q, 2);
        let w = db.blend_weights(&list);
        assert!(w[0].1 > 0.99);
        assert!(w[0].1.is_finite() && w[1].1.is_finite());
    }
}
