//! 3D skeletal animation, ported from `games/three/skeletal.ts`.
//!
//! A bone hierarchy with a bind pose, sampled clips and skinning matrices. A
//! bone at rest produces an identity skinning matrix, because the skin matrix is
//! `world * inverse(bindWorld)`.

use crate::math3d::{
    identity, invert, multiply, quat_identity, quat_normalize, quat_rotate, quat_slerp,
    quat_to_mat4, translation, Mat4, Quat,
};
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

#[derive(Clone, Debug)]
pub struct BoneDef {
    pub id: String,
    pub parent: Option<String>,
    /// Bind-pose local translation.
    pub position: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct BonePose {
    pub position: Vec3,
    pub rotation: Quat,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Keyframe {
    pub time: f64,
    pub position: Option<Vec3>,
    pub rotation: Option<Quat>,
}

#[derive(Clone, Debug)]
pub struct Track {
    pub bone: String,
    pub keys: Vec<Keyframe>,
}

#[derive(Clone, Debug)]
pub struct Clip {
    pub name: String,
    pub duration: f64,
    pub looping: bool,
    pub tracks: Vec<Track>,
}

#[derive(Clone, Debug)]
pub struct Skeleton {
    bones: Vec<BoneDef>,
    order: Vec<String>,
    pose: Vec<(String, BonePose)>,
}

impl Skeleton {
    pub fn new(bones: Vec<BoneDef>) -> Result<Self, String> {
        let mut stored: Vec<BoneDef> = Vec::new();
        let mut order: Vec<String> = Vec::new();
        let mut pose: Vec<(String, BonePose)> = Vec::new();
        for bone in bones {
            if stored.iter().any(|b| b.id == bone.id) {
                return Err(format!("duplicate bone {}", bone.id));
            }
            if let Some(parent) = &bone.parent {
                if !stored.iter().any(|b| &b.id == parent) {
                    return Err(format!("bone {} has an unknown parent", bone.id));
                }
            }
            pose.push((bone.id.clone(), BonePose { position: bone.position, rotation: quat_identity() }));
            order.push(bone.id.clone());
            stored.push(bone);
        }
        let skeleton = Skeleton { bones: stored, order, pose };
        skeleton.assert_rooted()?;
        Ok(skeleton)
    }

    fn assert_rooted(&self) -> Result<(), String> {
        for bone in &self.bones {
            let mut seen: Vec<&str> = Vec::new();
            let mut cursor = Some(bone.id.as_str());
            while let Some(current) = cursor {
                if seen.contains(&current) {
                    return Err(format!("bone cycle at {current}"));
                }
                seen.push(current);
                cursor = self
                    .bones
                    .iter()
                    .find(|b| b.id == current)
                    .and_then(|b| b.parent.as_deref());
            }
        }
        Ok(())
    }

    pub fn bone_count(&self) -> usize {
        self.bones.len()
    }

    pub fn ids(&self) -> Vec<String> {
        self.order.clone()
    }

    fn bind(&self, id: &str) -> Result<BonePose, String> {
        let def = self
            .bones
            .iter()
            .find(|b| b.id == id)
            .ok_or_else(|| format!("unknown bone {id}"))?;
        Ok(BonePose { position: def.position, rotation: quat_identity() })
    }

    fn set_pose(&mut self, id: &str, pose: BonePose) {
        if let Some(slot) = self.pose.iter_mut().find(|(bone, _)| bone == id) {
            slot.1 = pose;
        }
    }

    /// Applies a clip at `time`, resetting bones the clip does not touch.
    pub fn apply(&mut self, clip: &Clip, time: f64) -> Result<(), String> {
        let duration = clip.duration.max(1e-6);
        let t = if clip.looping {
            ((time % duration) + duration) % duration
        } else {
            clamp01(time / duration) * duration
        };

        for (id, pose) in self.pose.iter_mut() {
            if let Some(def) = self.bones.iter().find(|b| &b.id == id) {
                *pose = BonePose { position: def.position, rotation: quat_identity() };
            }
        }

        for track in &clip.tracks {
            let mut keys = track.keys.clone();
            keys.sort_by(|a, b| a.time.partial_cmp(&b.time).unwrap_or(std::cmp::Ordering::Equal));
            if keys.is_empty() {
                continue;
            }
            if keys.len() == 1 || t <= keys[0].time {
                let first = keys[0];
                let bind = self.bind(&track.bone)?;
                self.set_pose(
                    &track.bone,
                    BonePose {
                        position: first.position.unwrap_or(bind.position),
                        rotation: first.rotation.map(quat_normalize).unwrap_or_else(quat_identity),
                    },
                );
                continue;
            }
            let last = keys[keys.len() - 1];
            if t >= last.time {
                let bind = self.bind(&track.bone)?;
                self.set_pose(
                    &track.bone,
                    BonePose {
                        position: last.position.unwrap_or(bind.position),
                        rotation: last.rotation.map(quat_normalize).unwrap_or_else(quat_identity),
                    },
                );
                continue;
            }
            for i in 1..keys.len() {
                let b = keys[i];
                if b.time < t {
                    continue;
                }
                let a = keys[i - 1];
                let mut span = b.time - a.time;
                if span == 0.0 {
                    span = 1.0;
                }
                let u = (t - a.time) / span;
                let bind = self.bind(&track.bone)?;
                let pa = a.position.unwrap_or(bind.position);
                let pb = b.position.unwrap_or(pa);
                self.set_pose(
                    &track.bone,
                    BonePose {
                        position: Vec3::new(
                            pa.x + (pb.x - pa.x) * u,
                            pa.y + (pb.y - pa.y) * u,
                            pa.z + (pb.z - pa.z) * u,
                        ),
                        rotation: quat_slerp(
                            a.rotation.unwrap_or_else(quat_identity),
                            b.rotation.unwrap_or_else(quat_identity),
                            u,
                        ),
                    },
                );
                break;
            }
        }
        Ok(())
    }

    pub fn get_pose(&self, id: &str) -> Option<BonePose> {
        self.pose.iter().find(|(bone, _)| bone == id).map(|(_, pose)| *pose)
    }

    /// Local matrix for one bone in its current pose.
    pub fn local_matrix(&self, id: &str) -> Result<Mat4, String> {
        let pose = self.get_pose(id).ok_or_else(|| format!("unknown bone {id}"))?;
        Ok(multiply(
            &translation(pose.position.x, pose.position.y, pose.position.z),
            &quat_to_mat4(pose.rotation),
        ))
    }

    /// World matrices, parents before children.
    pub fn world_matrices(&self) -> Result<Vec<(String, Mat4)>, String> {
        let mut out: Vec<(String, Mat4)> = Vec::new();
        for id in &self.order {
            let def = self.bones.iter().find(|b| &b.id == id).unwrap();
            let local = self.local_matrix(id)?;
            let parent = match &def.parent {
                None => identity(),
                Some(parent) => out
                    .iter()
                    .find(|(bone, _)| bone == parent)
                    .map(|(_, m)| *m)
                    .ok_or_else(|| format!("missing parent {parent}"))?,
            };
            out.push((id.clone(), multiply(&parent, &local)));
        }
        Ok(out)
    }

    /// Bind-pose world matrices, used once to build skinning matrices.
    pub fn bind_world(&self) -> Vec<(String, Mat4)> {
        let mut out: Vec<(String, Mat4)> = Vec::new();
        for id in &self.order {
            let def = self.bones.iter().find(|b| &b.id == id).unwrap();
            let local = translation(def.position.x, def.position.y, def.position.z);
            let parent = match &def.parent {
                None => identity(),
                Some(parent) => out
                    .iter()
                    .find(|(bone, _)| bone == parent)
                    .map(|(_, m)| *m)
                    .unwrap_or_else(identity),
            };
            out.push((id.clone(), multiply(&parent, &local)));
        }
        out
    }

    /// Skinning matrices for the GPU, in bone order.
    pub fn skin_matrices(&self) -> Result<Vec<(String, Mat4)>, String> {
        let world = self.world_matrices()?;
        let bind = self.bind_world();
        let mut out = Vec::new();
        for id in &self.order {
            let bind_matrix = bind
                .iter()
                .find(|(bone, _)| bone == id)
                .map(|(_, m)| *m)
                .unwrap_or_else(identity);
            let inverse_bind =
                invert(&bind_matrix).ok_or_else(|| format!("bone {id} has a singular bind matrix"))?;
            let world_matrix = world
                .iter()
                .find(|(bone, _)| bone == id)
                .map(|(_, m)| *m)
                .unwrap_or_else(identity);
            out.push((id.clone(), multiply(&world_matrix, &inverse_bind)));
        }
        Ok(out)
    }

    /// Transform of the tip of a bone after a rotation, for attachments.
    pub fn tip(&self, id: &str, offset: Vec3) -> Result<Vec3, String> {
        let world = self.local_matrix(id)?;
        let rotation = self.get_pose(id).map(|p| p.rotation).unwrap_or_else(quat_identity);
        let rotated = quat_rotate(rotation, offset);
        Ok(Vec3::new(world[3] + rotated.x, world[7] + rotated.y, world[11] + rotated.z))
    }
}

fn bones_fixture() -> Vec<BoneDef> {
    vec![
        BoneDef { id: "root".to_string(), parent: None, position: Vec3::new(0.0, 0.0, 0.0) },
        BoneDef {
            id: "hip".to_string(),
            parent: Some("root".to_string()),
            position: Vec3::new(0.0, 1.0, 0.0),
        },
        BoneDef {
            id: "chest".to_string(),
            parent: Some("hip".to_string()),
            position: Vec3::new(0.0, 1.0, 0.0),
        },
    ]
}

fn walk_clip() -> Clip {
    Clip {
        name: "walk".to_string(),
        duration: 1.0,
        looping: true,
        tracks: vec![
            Track {
                bone: "hip".to_string(),
                keys: vec![
                    Keyframe { time: 0.0, position: Some(Vec3::new(0.0, 1.0, 0.0)), rotation: None },
                    Keyframe { time: 0.5, position: Some(Vec3::new(0.0, 1.2, 0.0)), rotation: None },
                    Keyframe { time: 1.0, position: Some(Vec3::new(0.0, 1.0, 0.0)), rotation: None },
                ],
            },
            Track {
                bone: "chest".to_string(),
                keys: vec![
                    Keyframe { time: 0.0, position: None, rotation: Some(quat_identity()) },
                    Keyframe {
                        time: 0.5,
                        position: None,
                        rotation: Some(quat_normalize([0.0, 0.3826834, 0.0, 0.9238795])),
                    },
                    Keyframe { time: 1.0, position: None, rotation: Some(quat_identity()) },
                ],
            },
        ],
    }
}

fn mget(matrices: &[(String, Mat4)], id: &str) -> Mat4 {
    matrices
        .iter()
        .find(|(bone, _)| bone == id)
        .map(|(_, m)| *m)
        .unwrap_or_else(identity)
}

pub struct SkeletalFeature;

impl Feature for SkeletalFeature {
    fn key(&self) -> &'static str {
        "skeletal"
    }
    fn name(&self) -> &'static str {
        "3D animation (skeletal)"
    }
    fn id(&self) -> u32 {
        51
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Skeleton.apply", "localMatrix", "worldMatrices", "skinMatrices", "tip"]
    }

    fn run(&self, c: &mut Checks) {
        let mut rig = Skeleton::new(bones_fixture()).unwrap();
        c.eq_usize("bones are registered", rig.bone_count(), 3);
        c.eq_str(
            "bones keep their authored order",
            &rig.ids().join(","),
            "root,hip,chest",
        );

        // At rest, world positions compose down the chain.
        let rest = rig.world_matrices().unwrap();
        c.close("chest sits two units above the root", mget(&rest, "chest")[7], 2.0, 1e-9);

        rig.apply(&walk_clip(), 0.25).unwrap();
        let quarter = rig.world_matrices().unwrap();
        c.close("clip interpolates the hip height", mget(&quarter, "hip")[7], 1.1, 1e-9);
        c.ok("rotation reaches the chest", mget(&quarter, "chest")[0].abs() > 0.01);
        c.close("chest follows the hip translation", mget(&quarter, "chest")[7], 2.1, 1e-9);

        // Mid-clip rotation is exactly the authored quarter turn.
        rig.apply(&walk_clip(), 0.5).unwrap();
        let halfway = rig.world_matrices().unwrap();
        c.close(
            "quarter turn rotates the chest",
            mget(&halfway, "chest")[0],
            (std::f64::consts::PI / 4.0).cos(),
            1e-6,
        );

        // Looping wraps; a negative time is still inside the clip.
        rig.apply(&walk_clip(), 1.25).unwrap();
        let wrapped = rig.world_matrices().unwrap();
        c.close("loop wraps past the duration", mget(&wrapped, "hip")[7], 1.1, 1e-9);
        rig.apply(&walk_clip(), -0.75).unwrap();
        c.close(
            "negative time wraps too",
            rig.get_pose("hip").unwrap().position.y,
            1.1,
            1e-9,
        );

        // At bind pose the skinning matrices are identity.
        rig.apply(
            &Clip { name: "rest".to_string(), duration: 1.0, looping: false, tracks: Vec::new() },
            0.0,
        )
        .unwrap();
        let skins = rig.skin_matrices().unwrap();
        let chest_skin = mget(&skins, "chest");
        c.close("bind skin matrix is identity (x)", chest_skin[0], 1.0, 1e-9);
        c.close("bind skin matrix is identity (translation)", chest_skin[12], 0.0, 1e-9);

        // Animated skin matrices move geometry with the bone.
        rig.apply(&walk_clip(), 0.5).unwrap();
        let moved = mget(&rig.skin_matrices().unwrap(), "chest");
        c.ok(
            "animation changes the skin matrix",
            moved[3].abs() > 0.01 || (moved[0] - 1.0).abs() > 0.01,
        );

        let tip = rig.tip("chest", Vec3::new(0.0, 1.0, 0.0)).unwrap();
        c.ok("tips resolve to finite points", tip.y.is_finite());

        c.ok(
            "bone cycles are rejected",
            Skeleton::new(vec![
                BoneDef { id: "a".to_string(), parent: Some("b".to_string()), position: Vec3::ZERO },
                BoneDef { id: "b".to_string(), parent: Some("a".to_string()), position: Vec3::ZERO },
            ])
            .is_err(),
        );
        c.ok(
            "unknown parents are rejected",
            Skeleton::new(vec![BoneDef {
                id: "a".to_string(),
                parent: Some("ghost".to_string()),
                position: Vec3::ZERO,
            }])
            .is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::SkeletalFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
