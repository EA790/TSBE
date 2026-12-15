//! Scene building for the 3D layer.
//!
//! The core owns the camera, frustum culling, depth ordering and level of
//! detail; the host owns the GPU. `build_frame` emits a view-projection matrix
//! and an ordered draw list that a wgpu (or WebGPU) renderer consumes directly,
//! which keeps the expensive, GPU-bound part out of wasm and the testable part
//! in Rust.
//!
//! Order matters: opaque instances are drawn front to back so early-z rejects
//! hidden fragments, and the sort is stable on index so two frames of the same
//! scene present identically.

use crate::feature::{Checks, Feature};
use crate::math::{Mat4, Vec3};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: Vec3,
    pub target: Vec3,
    pub up: Vec3,
    /// Vertical field of view, radians.
    pub fov: f64,
}

impl Camera {
    pub fn looking_at(eye: Vec3, target: Vec3) -> Camera {
        Camera {
            eye,
            target,
            up: Vec3::new(0.0, 1.0, 0.0),
            fov: 60.0_f64.to_radians(),
        }
    }

    pub fn view_projection(&self, aspect: f64, near: f64, far: f64) -> Mat4 {
        let projection = Mat4::perspective(self.fov, aspect, near, far);
        let view = Mat4::look_at(self.eye, self.target, self.up);
        projection.multiply(view)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Instance {
    pub position: Vec3,
    /// Uniform scale in world units; the host expands it to a quad or box.
    pub scale: f64,
    pub tint: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawItem {
    pub index: usize,
    /// Distance from the camera; smaller is nearer.
    pub depth: f64,
    /// 1 is full detail, 2 and 3 are coarser meshes.
    pub lod: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// Column-major, ready for a uniform buffer.
    pub view_proj: [f64; 16],
    pub draw: Vec<DrawItem>,
    pub culled: usize,
}

fn project(matrix: &Mat4, point: Vec3) -> [f64; 4] {
    let p = [point.x, point.y, point.z, 1.0];
    let mut out = [0.0; 4];
    for row in 0..4 {
        for k in 0..4 {
            out[row] += matrix.m[k * 4 + row] * p[k];
        }
    }
    out
}

/// Level of detail by distance, as fractions of the far plane.
fn lod_for(distance: f64, far: f64) -> u8 {
    if distance < far * 0.35 {
        1
    } else if distance < far * 0.7 {
        2
    } else {
        3
    }
}

pub fn build_frame(camera: &Camera, instances: &[Instance], aspect: f64, near: f64, far: f64) -> Frame {
    let view_proj = camera.view_projection(aspect, near, far);
    let mut draw = Vec::with_capacity(instances.len());
    let mut culled = 0;

    for (index, instance) in instances.iter().enumerate() {
        let clip = project(&view_proj, instance.position);
        let w = clip[3];
        // Behind the camera, or outside the clip volume once perspective-divided.
        if w <= 1e-6 {
            culled += 1;
            continue;
        }
        let ndc = [clip[0] / w, clip[1] / w, clip[2] / w];
        let margin = 1.0 + instance.scale / 10.0;
        if ndc[0].abs() > margin || ndc[1].abs() > margin || ndc[2] < 0.0 || ndc[2] > 1.0 {
            culled += 1;
            continue;
        }
        let depth = instance.position.sub(camera.eye).length();
        draw.push(DrawItem {
            index,
            depth,
            lod: lod_for(depth, far),
        });
    }

    // Front to back, stable on the source index for identical frames.
    draw.sort_by(|a, b| {
        a.depth
            .partial_cmp(&b.depth)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.index.cmp(&b.index))
    });

    Frame {
        view_proj: view_proj.m,
        draw,
        culled,
    }
}

pub struct RenderFeature;

impl Feature for RenderFeature {
    fn key(&self) -> &'static str {
        "render"
    }

    fn name(&self) -> &'static str {
        "3D rendering"
    }

    fn run(&self, c: &mut Checks) {
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO);
        let near = 0.1;
        let far = 100.0;

        let visible = [
            Instance { position: Vec3::ZERO, scale: 1.0, tint: [1.0, 1.0, 1.0] },
            Instance { position: Vec3::new(0.0, 0.0, -10.0), scale: 1.0, tint: [0.8, 0.2, 0.2] },
            Instance { position: Vec3::new(0.0, 0.0, 20.0), scale: 1.0, tint: [0.2, 0.8, 0.2] },
        ];
        let frame = build_frame(&camera, &visible, 16.0 / 9.0, near, far);
        c.eq_usize("only instances in front are drawn", frame.draw.len(), 2);
        c.eq_usize("the instance behind is culled", frame.culled, 1);
        c.ok("draw order is front to back", frame.draw.windows(2).all(|pair| pair[0].depth <= pair[1].depth));
        c.eq_usize("the nearest instance leads", frame.draw[0].index, 0);
        c.ok("the nearest instance is full detail", frame.draw[0].lod == 1);

        let far_away = [Instance { position: Vec3::new(0.0, 0.0, -80.0), scale: 1.0, tint: [1.0, 1.0, 1.0] }];
        let distant = build_frame(&camera, &far_away, 1.0, near, far);
        c.ok("a distant instance drops to a coarse mesh", distant.draw.first().map(|item| item.lod) == Some(3));

        // The matrix is the one a GPU expects: origin maps to a point in front.
        let projected = project(&Mat4 { m: frame.view_proj }, Vec3::ZERO);
        c.ok("the target has positive w in clip space", projected[3] > 0.0);
        let ndc_z = projected[2] / projected[3];
        c.ok("the target depth lands inside 0..1", ndc_z > 0.0 && ndc_z < 1.0);
        c.close("the target is centred horizontally", projected[0] / projected[3], 0.0, 1e-9);

        let identical = build_frame(&camera, &visible, 16.0 / 9.0, near, far);
        c.eq_str("two frames of one scene are identical", &format!("{:?}", frame.draw), &format!("{:?}", identical.draw));

        // Off to the side of a narrow frustum: culled, not drawn.
        let side = [Instance { position: Vec3::new(60.0, 0.0, 0.0), scale: 1.0, tint: [1.0, 1.0, 1.0] }];
        c.ok("an instance outside the frustum is culled", build_frame(&camera, &side, 0.5, near, far).draw.is_empty());

        let empty = build_frame(&camera, &[], 1.0, near, far);
        c.ok("an empty scene draws nothing", empty.draw.is_empty() && empty.culled == 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frustum_connects_near_and_far_planes() {
        let camera = Camera::looking_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO);
        let matrix = camera.view_projection(1.0, 0.1, 50.0);
        let near = project(&matrix, Vec3::new(0.0, 0.0, 4.9));
        let far = project(&matrix, Vec3::new(0.0, 0.0, -45.0));
        assert!((near[2] / near[3]).abs() < 0.01);
        assert!((far[2] / far[3] - 1.0).abs() < 0.01);
    }

    #[test]
    fn lod_steps_with_distance() {
        assert_eq!(lod_for(1.0, 100.0), 1);
        assert_eq!(lod_for(50.0, 100.0), 2);
        assert_eq!(lod_for(90.0, 100.0), 3);
    }
}
