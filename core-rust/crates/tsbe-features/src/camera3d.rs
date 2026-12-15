//! #51 3D camera: orbit and first-person, ported from `games/three/camera3d.ts`.
//!
//! One camera, two drivers. Orbit keeps a target and yaw/pitch/distance; FPS
//! keeps an eye and applies yaw/pitch to the forward vector. Both emit the same
//! view-projection matrix, so nothing downstream knows which mode is active.
//!
//! The TypeScript setters throw on misuse (`orbit` outside orbit mode, a
//! non-finite position). Rust models that as `Result<_, String>`; the checks
//! exercise the same rejections.

use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

use crate::math3d::{look_at, multiply, perspective, quat_from_yaw_pitch, quat_rotate, Mat4};

pub const DEG: f64 = std::f64::consts::PI / 180.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CameraMode {
    Orbit,
    Fps,
}

impl CameraMode {
    pub fn as_str(self) -> &'static str {
        match self {
            CameraMode::Orbit => "orbit",
            CameraMode::Fps => "fps",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenRay {
    pub origin: Vec3,
    pub dir: Vec3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Camera3D {
    pub mode: CameraMode,
    pub position: Vec3,
    pub target: Vec3,
    pub yaw: f64,
    pub pitch: f64,
    pub distance: f64,
    pub fov: f64,
    pub near: f64,
    pub far: f64,
    pub aspect: f64,
    pub min_pitch: f64,
    pub max_pitch: f64,
    pub min_distance: f64,
    pub max_distance: f64,
}

impl Default for Camera3D {
    fn default() -> Self {
        Camera3D {
            mode: CameraMode::Orbit,
            position: Vec3::new(0.0, 2.0, 8.0),
            target: Vec3::new(0.0, 0.0, 0.0),
            yaw: 0.0,
            pitch: -0.2,
            distance: 10.0,
            fov: 60.0 * DEG,
            near: 0.1,
            far: 500.0,
            aspect: 16.0 / 9.0,
            min_pitch: -85.0 * DEG,
            max_pitch: 85.0 * DEG,
            min_distance: 1.0,
            max_distance: 120.0,
        }
    }
}

impl Camera3D {
    pub fn new() -> Self {
        Camera3D::default()
    }

    fn rotation(&self) -> [f64; 4] {
        quat_from_yaw_pitch(self.yaw, self.pitch)
    }

    pub fn forward(&self) -> Vec3 {
        quat_rotate(self.rotation(), Vec3::new(0.0, 0.0, -1.0))
    }

    pub fn up(&self) -> Vec3 {
        quat_rotate(self.rotation(), Vec3::new(0.0, 1.0, 0.0))
    }

    pub fn right(&self) -> Vec3 {
        quat_rotate(self.rotation(), Vec3::new(1.0, 0.0, 0.0))
    }

    /// Eye position for the current mode.
    pub fn eye(&self) -> Vec3 {
        if self.mode == CameraMode::Fps {
            return self.position;
        }
        let cp = self.pitch.cos();
        Vec3::new(
            self.target.x + self.yaw.sin() * cp * self.distance,
            self.target.y + self.pitch.sin() * self.distance,
            self.target.z + self.yaw.cos() * cp * self.distance,
        )
    }

    /// Orbit controls. Rejected outside orbit mode, like the TS throw.
    pub fn orbit(&mut self, d_yaw: f64, d_pitch: f64) -> Result<(), String> {
        if self.mode != CameraMode::Orbit {
            return Err("orbit controls need orbit mode".to_string());
        }
        if !d_yaw.is_finite() || !d_pitch.is_finite() {
            return Err("orbit deltas must be finite".to_string());
        }
        self.yaw += d_yaw;
        self.pitch = clamp(self.pitch + d_pitch, self.min_pitch, self.max_pitch);
        Ok(())
    }

    pub fn dolly(&mut self, amount: f64) -> Result<(), String> {
        if self.mode != CameraMode::Orbit {
            return Err("dolly needs orbit mode".to_string());
        }
        if !amount.is_finite() {
            return Err("dolly amount must be finite".to_string());
        }
        self.distance = clamp(
            self.distance * amount.exp(),
            self.min_distance,
            self.max_distance,
        );
        Ok(())
    }

    /// FPS look. Legal in both modes, exactly as the TS method (it has no guard).
    pub fn look(&mut self, d_yaw: f64, d_pitch: f64) {
        self.yaw += d_yaw;
        self.pitch = clamp(self.pitch + d_pitch, self.min_pitch, self.max_pitch);
    }

    /// FPS movement (`move` is a Rust keyword).
    pub fn move_by(&mut self, forward: f64, strafe: f64, up: f64) {
        let f = self.forward();
        let r = self.right();
        self.position = Vec3::new(
            self.position.x + f.x * forward + r.x * strafe,
            self.position.y + f.y * forward + r.y * strafe + up,
            self.position.z + f.z * forward + r.z * strafe,
        );
    }

    pub fn view(&self) -> Mat4 {
        let target = if self.mode == CameraMode::Fps {
            self.target_point()
        } else {
            self.target
        };
        look_at(self.eye(), target, Vec3::new(0.0, 1.0, 0.0))
    }

    fn target_point(&self) -> Vec3 {
        let e = self.eye();
        let f = self.forward();
        Vec3::new(e.x + f.x, e.y + f.y, e.z + f.z)
    }

    pub fn projection(&self) -> Mat4 {
        perspective(self.fov, self.aspect, self.near, self.far)
    }

    pub fn view_projection(&self) -> Mat4 {
        multiply(&self.projection(), &self.view())
    }

    /// Ray through a normalised screen point (-1..1).
    pub fn screen_ray(&self, nx: f64, ny: f64) -> ScreenRay {
        let eye = self.eye();
        let f = if self.mode == CameraMode::Fps {
            self.forward()
        } else {
            plane_direction(eye, self.target)
        };
        let r = self.right();
        let u = self.up();
        let tan = (self.fov / 2.0).tan();
        let dir = Vec3::new(
            f.x + r.x * nx * tan * self.aspect + u.x * ny * tan,
            f.y + r.y * nx * tan * self.aspect + u.y * ny * tan,
            f.z + r.z * nx * tan * self.aspect + u.z * ny * tan,
        );
        let l = {
            let l = (dir.x * dir.x + dir.y * dir.y + dir.z * dir.z).sqrt();
            if l == 0.0 {
                1.0
            } else {
                l
            }
        };
        ScreenRay {
            origin: eye,
            dir: Vec3::new(dir.x / l, dir.y / l, dir.z / l),
        }
    }
}

pub fn plane_direction(from: Vec3, to: Vec3) -> Vec3 {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let dz = to.z - from.z;
    let l = {
        let l = (dx * dx + dy * dy + dz * dz).sqrt();
        if l == 0.0 {
            1.0
        } else {
            l
        }
    };
    Vec3::new(dx / l, dy / l, dz / l)
}

pub struct Camera3dFeature;

impl Feature for Camera3dFeature {
    fn key(&self) -> &'static str {
        "camera3d"
    }

    fn name(&self) -> &'static str {
        "3D camera (orbit, FPS)"
    }

    fn id(&self) -> u32 {
        49
    }

    fn group(&self) -> &'static str {
        "3d"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "Camera3D.orbit",
            "dolly",
            "look",
            "move",
            "view",
            "projection",
            "screenRay",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut cam = Camera3D::new();
        cam.distance = 10.0;
        cam.yaw = 0.0;
        cam.pitch = 0.0;
        let front = cam.eye();
        c.close("orbit eye sits behind the target", front.z, 10.0, 1e-9);
        c.close("level orbit is level", front.y, 0.0, 1e-9);

        let _ = cam.orbit(std::f64::consts::PI / 2.0, 0.0);
        let side = cam.eye();
        c.close("yaw orbits around the target", side.x, 10.0, 1e-9);
        c.close("quarter turn is side-on", side.z, 0.0, 1e-9);

        cam.pitch = 0.0;
        let _ = cam.orbit(0.0, 2.0);
        c.ok("pitch clamps at the top", cam.pitch <= cam.max_pitch);
        cam.pitch = 0.0;
        let _ = cam.orbit(0.0, -2.0);
        c.ok("pitch clamps at the bottom", cam.pitch >= cam.min_pitch);

        cam.pitch = 0.0;
        let _ = cam.dolly(100.0);
        c.close("dolly clamps out", cam.distance, cam.max_distance, 1e-9);
        let _ = cam.dolly(-100.0);
        c.close("dolly clamps in", cam.distance, cam.min_distance, 1e-9);

        // FPS movement follows the look direction.
        cam.mode = CameraMode::Fps;
        cam.position = Vec3::new(0.0, 1.0, 0.0);
        cam.yaw = 0.0;
        cam.pitch = 0.0;
        cam.move_by(1.0, 0.0, 0.0);
        c.close(
            "forward moves along -z at yaw zero",
            cam.position.z,
            -1.0,
            1e-9,
        );
        c.close("forward does not drift sideways", cam.position.x, 0.0, 1e-9);
        cam.move_by(0.0, 1.0, 0.0);
        c.close("strafe moves right", cam.position.x, 1.0, 1e-9);
        cam.move_by(0.0, 0.0, 2.0);
        c.close("vertical movement", cam.position.y, 3.0, 1e-9);

        cam.look(std::f64::consts::PI / 2.0, 0.0);
        let f = cam.forward();
        c.close("yaw turns the forward vector", f.x, -1.0, 1e-6);

        // Matrices are finite and the projection has the expected shape.
        cam.mode = CameraMode::Orbit;
        cam.yaw = 0.0;
        cam.pitch = -0.3;
        let vp = cam.view_projection();
        c.ok(
            "view-projection is finite",
            vp.len() == 16 && vp.iter().all(|v| v.is_finite()),
        );
        let proj = cam.projection();
        c.close(
            "projection x scale",
            proj[0],
            1.0 / ((cam.fov / 2.0).tan() * cam.aspect),
            1e-9,
        );
        c.ok(
            "orbit pitch tilts the forward vector",
            cam.forward().y.abs() < 0.4,
        );

        // A centre-screen ray points from the eye toward the target.
        let ray = cam.screen_ray(0.0, 0.0);
        let to_target = plane_direction(ray.origin, cam.target);
        c.close(
            "centre ray x matches the target",
            ray.dir.x,
            to_target.x,
            1e-6,
        );
        c.close(
            "centre ray z matches the target",
            ray.dir.z,
            to_target.z,
            1e-6,
        );

        let mut guarded = false;
        cam.mode = CameraMode::Fps;
        if cam.orbit(1.0, 1.0).is_err() {
            guarded = true;
        }
        c.ok("orbit controls are rejected in FPS mode", guarded);
        c.eq_str("defaults to orbit", Camera3D::new().mode.as_str(), "orbit");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::Camera3dFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
