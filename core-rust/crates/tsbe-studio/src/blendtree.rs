//! blendtree — 1D/2D blend spaces, clip sampling and additive layers.
//!
//! A blend tree turns one or two animation parameters (speed, strafe angle)
//! into a set of clip weights. 1D is linear interpolation between the two
//! neighbouring clips; 2D uses inverse-distance-squared weighting, which is
//! cheap and well behaved for scattered points, with an exact-hit snap so a
//! reviewed pose is reproduced bit for bit.
//!
//! Clips are sampled by normalised phase rather than absolute time. That is what
//! keeps a walk and a run in step when their clips are different lengths: at
//! phase 0.5 both are at their own midpoint, so the feet land together.
//!
//! Simplified: no bone-mask filtering per blend (a layer blends the whole
//! pose), no IK pass after blending, and no compression. Inverse-distance
//! weighting is not a Delaunay blend, so a 2D blend can mix three clips where a
//! hand-authored blend space would use two; the weights are still a partition of
//! unity.

use std::collections::BTreeMap;

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub name: String,
    /// Seconds. A loop whose duration is zero is treated as a single pose.
    pub duration: f64,
    /// One pose per keyframe, all the same length.
    pub frames: Vec<Vec<f64>>,
}

impl Clip {
    pub fn new(name: &str, duration: f64, frames: Vec<Vec<f64>>) -> Result<Clip, &'static str> {
        if frames.is_empty() {
            return Err("a clip needs at least one frame");
        }
        let width = frames[0].len();
        if frames.iter().any(|f| f.len() != width) {
            return Err("clip frames must all have the same width");
        }
        Ok(Clip { name: name.to_string(), duration: duration.max(0.0), frames })
    }

    /// Pose at normalised `phase`, wrapping into [0,1). Frame i covers
    /// `[i/(n-1), (i+1)/(n-1)]`, so the last frame is reached at phase 1 and the
    /// wrap back to 0 is continuous for a looping clip.
    pub fn sample(&self, phase: f64) -> Vec<f64> {
        if self.frames.len() == 1 {
            return self.frames[0].clone();
        }
        let phase = phase - phase.floor();
        let last = self.frames.len() - 1;
        let scaled = phase * last as f64;
        let i = (scaled.floor() as usize).min(last - 1);
        let t = scaled - i as f64;
        self.frames[i]
            .iter()
            .zip(&self.frames[i + 1])
            .map(|(a, b)| a * (1.0 - t) + b * t)
            .collect()
    }
}

/// 1D blend space: parameter value to clip name.
#[derive(Clone, Debug, PartialEq)]
pub struct Blend1D {
    pub points: Vec<(f64, String)>,
}

impl Blend1D {
    /// Points are sorted on construction, so lookup is a linear scan with no
    /// dependence on insertion order.
    pub fn new(mut points: Vec<(f64, String)>) -> Blend1D {
        points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Blend1D { points }
    }

    /// Weights at `param`. Outside the range the nearest end clip takes all the
    /// weight, which is what "walk at any speed" should do.
    pub fn weights(&self, param: f64) -> Vec<(String, f64)> {
        match self.points.len() {
            0 => Vec::new(),
            1 => vec![(self.points[0].1.clone(), 1.0)],
            _ => {
                let first = &self.points[0];
                let last = &self.points[self.points.len() - 1];
                if param <= first.0 {
                    return vec![(first.1.clone(), 1.0)];
                }
                if param >= last.0 {
                    return vec![(last.1.clone(), 1.0)];
                }
                for pair in self.points.windows(2) {
                    let (a, b) = (&pair[0], &pair[1]);
                    if param >= a.0 && param <= b.0 {
                        let span = b.0 - a.0;
                        let t = if span <= 1e-12 { 0.0 } else { (param - a.0) / span };
                        let mut out = Vec::new();
                        if t < 1.0 {
                            out.push((a.1.clone(), 1.0 - t));
                        }
                        if t > 0.0 {
                            out.push((b.1.clone(), t));
                        }
                        return out;
                    }
                }
                vec![(last.1.clone(), 1.0)]
            }
        }
    }
}

/// 2D blend space over a parameter plane.
#[derive(Clone, Debug, PartialEq)]
pub struct Blend2D {
    pub points: Vec<([f64; 2], String)>,
    /// A query this close to a point snaps to it exactly.
    pub snap: f64,
}

impl Blend2D {
    pub fn new(points: Vec<([f64; 2], String)>) -> Blend2D {
        Blend2D { points, snap: 1e-6 }
    }

    pub fn weights(&self, p: [f64; 2]) -> Vec<(String, f64)> {
        if self.points.is_empty() {
            return Vec::new();
        }
        // Exact hit wins outright.
        for (pos, name) in &self.points {
            if (pos[0] - p[0]).abs() <= self.snap && (pos[1] - p[1]).abs() <= self.snap {
                return vec![(name.clone(), 1.0)];
            }
        }
        let mut raw: Vec<(String, f64)> = self
            .points
            .iter()
            .map(|(pos, name)| {
                let d2 = (pos[0] - p[0]).powi(2) + (pos[1] - p[1]).powi(2);
                (name.clone(), 1.0 / d2.max(1e-12))
            })
            .collect();
        // Merge duplicate clip names before normalising, so a clip used at two
        // points does not appear twice.
        raw.sort_by(|a, b| a.0.cmp(&b.0));
        let mut merged: Vec<(String, f64)> = Vec::new();
        for (name, w) in raw {
            match merged.last_mut() {
                Some((n, acc)) if *n == name => *acc += w,
                _ => merged.push((name, w)),
            }
        }
        let total: f64 = merged.iter().map(|(_, w)| w).sum();
        merged
            .into_iter()
            .map(|(n, w)| (n, w / total))
            .filter(|(_, w)| *w > 1e-9)
            .collect()
    }
}

/// A set of clips addressable by name, plus sampling across a weight set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlendTree {
    pub clips: BTreeMap<String, Clip>,
}

impl BlendTree {
    pub fn new() -> BlendTree {
        BlendTree { clips: BTreeMap::new() }
    }

    pub fn add(&mut self, clip: Clip) -> Result<(), &'static str> {
        if self.clips.contains_key(&clip.name) {
            return Err("duplicate clip name");
        }
        self.clips.insert(clip.name.clone(), clip);
        Ok(())
    }

    /// Weighted pose at a normalised phase. Each clip is sampled at its own
    /// duration, so clips of different lengths stay in step.
    pub fn sample(&self, weights: &[(String, f64)], phase: f64) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::new();
        // Normalise over the clips that exist. A weight naming a missing clip is
        // a caller bug, but silently scaling the whole pose down by it would be
        // worse: the remaining clips must still form a partition of unity.
        let total: f64 = weights
            .iter()
            .filter(|(name, _)| self.clips.contains_key(name))
            .map(|(_, w)| w)
            .sum();
        if total <= 0.0 {
            return out;
        }
        for (name, weight) in weights {
            let Some(clip) = self.clips.get(name) else {
                continue;
            };
            let pose = clip.sample(phase);
            if out.is_empty() {
                out = vec![0.0; pose.len()];
            }
            let w = weight / total;
            for (slot, value) in out.iter_mut().zip(pose) {
                *slot += value * w;
            }
        }
        out
    }

    /// Sample at an absolute time in seconds; each clip wraps on its own
    /// duration. This is the non-synced path, for clips that are intentionally
    /// offset from one another.
    pub fn sample_at(&self, weights: &[(String, f64)], seconds: f64) -> Vec<f64> {
        let mut out: Vec<f64> = Vec::new();
        let total: f64 = weights
            .iter()
            .filter(|(name, _)| self.clips.contains_key(name))
            .map(|(_, w)| w)
            .sum();
        if total <= 0.0 {
            return out;
        }
        for (name, weight) in weights {
            let Some(clip) = self.clips.get(name) else {
                continue;
            };
            let phase = if clip.duration > 0.0 {
                seconds / clip.duration
            } else {
                0.0
            };
            let pose = clip.sample(phase);
            if out.is_empty() {
                out = vec![0.0; pose.len()];
            }
            let w = weight / total;
            for (slot, value) in out.iter_mut().zip(pose) {
                *slot += value * w;
            }
        }
        out
    }
}

/// Additive layer: `base + weight * (layer)`. The layer is a delta pose, not an
/// absolute one, which is how a lean or a breathing layer is authored.
pub fn additive(base: &[f64], layer: &[f64], weight: f64) -> Vec<f64> {
    base.iter()
        .zip(layer)
        .map(|(b, l)| b + weight * l)
        .collect()
}

/// Renormalise a weight set, dropping non-positive entries.
pub fn normalise(weights: &[(String, f64)]) -> Vec<(String, f64)> {
    let total: f64 = weights.iter().filter(|(_, w)| *w > 0.0).map(|(_, w)| *w).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    weights
        .iter()
        .filter(|(_, w)| *w > 0.0)
        .map(|(n, w)| (n.clone(), w / total))
        .collect()
}

pub struct BlendTreeFeature;

impl Feature for BlendTreeFeature {
    fn key(&self) -> &'static str {
        "studio.p5.blendtree"
    }
    fn name(&self) -> &'static str {
        "Animation blend trees"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Blend1D::weights", "Blend2D::weights", "BlendTree::sample", "additive"]
    }
    fn run(&self, c: &mut Checks) {
        // 1D: idle at 0, walk at 1, run at 2.
        let space = Blend1D::new(vec![
            (0.0, "idle".into()),
            (1.0, "walk".into()),
            (2.0, "run".into()),
        ]);
        let at_idle = space.weights(0.0);
        c.eq_usize("idle is one clip", at_idle.len(), 1);
        c.eq_str("idle named", &at_idle[0].0, "idle");
        c.close("idle weight", at_idle[0].1, 1.0, 1e-9);

        let mid = space.weights(0.5);
        c.eq_usize("between two clips", mid.len(), 2);
        c.close("idle half", mid[0].1, 0.5, 1e-9);
        c.close("walk half", mid[1].1, 0.5, 1e-9);
        c.close("weights sum to one", mid.iter().map(|(_, w)| w).sum::<f64>(), 1.0, 1e-9);

        let clamp_low = space.weights(-3.0);
        c.eq_str("below range clamps to idle", &clamp_low[0].0, "idle");
        let clamp_high = space.weights(9.0);
        c.eq_str("above range clamps to run", &clamp_high[0].0, "run");

        // 2D: four corners of a plane.
        let plane = Blend2D::new(vec![
            ([0.0, 0.0], "left".into()),
            ([1.0, 0.0], "right".into()),
            ([0.0, 1.0], "fwd".into()),
            ([1.0, 1.0], "fwd_right".into()),
        ]);
        let exact = plane.weights([0.0, 1.0]);
        c.eq_usize("exact hit is one clip", exact.len(), 1);
        c.eq_str("exact hit named", &exact[0].0, "fwd");
        let centre = plane.weights([0.5, 0.5]);
        c.close("2d weights sum", centre.iter().map(|(_, w)| w).sum::<f64>(), 1.0, 1e-9);
        c.ok("2d blends several clips", centre.len() >= 2);
        c.ok("centre weights all positive", centre.iter().all(|(_, w)| *w > 0.0));

        // Clips and sampling.
        let mut tree = BlendTree::new();
        tree.add(Clip::new("idle", 1.0, vec![vec![0.0, 0.0], vec![0.0, 0.0]]).unwrap()).unwrap();
        tree.add(Clip::new("walk", 1.0, vec![vec![0.0, 0.0], vec![10.0, 4.0]]).unwrap()).unwrap();
        let mut run = Clip::new("run", 2.0, vec![vec![0.0, 0.0], vec![10.0, 4.0], vec![20.0, 8.0]]).unwrap();
        run.duration = 2.0;
        tree.add(run).unwrap();
        c.eq_usize("three clips", tree.clips.len(), 3);
        c.ok("duplicate clip rejected", tree.add(Clip::new("idle", 1.0, vec![vec![0.0]]).unwrap()).is_err());

        // A single clip at phase 0.5 is at its midpoint.
        let halfway = tree.sample(&[("walk".into(), 1.0)], 0.5);
        c.close("walk midpoint x", halfway[0], 5.0, 1e-9);
        c.close("walk midpoint y", halfway[1], 2.0, 1e-9);

        // Synced phase: walk (1 s, 2 frames) and run (2 s, 3 frames) are both
        // at their own midpoint at phase 0.5 — that is the point of sync.
        let run_half = tree.sample(&[("run".into(), 1.0)], 0.5);
        c.close("run midpoint at phase half", run_half[0], 10.0, 1e-9);
        let blended = tree.sample(&[("walk".into(), 0.5), ("run".into(), 0.5)], 0.5);
        c.close("blended midpoint x", blended[0], 7.5, 1e-9);
        c.close("blended midpoint y", blended[1], 3.0, 1e-9);

        // Absolute time differs from normalised phase on a 2 s clip.
        let at_one_second = tree.sample_at(&[("run".into(), 1.0)], 1.0);
        c.close("run at 1 s is its middle", at_one_second[0], 10.0, 1e-9);

        // Additive layer adds its weighted delta.
        let base = [1.0, 2.0];
        let layer = [0.5, -1.0];
        let added = additive(&base, &layer, 0.5);
        c.close("additive x", added[0], 1.25, 1e-9);
        c.close("additive y", added[1], 1.5, 1e-9);
        let zero = additive(&base, &layer, 0.0);
        c.close("zero-weight layer is base", zero[0], 1.0, 1e-9);

        // Normalise drops negative weights and rescales.
        let cleaned = normalise(&[("a".into(), 3.0), ("b".into(), 1.0), ("c".into(), -2.0)]);
        c.eq_usize("negative dropped", cleaned.len(), 2);
        c.close("normalised a", cleaned[0].1, 0.75, 1e-9);
        c.close("normalised b", cleaned[1].1, 0.25, 1e-9);

        // Empty inputs are empty, not a panic.
        c.ok("empty 1d", Blend1D::new(Vec::new()).weights(1.0).is_empty());
        c.ok("empty 2d", Blend2D::new(Vec::new()).weights([0.0, 0.0]).is_empty());
        c.ok("no weights samples empty", tree.sample(&[], 0.5).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        BlendTreeFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn phases_wrap_continuously() {
        let clip = Clip::new("c", 1.0, vec![vec![0.0], vec![2.0]]).unwrap();
        assert!((clip.sample(0.0)[0] - 0.0).abs() < 1e-9);
        assert!((clip.sample(1.0)[0] - 0.0).abs() < 1e-9, "phase 1 wraps to 0");
        assert!((clip.sample(0.25)[0] - 0.5).abs() < 1e-9);
    }

    #[test]
    fn single_frame_clip_is_constant() {
        let clip = Clip::new("c", 1.0, vec![vec![7.0, 8.0]]).unwrap();
        for phase in [0.0, 0.3, 0.99, 5.0] {
            assert_eq!(clip.sample(phase), vec![7.0, 8.0]);
        }
    }

    #[test]
    fn mismatched_frame_widths_are_rejected() {
        assert!(Clip::new("c", 1.0, vec![vec![0.0], vec![0.0, 1.0]]).is_err());
        assert!(Clip::new("c", 1.0, Vec::new()).is_err());
    }

    #[test]
    fn blend_tree_missing_clip_contributes_nothing() {
        let mut tree = BlendTree::new();
        tree.add(Clip::new("a", 1.0, vec![vec![1.0]]).unwrap()).unwrap();
        let out = tree.sample(&[("a".into(), 1.0), ("ghost".into(), 1.0)], 0.0);
        assert_eq!(out, vec![1.0]);
    }
}
