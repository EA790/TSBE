//! Deterministic maths shared by every core subsystem.
//!
//! The whole core avoids `f32` for simulation state: `f64` keeps a fixed step
//! reproducible across architectures, which is what lets a headless check
//! assert a position to six decimals and have it hold on wasm and native.

pub const EPSILON: f64 = 1e-9;

/// A 3-component vector. Used for positions, velocities and normals.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };

    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Vec3 { x, y, z }
    }

    pub fn add(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x + other.x, self.y + other.y, self.z + other.z)
    }

    pub fn sub(self, other: Vec3) -> Vec3 {
        Vec3::new(self.x - other.x, self.y - other.y, self.z - other.z)
    }

    pub fn scale(self, factor: f64) -> Vec3 {
        Vec3::new(self.x * factor, self.y * factor, self.z * factor)
    }

    pub fn dot(self, other: Vec3) -> f64 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Vec3) -> Vec3 {
        Vec3::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }

    pub fn normalized(self) -> Vec3 {
        let len = self.length();
        if len < EPSILON {
            Vec3::ZERO
        } else {
            self.scale(1.0 / len)
        }
    }

    pub fn lerp(self, other: Vec3, t: f64) -> Vec3 {
        self.add(other.sub(self).scale(clamp01(t)))
    }
}

pub fn clamp(value: f64, min: f64, max: f64) -> f64 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

pub fn clamp01(value: f64) -> f64 {
    clamp(value, 0.0, 1.0)
}

pub fn lerp(from: f64, to: f64, t: f64) -> f64 {
    from + (to - from) * clamp01(t)
}

/// Zero slope at both ends; a linear edge would show a crease.
pub fn smoothstep(t: f64) -> f64 {
    let x = clamp01(t);
    x * x * (3.0 - 2.0 * x)
}

/// Column-major 4x4 matrix, the layout WebGPU and wgpu both expect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mat4 {
    pub m: [f64; 16],
}

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4 {
        m: [
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0,
        ],
    };

    pub fn multiply(self, other: Mat4) -> Mat4 {
        let mut out = [0.0; 16];
        for col in 0..4 {
            for row in 0..4 {
                let mut sum = 0.0;
                for k in 0..4 {
                    sum += self.m[k * 4 + row] * other.m[col * 4 + k];
                }
                out[col * 4 + row] = sum;
            }
        }
        Mat4 { m: out }
    }

    /// Right-handed perspective with a 0..1 depth range, which is what WebGPU
    /// wants; OpenGL's -1..1 would halve the usable depth precision.
    pub fn perspective(fov_y_radians: f64, aspect: f64, near: f64, far: f64) -> Mat4 {
        let f = 1.0 / (fov_y_radians / 2.0).tan();
        let mut m = [0.0; 16];
        m[0] = f / aspect;
        m[5] = f;
        m[10] = far / (near - far);
        m[11] = -1.0;
        m[14] = (far * near) / (near - far);
        Mat4 { m }
    }

    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
        let forward = target.sub(eye).normalized();
        let right = forward.cross(up).normalized();
        let true_up = right.cross(forward);
        Mat4 {
            m: [
                right.x, true_up.x, -forward.x, 0.0, //
                right.y, true_up.y, -forward.y, 0.0, //
                right.z, true_up.z, -forward.z, 0.0, //
                -right.dot(eye), -true_up.dot(eye), forward.dot(eye), 1.0,
            ],
        }
    }

    pub fn translation(offset: Vec3) -> Mat4 {
        let mut m = Mat4::IDENTITY.m;
        m[12] = offset.x;
        m[13] = offset.y;
        m[14] = offset.z;
        Mat4 { m }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_basics_hold() {
        let a = Vec3::new(3.0, 4.0, 0.0);
        assert!((a.length() - 5.0).abs() < 1e-12);
        let unit = a.normalized();
        assert!((unit.length() - 1.0).abs() < 1e-12);
        assert_eq!(Vec3::ZERO.normalized(), Vec3::ZERO);
    }

    #[test]
    fn smoothstep_is_flat_at_both_ends() {
        assert_eq!(smoothstep(-1.0), 0.0);
        assert_eq!(smoothstep(0.0), 0.0);
        assert_eq!(smoothstep(1.0), 1.0);
        assert_eq!(smoothstep(2.0), 1.0);
        assert!((smoothstep(0.5) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn perspective_matches_webgpu_depth_range() {
        let m = Mat4::perspective(std::f64::consts::FRAC_PI_2, 1.0, 0.1, 100.0);
        // w = -z, and at the near plane the depth maps to 0.
        let near_point = [0.0, 0.0, -0.1, 1.0];
        let mut out = [0.0; 4];
        for row in 0..4 {
            for k in 0..4 {
                out[row] += m.m[k * 4 + row] * near_point[k];
            }
        }
        let depth = out[2] / out[3];
        assert!(depth.abs() < 1e-9, "near plane should map to 0, got {depth}");
    }

    #[test]
    fn look_at_puts_the_target_in_front() {
        let view = Mat4::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0));
        // The target (origin) should land at (0, 0, -5) in view space.
        let point = [0.0, 0.0, 0.0, 1.0];
        let mut out = [0.0; 4];
        for row in 0..4 {
            for k in 0..4 {
                out[row] += view.m[k * 4 + row] * point[k];
            }
        }
        assert!(out[2] < 0.0, "target should be in front of the camera");
        assert!((out[0]).abs() < 1e-9);
    }
}
