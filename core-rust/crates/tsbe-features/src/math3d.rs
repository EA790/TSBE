//! 3D maths shared by every `three/` feature, ported from `games/three/math3d.ts`.
//!
//! Column-vector convention with row-major storage: `m[row * 4 + col]`, and
//! `multiply(a, b)` applies `b` first, then `a`. That is the same order the
//! TypeScript module documents, so every ported formula reads identically.
//!
//! Storage is a fixed `[f64; 16]` rather than a struct: the TypeScript code
//! indexes flat arrays, and a port that keeps the same indices is much easier to
//! diff against its reference.

use tsbe_core::math::Vec3;
use tsbe_core::clamp01;

pub type Mat4 = [f64; 16];
pub type Quat = [f64; 4];

pub fn identity() -> Mat4 {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
}

pub fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0; 16];
    for row in 0..4 {
        for col in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[row * 4 + k] * b[k * 4 + col];
            }
            out[row * 4 + col] = sum;
        }
    }
    out
}

pub fn translation(x: f64, y: f64, z: f64) -> Mat4 {
    let mut m = identity();
    m[3] = x;
    m[7] = y;
    m[11] = z;
    m
}

pub fn scaling(x: f64, y: f64, z: f64) -> Mat4 {
    let mut m = identity();
    m[0] = x;
    m[5] = y;
    m[10] = z;
    m
}

pub fn rotation_x(rad: f64) -> Mat4 {
    let c = rad.cos();
    let s = rad.sin();
    [1.0, 0.0, 0.0, 0.0, 0.0, c, -s, 0.0, 0.0, s, c, 0.0, 0.0, 0.0, 0.0, 1.0]
}

pub fn rotation_y(rad: f64) -> Mat4 {
    let c = rad.cos();
    let s = rad.sin();
    [c, 0.0, s, 0.0, 0.0, 1.0, 0.0, 0.0, -s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0]
}

pub fn rotation_z(rad: f64) -> Mat4 {
    let c = rad.cos();
    let s = rad.sin();
    [c, -s, 0.0, 0.0, s, c, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]
}

pub fn compose(position: Vec3, rotation: Quat, scale: Vec3) -> Mat4 {
    multiply(
        &multiply(
            &translation(position.x, position.y, position.z),
            &quat_to_mat4(rotation),
        ),
        &scaling(scale.x, scale.y, scale.z),
    )
}

pub fn transform_point(m: &Mat4, p: Vec3) -> Vec3 {
    let x = m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3];
    let y = m[4] * p.x + m[5] * p.y + m[6] * p.z + m[7];
    let z = m[8] * p.x + m[9] * p.y + m[10] * p.z + m[11];
    let w = m[12] * p.x + m[13] * p.y + m[14] * p.z + m[15];
    if w.abs() > 1e-9 && (w - 1.0).abs() > 1e-9 {
        return Vec3::new(x / w, y / w, z / w);
    }
    Vec3::new(x, y, z)
}

/// Projects a world point to normalised device coordinates, or `None` when it is
/// behind the eye (or exactly on the eye plane, where `w` collapses to zero).
pub fn project_ndc(m: &Mat4, p: Vec3) -> Option<Vec3> {
    let cx = m[0] * p.x + m[1] * p.y + m[2] * p.z + m[3];
    let cy = m[4] * p.x + m[5] * p.y + m[6] * p.z + m[7];
    let cz = m[8] * p.x + m[9] * p.y + m[10] * p.z + m[11];
    let cw = m[12] * p.x + m[13] * p.y + m[14] * p.z + m[15];
    if cw <= 1e-9 {
        return None;
    }
    Some(Vec3::new(cx / cw, cy / cw, cz / cw))
}

pub fn transform_direction(m: &Mat4, v: Vec3) -> Vec3 {
    Vec3::new(
        m[0] * v.x + m[1] * v.y + m[2] * v.z,
        m[4] * v.x + m[5] * v.y + m[6] * v.z,
        m[8] * v.x + m[9] * v.y + m[10] * v.z,
    )
}

/// Perspective projection. The TS original throws on invalid clip planes; the
/// port returns the identity instead of panicking so a host cannot bring down
/// the worker, and callers validate their own near/far first.
pub fn perspective(fov_y_rad: f64, aspect: f64, near: f64, far: f64) -> Mat4 {
    if near <= 0.0 || far <= near {
        return identity();
    }
    let f = 1.0 / (fov_y_rad / 2.0).tan();
    [
        f / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        (far + near) / (near - far),
        (2.0 * far * near) / (near - far),
        0.0,
        0.0,
        -1.0,
        0.0,
    ]
}

pub fn orthographic(left: f64, right: f64, bottom: f64, top: f64, near: f64, far: f64) -> Mat4 {
    [
        2.0 / (right - left),
        0.0,
        0.0,
        -(right + left) / (right - left),
        0.0,
        2.0 / (top - bottom),
        0.0,
        -(top + bottom) / (top - bottom),
        0.0,
        0.0,
        -2.0 / (far - near),
        -(far + near) / (far - near),
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Mat4 {
    let z = Vec3::new(eye.x - target.x, eye.y - target.y, eye.z - target.z).normalized();
    let x = up.cross(z).normalized();
    let y = z.cross(x);
    [
        x.x,
        x.y,
        x.z,
        -x.dot(eye),
        y.x,
        y.y,
        y.z,
        -y.dot(eye),
        z.x,
        z.y,
        z.z,
        -z.dot(eye),
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

pub fn quat_identity() -> Quat {
    [0.0, 0.0, 0.0, 1.0]
}

pub fn quat_from_axis_angle(axis: Vec3, rad: f64) -> Quat {
    let n = axis.normalized();
    let half = rad / 2.0;
    let s = half.sin();
    [n.x * s, n.y * s, n.z * s, half.cos()]
}

pub fn quat_from_yaw_pitch(yaw: f64, pitch: f64) -> Quat {
    let cy = (yaw / 2.0).cos();
    let sy = (yaw / 2.0).sin();
    let cp = (pitch / 2.0).cos();
    let sp = (pitch / 2.0).sin();
    // qY(yaw) * qX(pitch): yaw around +Y, pitch around +X.
    [cy * sp, sy * cp, -sy * sp, cy * cp]
}

pub fn quat_multiply(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn quat_normalize(q: Quat) -> Quat {
    let l = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    let l = if l == 0.0 { 1.0 } else { l };
    [q[0] / l, q[1] / l, q[2] / l, q[3] / l]
}

/// Rotates a vector by a unit quaternion.
pub fn quat_rotate(q: Quat, v: Vec3) -> Vec3 {
    let [x, y, z, w] = q;
    let ix = w * v.x + y * v.z - z * v.y;
    let iy = w * v.y + z * v.x - x * v.z;
    let iz = w * v.z + x * v.y - y * v.x;
    let iw = -x * v.x - y * v.y - z * v.z;
    Vec3::new(
        ix * w + iw * -x + iy * -z - iz * -y,
        iy * w + iw * -y + iz * -x - ix * -z,
        iz * w + iw * -z + ix * -y - iy * -x,
    )
}

pub fn quat_slerp(a: Quat, b: Quat, t: f64) -> Quat {
    let dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    let mut cos = dot;
    let mut target = b;
    if cos < 0.0 {
        cos = -cos;
        target = [-b[0], -b[1], -b[2], -b[3]];
    }
    if cos > 0.9995 {
        return quat_normalize([
            a[0] + (target[0] - a[0]) * t,
            a[1] + (target[1] - a[1]) * t,
            a[2] + (target[2] - a[2]) * t,
            a[3] + (target[3] - a[3]) * t,
        ]);
    }
    let theta = cos.clamp(-1.0, 1.0).acos();
    let sin_theta = theta.sin();
    let wa = ((1.0 - t) * theta).sin() / sin_theta;
    let wb = (t * theta).sin() / sin_theta;
    [
        a[0] * wa + target[0] * wb,
        a[1] * wa + target[1] * wb,
        a[2] * wa + target[2] * wb,
        a[3] * wa + target[3] * wb,
    ]
}

/// Rotation half of a quaternion as a matrix.
pub fn quat_to_mat4(q: Quat) -> Mat4 {
    let [x, y, z, w] = quat_normalize(q);
    [
        1.0 - 2.0 * (y * y + z * z),
        2.0 * (x * y - z * w),
        2.0 * (x * z + y * w),
        0.0,
        2.0 * (x * y + z * w),
        1.0 - 2.0 * (x * x + z * z),
        2.0 * (y * z - x * w),
        0.0,
        2.0 * (x * z - y * w),
        2.0 * (y * z + x * w),
        1.0 - 2.0 * (x * x + y * y),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

/// Axis-aligned world box, shared by culling, shadows and the renderer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds3 {
    pub min: Vec3,
    pub max: Vec3,
}

pub fn bounds_center(b: &Bounds3) -> Vec3 {
    Vec3::new(
        (b.min.x + b.max.x) / 2.0,
        (b.min.y + b.max.y) / 2.0,
        (b.min.z + b.max.z) / 2.0,
    )
}

/// Radius of the sphere that encloses the box.
pub fn bounds_radius(b: &Bounds3) -> f64 {
    ((b.max.x - b.min.x).powi(2) + (b.max.y - b.min.y).powi(2) + (b.max.z - b.min.z).powi(2)).sqrt()
        / 2.0
}

pub fn bounds_valid(b: &Bounds3) -> bool {
    b.min.x <= b.max.x && b.min.y <= b.max.y && b.min.z <= b.max.z
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub nx: f64,
    pub ny: f64,
    pub nz: f64,
    pub d: f64,
}

/// Six planes of a view-projection matrix, normals pointing inward.
pub fn frustum_planes(view_proj: &Mat4) -> Vec<Plane> {
    let row = |i: usize| [view_proj[i * 4], view_proj[i * 4 + 1], view_proj[i * 4 + 2], view_proj[i * 4 + 3]];
    let r0 = row(0);
    let r1 = row(1);
    let r2 = row(2);
    let r3 = row(3);
    let raw = [
        [r3[0] + r0[0], r3[1] + r0[1], r3[2] + r0[2], r3[3] + r0[3]],
        [r3[0] - r0[0], r3[1] - r0[1], r3[2] - r0[2], r3[3] - r0[3]],
        [r3[0] + r1[0], r3[1] + r1[1], r3[2] + r1[2], r3[3] + r1[3]],
        [r3[0] - r1[0], r3[1] - r1[1], r3[2] - r1[2], r3[3] - r1[3]],
        [r3[0] + r2[0], r3[1] + r2[1], r3[2] + r2[2], r3[3] + r2[3]],
        [r3[0] - r2[0], r3[1] - r2[1], r3[2] - r2[2], r3[3] - r2[3]],
    ];
    raw.iter()
        .map(|p| {
            let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            let l = if l == 0.0 { 1.0 } else { l };
            Plane { nx: p[0] / l, ny: p[1] / l, nz: p[2] / l, d: p[3] / l }
        })
        .collect()
}

pub fn plane_distance(plane: &Plane, p: Vec3) -> f64 {
    plane.nx * p.x + plane.ny * p.y + plane.nz * p.z + plane.d
}

pub fn frustum_contains_sphere(planes: &[Plane], center: Vec3, radius: f64) -> bool {
    for plane in planes {
        if plane_distance(plane, center) < -radius {
            return false;
        }
    }
    true
}

pub fn frustum_contains_aabb(planes: &[Plane], min: Vec3, max: Vec3) -> bool {
    for plane in planes {
        // Positive vertex: the corner furthest along the plane normal.
        let px = if plane.nx >= 0.0 { max.x } else { min.x };
        let py = if plane.ny >= 0.0 { max.y } else { min.y };
        let pz = if plane.nz >= 0.0 { max.z } else { min.z };
        if plane.nx * px + plane.ny * py + plane.nz * pz + plane.d < 0.0 {
            return false;
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

/// Inverts a rigid or uniformly-scaled affine matrix.
pub fn invert(m: &Mat4) -> Option<Mat4> {
    // Gauss-Jordan on the augmented [m | I]. Row-major storage, so this inverts
    // exactly the matrix `multiply` and `transform_point` understand.
    let mut a = *m;
    let mut inv = identity();
    for col in 0..4 {
        let mut pivot = col;
        let mut best = a[col * 4 + col].abs();
        for row in (col + 1)..4 {
            let value = a[row * 4 + col].abs();
            if value > best {
                best = value;
                pivot = row;
            }
        }
        if best < 1e-12 {
            return None;
        }
        if pivot != col {
            for k in 0..4 {
                let ai = col * 4 + k;
                let bi = pivot * 4 + k;
                a.swap(ai, bi);
                inv.swap(ai, bi);
            }
        }
        let scale = 1.0 / a[col * 4 + col];
        for k in 0..4 {
            a[col * 4 + k] *= scale;
            inv[col * 4 + k] *= scale;
        }
        for row in 0..4 {
            if row == col {
                continue;
            }
            let factor = a[row * 4 + col];
            if factor == 0.0 {
                continue;
            }
            for k in 0..4 {
                a[row * 4 + k] -= factor * a[col * 4 + k];
                inv[row * 4 + k] -= factor * inv[col * 4 + k];
            }
        }
    }
    Some(inv)
}

/// Distance along a ray to a plane, or `None` when parallel or behind.
pub fn ray_plane(ray: &Ray, plane: &Plane) -> Option<f64> {
    let denom = plane.nx * ray.dir.x + plane.ny * ray.dir.y + plane.nz * ray.dir.z;
    if denom.abs() < 1e-9 {
        return None;
    }
    let t = -(plane_distance(plane, ray.origin)) / denom;
    if t >= 0.0 { Some(t) } else { None }
}

pub fn ray_sphere(ray: &Ray, center: Vec3, radius: f64) -> Option<f64> {
    let ox = ray.origin.x - center.x;
    let oy = ray.origin.y - center.y;
    let oz = ray.origin.z - center.z;
    let b = ox * ray.dir.x + oy * ray.dir.y + oz * ray.dir.z;
    let c = ox * ox + oy * oy + oz * oz - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let near = -b - sq;
    let far = -b + sq;
    if near >= 0.0 {
        return Some(near);
    }
    if far >= 0.0 { Some(far) } else { None }
}

/// Slab test; returns entry distance (0 when the origin is inside).
pub fn ray_aabb(ray: &Ray, min: Vec3, max: Vec3) -> Option<f64> {
    let mut tmin: f64 = 0.0;
    let mut tmax = f64::INFINITY;
    let axes = [
        (ray.origin.x, ray.dir.x, min.x, max.x),
        (ray.origin.y, ray.dir.y, min.y, max.y),
        (ray.origin.z, ray.dir.z, min.z, max.z),
    ];
    for (origin, dir, lo, hi) in axes {
        if dir.abs() < 1e-9 {
            if origin < lo || origin > hi {
                return None;
            }
            continue;
        }
        let mut t1 = (lo - origin) / dir;
        let mut t2 = (hi - origin) / dir;
        if t1 > t2 {
            std::mem::swap(&mut t1, &mut t2);
        }
        tmin = tmin.max(t1);
        tmax = tmax.min(t2);
        if tmin > tmax {
            return None;
        }
    }
    Some(tmin)
}

/// Möller–Trumbore. Two-sided by default, for walls and foliage.
pub fn ray_triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3, cull_backface: bool) -> Option<f64> {
    let e1 = Vec3::new(b.x - a.x, b.y - a.y, b.z - a.z);
    let e2 = Vec3::new(c.x - a.x, c.y - a.y, c.z - a.z);
    let p = ray.dir.cross(e2);
    let det = e1.dot(p);
    if if cull_backface { det < 1e-9 } else { det.abs() < 1e-9 } {
        return None;
    }
    let inv = 1.0 / det;
    let t0 = Vec3::new(ray.origin.x - a.x, ray.origin.y - a.y, ray.origin.z - a.z);
    let u = t0.dot(p) * inv;
    if u < 0.0 || u > 1.0 {
        return None;
    }
    let q = t0.cross(e1);
    let v = ray.dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t >= 0.0 { Some(t) } else { None }
}

/* ---------------------------------------------------------------- small helpers */

pub fn dot3(a: Vec3, b: Vec3) -> f64 {
    a.dot(b)
}

pub fn cross3(a: Vec3, b: Vec3) -> Vec3 {
    a.cross(b)
}

pub fn len3(v: Vec3) -> f64 {
    v.length()
}

pub fn normalize3(v: Vec3) -> Vec3 {
    v.normalized()
}

pub fn mix3(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    Vec3::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t, a.z + (b.z - a.z) * t)
}

pub fn smooth_clamp(t: f64) -> f64 {
    tsbe_core::smoothstep(clamp01(t))
}

pub fn length3(v: Vec3) -> f64 {
    len3(v)
}
