//! ik — inverse kinematics for limb chains and foot placement.
//!
//! Two solvers, because a game rig needs both. FABRIK is iterative and works
//! for any chain length: pull the end effector to the target, then restore each
//! bone's length working back to the root, and repeat until the end is close
//! enough or the iteration budget runs out. The analytic two-bone solve is used
//! for legs and arms because it is exact and cheap: law of cosines gives the
//! elbow/knee angle, and a pole vector picks the bend plane.
//!
//! Simplified: no joint rotation limits beyond a minimum bend angle, no
//! quaternion output (callers derive a bone rotation from consecutive joints),
//! no soft IK or stretch, and no collision. The pole constraint here is
//! "rotate the chain about the root-target axis so the mid joint sits as close
//! to the pole as it can", which is what an animator expects from a pole target.
//!
//! All vectors are `tsbe_core::Vec3` (f64), because IK accumulates error over
//! iterations and f32 visibly drifts on long chains.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::Vec3;

/// A chain of joint positions, root first. `lengths[i]` is the distance from
/// `joints[i]` to `joints[i + 1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Chain {
    pub joints: Vec<Vec3>,
}

impl Chain {
    /// Build a chain, rejecting a degenerate one (fewer than two joints, or a
    /// zero-length bone, which FABRIK cannot restore).
    pub fn new(joints: Vec<Vec3>) -> Result<Chain, &'static str> {
        if joints.len() < 2 {
            return Err("a chain needs at least two joints");
        }
        for pair in joints.windows(2) {
            if pair[0].sub(pair[1]).length() < 1e-9 {
                return Err("a bone has zero length");
            }
        }
        Ok(Chain { joints })
    }

    pub fn lengths(&self) -> Vec<f64> {
        self.joints
            .windows(2)
            .map(|p| p[0].sub(p[1]).length())
            .collect()
    }

    pub fn total_length(&self) -> f64 {
        self.lengths().iter().sum()
    }

    pub fn root(&self) -> Vec3 {
        self.joints[0]
    }

    pub fn end(&self) -> Vec3 {
        *self.joints.last().unwrap()
    }

    /// Longest error between any bone and its rest length, used by the tests to
    /// prove FABRIK kept the skeleton rigid.
    pub fn length_error(&self, rest: &[f64]) -> f64 {
        self.lengths()
            .iter()
            .zip(rest)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f64::max)
    }
}

/// FABRIK: reach for `target`, keeping bone lengths. `base` is the pinned root.
/// Returns the final end-effector error.
pub fn fabrik(chain: &mut Chain, base: Vec3, target: Vec3, iterations: usize) -> f64 {
    let n = chain.joints.len();
    let lengths = chain.lengths();
    let total: f64 = lengths.iter().sum();
    let reach = base.sub(target).length();

    // Unreachable: lay the chain straight at the target and stop. Iterating
    // would just burn cycles converging to the same line.
    if reach >= total {
        chain.joints[0] = base;
        let dir = target.sub(base).normalized();
        for i in 1..n {
            chain.joints[i] = chain.joints[i - 1].add(dir.scale(lengths[i - 1]));
        }
        return chain.end().sub(target).length();
    }

    chain.joints[0] = base;
    let mut error = chain.end().sub(target).length();
    for _ in 0..iterations.max(1) {
        // Backward: pin the end at the target and walk toward the root.
        chain.joints[n - 1] = target;
        for i in (0..n - 1).rev() {
            let dir = chain.joints[i].sub(chain.joints[i + 1]).normalized();
            chain.joints[i] = chain.joints[i + 1].add(dir.scale(lengths[i]));
        }
        // Forward: pin the root back at the base and walk toward the end.
        chain.joints[0] = base;
        for i in 0..n - 1 {
            let dir = chain.joints[i + 1].sub(chain.joints[i]).normalized();
            chain.joints[i + 1] = chain.joints[i].add(dir.scale(lengths[i]));
        }
        error = chain.end().sub(target).length();
        if error < 1e-9 {
            break;
        }
    }
    error
}

/// Rotate the chain about the root→end axis so the middle joint points as much
/// toward `pole` as it can. This is the pole target: it does not move the end
/// effector, so it is safe to apply after the solve.
pub fn apply_pole(chain: &mut Chain, pole: Vec3) {
    if chain.joints.len() < 3 {
        return;
    }
    let root = chain.joints[0];
    let end = chain.end();
    let axis = end.sub(root);
    if axis.length() < 1e-9 {
        return;
    }
    let axis = axis.normalized();
    let mid = chain.joints.len() / 2;

    // Project the current middle joint and the pole into the plane through the
    // root perpendicular to the axis, then rotate one onto the other.
    let project = |p: Vec3| {
        let v = p.sub(root);
        v.sub(axis.scale(v.dot(axis)))
    };
    let current = project(chain.joints[mid]);
    let wanted = project(pole);
    if current.length() < 1e-9 || wanted.length() < 1e-9 {
        return;
    }
    let (a, b) = (current.normalized(), wanted.normalized());
    let cos = a.dot(b).clamp(-1.0, 1.0);
    let sin = a.cross(b).dot(axis);
    let angle = sin.atan2(cos);
    for joint in chain.joints.iter_mut().skip(1) {
        *joint = rotate_about(*joint, root, axis, angle);
    }
}

fn rotate_about(p: Vec3, origin: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let v = p.sub(origin);
    let (s, c) = angle.sin_cos();
    let rotated = v
        .scale(c)
        .add(axis.cross(v).scale(s))
        .add(axis.scale(axis.dot(v) * (1.0 - c)));
    origin.add(rotated)
}

/// Analytic two-bone solve. Returns the middle joint (knee/elbow) and the end
/// position, or `None` when a bone has zero length. `target` is clamped into
/// the reachable sphere, so a stretchy animation can tell "out of reach" from
/// "solved" by comparing the returned end with the request.
pub fn two_bone(
    root: Vec3,
    target: Vec3,
    upper: f64,
    lower: f64,
    pole: Vec3,
) -> Option<(Vec3, Vec3)> {
    if upper <= 0.0 || lower <= 0.0 {
        return None;
    }
    let to_target = target.sub(root);
    let distance = to_target.length();
    if distance < 1e-9 {
        return None;
    }
    let dir = to_target.scale(1.0 / distance);
    // Clamp the target distance so the triangle inequality holds.
    let d = distance.clamp((upper - lower).abs() + 1e-9, upper + lower - 1e-9);
    let cos_root = ((upper * upper + d * d - lower * lower) / (2.0 * upper * d)).clamp(-1.0, 1.0);
    let along = upper * cos_root;
    let height = (upper * upper - along * along).max(0.0).sqrt();

    // Perpendicular direction in the bend plane, built from the pole.
    let mut perp = pole.sub(root);
    perp = perp.sub(dir.scale(perp.dot(dir)));
    let perp = if perp.length() < 1e-9 {
        // Degenerate pole: pick any perpendicular.
        let fallback = if dir.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
        fallback.sub(dir.scale(fallback.dot(dir))).normalized()
    } else {
        perp.normalized()
    };

    let mid = root.add(dir.scale(along)).add(perp.scale(height));
    let end = root.add(dir.scale(d));
    Some((mid, end))
}

/// Foot placement helper: solve a hip→knee→ankle chain with the knee pointing
/// forward, and report whether the target was reachable.
pub fn foot_ik(hip: Vec3, ankle_target: Vec3, thigh: f64, shin: f64, forward: Vec3) -> Option<(Vec3, Vec3, bool)> {
    let (knee, end) = two_bone(hip, ankle_target, thigh, shin, forward)?;
    let reachable = end.sub(ankle_target).length() < 1e-6;
    Some((knee, end, reachable))
}

pub struct IkFeature;

impl Feature for IkFeature {
    fn key(&self) -> &'static str {
        "studio.p5.ik"
    }
    fn name(&self) -> &'static str {
        "Inverse kinematics"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["fabrik", "two_bone", "apply_pole", "foot_ik"]
    }
    fn run(&self, c: &mut Checks) {
        // FABRIK on a three-bone arm reaches a nearby target and keeps lengths.
        let joints = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];
        let mut chain = Chain::new(joints).expect("chain");
        let rest = chain.lengths();
        c.close("three unit bones", rest.iter().sum::<f64>(), 3.0, 1e-9);

        let target = Vec3::new(1.5, 1.5, 0.5);
        let error = fabrik(&mut chain, Vec3::new(0.0, 0.0, 0.0), target, 32);
        c.ok("fabrik reaches", error < 1e-4);
        c.close("fabrik end at target", chain.end().sub(target).length(), 0.0, 1e-4);
        c.ok("fabrik keeps bone lengths", chain.length_error(&rest) < 1e-9);
        c.ok("fabrik keeps the root", chain.root().sub(Vec3::new(0.0, 0.0, 0.0)).length() < 1e-12);

        // Out of reach: the chain straightens toward the target and stops at
        // its full length, rather than pretending to reach.
        let far = Vec3::new(10.0, 0.0, 0.0);
        let mut stretched = Chain::new(rest_chain(3, 1.0)).unwrap();
        let miss = fabrik(&mut stretched, Vec3::new(0.0, 0.0, 0.0), far, 16);
        c.close("unreachable miss is 7", miss, 7.0, 1e-6);
        c.close("straight chain length", stretched.end().x, 3.0, 1e-6);
        c.ok("unreachable keeps lengths", stretched.length_error(&[1.0, 1.0, 1.0]) < 1e-9);

        // Pole target: solve an off-axis reach so the chain genuinely bends,
        // then rotate about the root→end axis. The invariant is that the middle
        // joint ends up closer to the pole than it started; solving a straight
        // chain to a straight target has no defined bend and is a FABRIK
        // degeneracy, not a useful pole test.
        let mut poled = Chain::new(rest_chain(3, 1.0)).unwrap();
        fabrik(&mut poled, Vec3::new(0.0, 0.0, 0.0), Vec3::new(2.0, 1.0, 0.0), 64);
        let end_before = poled.end();
        let middle = poled.joints.len() / 2;
        let pole = Vec3::new(0.0, 0.0, -5.0);
        let before = poled.joints[middle].sub(pole).length();
        apply_pole(&mut poled, pole);
        let after = poled.joints[middle].sub(pole).length();
        c.ok("pole moves the elbow toward it", after < before - 1e-6);
        c.ok("pole keeps the end effector", poled.end().sub(end_before).length() < 1e-6);
        c.ok("pole keeps lengths", poled.length_error(&[1.0, 1.0, 1.0]) < 1e-9);

        // Analytic two-bone: a target inside reach is hit exactly, and the knee
        // bends toward the pole.
        let (knee, end) = two_bone(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            2.0,
            2.0,
            Vec3::new(0.0, 1.0, 0.0),
        )
        .expect("two bone");
        c.close("two-bone end x", end.x, 3.0, 1e-9);
        c.ok("two-bone knee bends up", knee.y > 0.0);
        c.close("upper bone length", knee.length(), 2.0, 1e-9);
        c.close("lower bone length", end.sub(knee).length(), 2.0, 1e-9);
        c.ok("two-bone midpoint above the chord", knee.y > 0.001);

        // An out-of-reach target is clamped: the end sits on the reach sphere.
        let (_, clamped) = two_bone(
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 10.0, 0.0),
            2.0,
            2.0,
            Vec3::new(1.0, 0.0, 0.0),
        )
        .unwrap();
        c.close("clamped to full reach", clamped.length(), 4.0, 1e-6);

        // Foot placement reports reachability honestly. A 1.0 m leg cannot
        // reach a point 1.044 m away, so the target has to sit inside the reach
        // sphere for the "reachable" branch to mean anything.
        let ankle = Vec3::new(0.0, 0.55, 0.3);
        let (foot_knee, foot, ok) = foot_ik(Vec3::new(0.0, 1.0, 0.0), ankle, 0.5, 0.5, Vec3::new(0.0, 0.0, 1.0))
            .expect("foot");
        c.ok("foot target reachable", ok);
        c.ok("foot knee in front", foot_knee.z > 0.0);
        c.close("foot lands", foot.sub(ankle).length(), 0.0, 1e-6);
        let (_, _, placed) = foot_ik(
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 5.0, 0.0),
            0.5,
            0.5,
            Vec3::new(0.0, 0.0, 1.0),
        )
        .unwrap();
        c.ok("foot target out of reach reported", !placed);

        // Degenerate chains are rejected, not silently solved.
        c.ok("one joint rejected", Chain::new(vec![Vec3::new(0.0, 0.0, 0.0)]).is_err());
        c.ok(
            "zero bone rejected",
            Chain::new(vec![Vec3::new(1.0, 1.0, 1.0); 2]).is_err(),
        );
        c.ok("zero bone in two-bone is None", two_bone(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), 0.0, 1.0, Vec3::new(0.0, 1.0, 0.0)).is_none());
    }
}

fn rest_chain(count: usize, length: f64) -> Vec<Vec3> {
    (0..=count).map(|i| Vec3::new(i as f64 * length, 0.0, 0.0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        IkFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn fabrik_matches_the_analytic_two_bone_end() {
        let target = Vec3::new(1.2, 1.0, 0.0);
        let (_, analytic) = two_bone(Vec3::new(0.0, 0.0, 0.0), target, 1.0, 1.0, Vec3::new(0.0, 0.0, 1.0)).unwrap();
        let mut chain = Chain::new(vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 0.0)]).unwrap();
        fabrik(&mut chain, Vec3::new(0.0, 0.0, 0.0), analytic, 64);
        assert!(chain.end().sub(analytic).length() < 1e-6, "{:?}", chain.end());
    }

    #[test]
    fn fabrik_is_deterministic() {
        let joints = rest_chain(4, 1.0);
        let mut a = Chain::new(joints.clone()).unwrap();
        let mut b = Chain::new(joints).unwrap();
        let target = Vec3::new(1.0, 2.0, -1.5);
        let ea = fabrik(&mut a, Vec3::new(0.0, 0.0, 0.0), target, 20);
        let eb = fabrik(&mut b, Vec3::new(0.0, 0.0, 0.0), target, 20);
        assert_eq!(a.joints, b.joints);
        assert_eq!(ea, eb);
    }

    #[test]
    fn more_iterations_do_not_worsen_the_solution() {
        let joints = rest_chain(5, 1.0);
        let target = Vec3::new(2.0, 2.0, 0.5);
        let mut coarse = Chain::new(joints.clone()).unwrap();
        let mut fine = Chain::new(joints).unwrap();
        let ec = fabrik(&mut coarse, Vec3::new(0.0, 0.0, 0.0), target, 2);
        let ef = fabrik(&mut fine, Vec3::new(0.0, 0.0, 0.0), target, 40);
        assert!(ef <= ec + 1e-6, "coarse {ec} fine {ef}");
    }
}
