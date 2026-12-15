//! rig — armatures, linear blend skinning and analytic two-bone IK.
//!
//! A bone stores a local bind transform relative to its parent; world transforms
//! compose down the chain as `world = parent_world * local`. Bones are expected
//! in parents-first order, which is how an imported armature is laid out.
//! Vertices carry up to four bone influences; skinning divides by the weight sum,
//! so unnormalised input still lands on the same point.
//!
//! Two-bone IK uses the law of cosines. The pole vector chooses the bend plane;
//! when the target is farther than the chain can reach, the chain straightens
//! toward it instead of failing.
//!
//! Simplified: TRS composition only (parent scale is folded into the child
//! translation, no shear matrices), no twist bones, no dual-quaternion skinning,
//! no constraints or IK damping, and no bind-pose inversion — the bind pose is
//! assumed to be the rest state stored in each bone.

use tsbe_core::feature::{Checks, Feature};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };
    pub fn new(x: f32, y: f32, z: f32) -> Self { Vec3 { x, y, z } }
    pub fn dot(self, o: Vec3) -> f32 { self.x * o.x + self.y * o.y + self.z * o.z }
    pub fn cross(self, o: Vec3) -> Vec3 {
        Vec3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    pub fn length(self) -> f32 { self.dot(self).sqrt() }
    pub fn normalized(self) -> Vec3 {
        let len = self.length();
        if len <= 1e-9 { Vec3::ZERO } else { self * (1.0 / len) }
    }
    pub fn distance(self, o: Vec3) -> f32 { (self - o).length() }
}

impl std::ops::Add for Vec3 {
    type Output = Vec3;
    fn add(self, r: Vec3) -> Vec3 { Vec3::new(self.x + r.x, self.y + r.y, self.z + r.z) }
}
impl std::ops::Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, r: Vec3) -> Vec3 { Vec3::new(self.x - r.x, self.y - r.y, self.z - r.z) }
}
impl std::ops::Mul<f32> for Vec3 {
    type Output = Vec3;
    fn mul(self, r: f32) -> Vec3 { Vec3::new(self.x * r, self.y * r, self.z * r) }
}
impl std::ops::Div<f32> for Vec3 {
    type Output = Vec3;
    fn div(self, r: f32) -> Vec3 { Vec3::new(self.x / r, self.y / r, self.z / r) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub w: f32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Quat {
    pub const IDENTITY: Quat = Quat { w: 1.0, x: 0.0, y: 0.0, z: 0.0 };

    pub fn from_axis_angle(axis: Vec3, radians: f32) -> Self {
        let a = axis.normalized();
        let (s, c) = (radians * 0.5).sin_cos();
        Quat { w: c, x: a.x * s, y: a.y * s, z: a.z * s }
    }

    /// Hamilton product: `self * other` applies `other` first, then `self`.
    pub fn mul(self, o: Quat) -> Quat {
        Quat {
            w: self.w * o.w - self.x * o.x - self.y * o.y - self.z * o.z,
            x: self.w * o.x + self.x * o.w + self.y * o.z - self.z * o.y,
            y: self.w * o.y - self.x * o.z + self.y * o.w + self.z * o.x,
            z: self.w * o.z + self.x * o.y - self.y * o.x + self.z * o.w,
        }
    }

    pub fn rotate(self, v: Vec3) -> Vec3 {
        let u = Vec3::new(self.x, self.y, self.z);
        let two = u * (2.0 * u.dot(v));
        let rest = v * (self.w * self.w - u.dot(u));
        two + rest + u.cross(v) * (2.0 * self.w)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self { Transform::identity() }
}

impl Transform {
    pub fn identity() -> Self {
        Transform {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
    }

    pub fn from_translation(t: Vec3) -> Self { Transform { translation: t, ..Transform::identity() } }

    pub fn from_rotation(rotation: Quat) -> Self { Transform { rotation, ..Transform::identity() } }

    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let scaled = Vec3::new(p.x * self.scale.x, p.y * self.scale.y, p.z * self.scale.z);
        self.rotation.rotate(scaled) + self.translation
    }

    /// `self * child`: the parent's scale acts on the child's offset.
    pub fn compose(&self, child: &Transform) -> Transform {
        let offset = Vec3::new(
            child.translation.x * self.scale.x,
            child.translation.y * self.scale.y,
            child.translation.z * self.scale.z,
        );
        Transform {
            translation: self.translation + self.rotation.rotate(offset),
            rotation: self.rotation.mul(child.rotation),
            scale: Vec3::new(
                self.scale.x * child.scale.x,
                self.scale.y * child.scale.y,
                self.scale.z * child.scale.z,
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// Bind transform relative to the parent.
    pub local: Transform,
}

impl Bone {
    pub fn new(name: &str, parent: Option<usize>, local: Transform) -> Self {
        Bone { name: name.to_string(), parent, local }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Armature {
    /// Parents must appear before their children.
    pub bones: Vec<Bone>,
}

impl Armature {
    pub fn new(bones: Vec<Bone>) -> Self { Armature { bones } }

    pub fn world_transforms(&self) -> Vec<Transform> {
        let mut world = vec![Transform::identity(); self.bones.len()];
        for (i, bone) in self.bones.iter().enumerate() {
            world[i] = match bone.parent {
                Some(p) if p < i => world[p].compose(&bone.local),
                _ => bone.local,
            };
        }
        world
    }

    pub fn world_positions(&self) -> Vec<Vec3> {
        self.world_transforms().iter().map(|t| t.translation).collect()
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }
}

/// One vertex influence. `bone` indexes the armature.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Influence {
    pub bone: usize,
    pub weight: f32,
}

impl Influence {
    pub fn new(bone: usize, weight: f32) -> Self { Influence { bone, weight } }
}

/// Clamps negative weights, then scales the four so they sum to 1. Returns
/// false when every weight was zero and the array was left untouched.
pub fn normalize_weights(weights: &mut [Influence; 4]) -> bool {
    let mut sum = 0.0;
    for w in weights.iter_mut() {
        w.weight = w.weight.max(0.0);
        sum += w.weight;
    }
    if sum <= 1e-9 {
        return false;
    }
    for w in weights.iter_mut() {
        w.weight /= sum;
    }
    true
}

/// Linear blend skinning of one point. The divisor is the actual weight sum, so
/// weights need not be pre-normalised; a zero-sum vertex is left where it was.
pub fn skin_point(position: Vec3, weights: &[Influence; 4], bones: &[Transform]) -> Vec3 {
    let mut sum = 0.0;
    let mut out = Vec3::ZERO;
    for inf in weights.iter() {
        if inf.weight <= 0.0 {
            continue;
        }
        let Some(bone) = bones.get(inf.bone) else { continue };
        out = out + bone.transform_point(position) * inf.weight;
        sum += inf.weight;
    }
    if sum <= 1e-9 { position } else { out / sum }
}

/// Result of the two-bone solve. `reached` is false when the target was outside
/// the annulus the chain can cover; `end` is then the closest reachable point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IkSolution {
    pub mid: Vec3,
    pub end: Vec3,
    pub reached: bool,
}

/// Analytic two-bone IK. `l1` is root→mid, `l2` is mid→end. The pole is a
/// position hint (as in a knee or elbow target), not a direction.
pub fn two_bone_ik(root: Vec3, target: Vec3, pole: Vec3, l1: f32, l2: f32) -> IkSolution {
    let l1 = l1.max(1e-6);
    let l2 = l2.max(1e-6);
    let to_target = target - root;
    let dist = to_target.length();
    let dir = if dist <= 1e-9 { Vec3::new(0.0, 1.0, 0.0) } else { to_target / dist };
    let min_reach = (l1 - l2).abs();
    let max_reach = l1 + l2;
    let reached = dist <= max_reach + 1e-5 && dist >= min_reach - 1e-5;
    let d = dist.clamp(min_reach.max(1e-6), max_reach);

    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let mut bend = (pole - root) - dir * (pole - root).dot(dir);
    if bend.length() <= 1e-6 {
        // Degenerate pole: choose an axis least aligned with the target.
        let helper = if dir.x.abs() < 0.9 { Vec3::new(1.0, 0.0, 0.0) } else { Vec3::new(0.0, 1.0, 0.0) };
        bend = dir.cross(helper);
    }
    let bend = bend.normalized();

    let mid = root + dir * (l1 * cos_a) + bend * (l1 * sin_a);
    let end = if reached { target } else { root + dir * d };
    IkSolution { mid, end, reached }
}

pub struct RigFeature;

impl Feature for RigFeature {
    fn key(&self) -> &'static str { "studio.p1.rig" }
    fn name(&self) -> &'static str { "Rigging" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["Armature::world_transforms", "skin_point", "normalize_weights", "two_bone_ik", "Transform::compose"]
    }
    fn run(&self, c: &mut Checks) {
        let arm = Armature::new(vec![
            Bone::new("hips", None, Transform::from_rotation(Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), std::f32::consts::FRAC_PI_2))),
            Bone::new("chest", Some(0), Transform::from_translation(Vec3::new(0.0, 0.0, 1.0))),
            Bone::new("head", Some(1), Transform::from_translation(Vec3::new(0.0, 0.5, 0.0))),
        ]);
        let world = arm.world_transforms();
        c.close("a rotated parent swings the child to +X", world[1].translation.x.into(), 1.0, 1e-5);
        c.close("the child does not drift in Z", world[1].translation.z.into(), 0.0, 1e-5);
        c.close("world positions compose two levels", world[2].translation.x.into(), 1.0, 1e-5);
        c.close("the head sits half a metre above the chest", world[2].translation.y.into(), 0.5, 1e-5);

        let rest = [Transform::identity(); 2];
        let weights = [Influence::new(0, 1.0), Influence::new(1, 0.0), Influence::new(0, 0.0), Influence::new(0, 0.0)];
        let p = Vec3::new(0.25, 1.5, -0.5);
        c.ok(
            "skin is identity when weights sum to one at rest",
            skin_point(p, &weights, &rest).distance(p) < 1e-6,
        );
        let half = [Influence::new(0, 0.5), Influence::new(1, 0.5), Influence::new(0, 0.0), Influence::new(0, 0.0)];
        c.ok("two rest bones still give identity", skin_point(p, &half, &rest).distance(p) < 1e-6);

        let mut raw = [Influence::new(0, 2.0), Influence::new(1, 1.0), Influence::new(2, 1.0), Influence::new(3, 0.0)];
        c.ok("normalisation reports success", normalize_weights(&mut raw));
        c.close("weights renormalise to one", raw.iter().map(|i| i.weight).sum::<f32>().into(), 1.0, 1e-6);
        c.close("the dominant weight keeps its share", raw[0].weight.into(), 0.5, 1e-6);
        let mut zero = [Influence::new(0, 0.0); 4];
        c.ok("an empty weight set is rejected", !normalize_weights(&mut zero));

        let posed = [Transform::from_rotation(Quat::from_axis_angle(Vec3::new(0.0, 0.0, 1.0), std::f32::consts::FRAC_PI_2)), Transform::identity()];
        let single = [Influence::new(0, 1.0), Influence::new(0, 0.0), Influence::new(0, 0.0), Influence::new(0, 0.0)];
        let rotated = skin_point(Vec3::new(1.0, 0.0, 0.0), &single, &posed);
        c.close("a 90° bone maps +X to +Y", rotated.y.into(), 1.0, 1e-5);

        let root = Vec3::ZERO;
        let target = Vec3::new(1.0, 1.0, 0.0);
        let ik = two_bone_ik(root, target, Vec3::new(0.0, 0.0, 1.0), 1.0, 1.0);
        c.ok("a reachable target is reached", ik.reached);
        c.ok("the solved end lands on the target", ik.end.distance(target) < 1e-5);
        c.close("the upper bone keeps its length", ik.mid.distance(root).into(), 1.0, 1e-5);
        c.close("the lower bone keeps its length", ik.end.distance(ik.mid).into(), 1.0, 1e-5);
        c.ok("the pole bends the elbow out of plane", ik.mid.z > 0.1);

        let far = two_bone_ik(root, Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0), 1.0, 1.0);
        c.ok("an unreachable target is reported", !far.reached);
        c.close("an unreachable chain straightens to its full length", far.end.length().into(), 2.0, 1e-5);
        c.close("the straight chain points at the target", far.end.x.into(), 2.0, 1e-5);
        c.close("a straight chain has no bend", far.mid.distance(Vec3::new(1.0, 0.0, 0.0)).into(), 0.0, 1e-5);

        let composed = Transform { translation: Vec3::new(1.0, 0.0, 0.0), scale: Vec3::new(2.0, 2.0, 2.0), ..Transform::identity() }
            .compose(&Transform::from_translation(Vec3::new(0.0, 2.0, 0.0)));
        c.close("compose applies the parent scale to the offset", composed.translation.y.into(), 4.0, 1e-5);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes_its_own_checks() {
        let r = tsbe_core::run_feature(&RigFeature);
        assert!(r.failures.is_empty(), "{:?}", r.failures);
        assert!(r.checks >= 10);
    }

    #[test]
    fn parent_rotation_moves_the_child() {
        let arm = Armature::new(vec![
            Bone::new("root", None, Transform::from_rotation(Quat::from_axis_angle(Vec3::new(1.0, 0.0, 0.0), std::f32::consts::FRAC_PI_2))),
            Bone::new("tip", Some(0), Transform::from_translation(Vec3::new(0.0, 1.0, 0.0))),
        ]);
        let tip = arm.world_positions()[1];
        assert!((tip.y - 0.0).abs() < 1e-5);
        assert!((tip.z - 1.0).abs() < 1e-5);
    }

    #[test]
    fn linear_blend_is_identity_at_rest_and_midway_when_split() {
        let p = Vec3::new(2.0, 3.0, 4.0);
        let bones = [Transform::identity(); 2];
        let mut w = [Influence::new(0, 1.0), Influence::new(1, 1.0), Influence::new(0, 0.0), Influence::new(0, 0.0)];
        assert!(normalize_weights(&mut w));
        assert!(skin_point(p, &w, &bones).distance(p) < 1e-6);

        let mut bones = [Transform::identity(); 2];
        bones[1] = Transform::from_translation(Vec3::new(2.0, 0.0, 0.0));
        let blended = skin_point(Vec3::ZERO, &w, &bones);
        assert!((blended.x - 1.0).abs() < 1e-5);
    }

    #[test]
    fn ik_keeps_bone_lengths_and_clamps_far_targets() {
        let root = Vec3::new(0.5, 0.5, 0.0);
        let target = Vec3::new(1.5, 1.0, 0.0);
        let sol = two_bone_ik(root, target, Vec3::new(0.0, 0.0, 1.0), 0.8, 0.8);
        assert!(sol.reached);
        assert!((sol.mid.distance(root) - 0.8).abs() < 1e-5);
        assert!((sol.end.distance(sol.mid) - 0.8).abs() < 1e-5);
        assert!(sol.end.distance(target) < 1e-5);

        let far = two_bone_ik(root, Vec3::new(5.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0), 0.8, 0.8);
        assert!(!far.reached);
        assert!((far.end.distance(root) - 1.6).abs() < 1e-5);
        assert!((far.mid.distance(root) - 0.8).abs() < 1e-5);
    }
}
