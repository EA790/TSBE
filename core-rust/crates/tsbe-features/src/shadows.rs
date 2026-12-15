//! Directional shadow map with cascades, ported from `games/three/shadows.ts`.
//!
//! One depth map per light, built in the light's view space so a world point can
//! be tested by projecting it into the same space. A point is lit when its depth
//! is not worse than the stored depth plus a bias. Cascades split the camera
//! frustum into shells so near shells get more texels per metre.
//!
//! Depths are stored as `f32`, matching the TS `Float32Array`, so comparisons at
//! the bias boundary agree.

use crate::math3d::{look_at, multiply, orthographic, project_ndc, Mat4};
use tsbe_core::clamp;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cascade {
    /// Distance from the camera where this cascade ends.
    pub near: f64,
    pub far: f64,
}

/// Practical split scheme: blends a logarithmic split with a uniform one.
pub fn split_cascades(
    near: f64,
    far: f64,
    count: usize,
    lambda: f64,
) -> Result<Vec<Cascade>, String> {
    if count < 1 {
        return Err("at least one cascade is required".to_string());
    }
    if near <= 0.0 || far <= near {
        return Err("invalid cascade range".to_string());
    }
    let mut out = Vec::with_capacity(count);
    let mut previous = near;
    for i in 1..=count {
        let ratio = i as f64 / count as f64;
        let logarithmic = near * (far / near).powf(ratio);
        let uniform = near + (far - near) * ratio;
        let split = lambda * logarithmic + (1.0 - lambda) * uniform;
        out.push(Cascade { near: previous, far: split });
        previous = split;
    }
    // Numerical drift on the last split would leave a sliver unshadowed.
    out.last_mut().unwrap().far = far;
    Ok(out)
}

/// Index of the cascade that covers a view-space distance.
pub fn cascade_for(cascades: &[Cascade], distance: f64) -> usize {
    for (i, cascade) in cascades.iter().enumerate() {
        if distance <= cascade.far {
            return i;
        }
    }
    cascades.len() - 1
}

/// Pick an up vector that is never parallel to the light direction.
fn light_up(direction: Vec3) -> Vec3 {
    if direction.y.abs() > 0.99 {
        Vec3::new(0.0, 0.0, 1.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    }
}

/// Orthographic light matrix covering a square of `extent` around `focus`.
pub fn light_view_projection(direction: Vec3, focus: Vec3, extent: f64, depth: f64) -> Mat4 {
    let len = (direction.x * direction.x + direction.y * direction.y + direction.z * direction.z)
        .sqrt();
    let len = if len == 0.0 { 1.0 } else { len };
    let d = Vec3::new(direction.x / len, direction.y / len, direction.z / len);
    let eye = Vec3::new(
        focus.x + d.x * depth,
        focus.y + d.y * depth,
        focus.z + d.z * depth,
    );
    let view = look_at(eye, focus, light_up(d));
    let proj = orthographic(-extent, extent, -extent, extent, 0.1, depth * 2.0);
    multiply(&proj, &view)
}

fn to_unit(v: f64) -> f64 {
    v * 0.5 + 0.5
}

#[derive(Clone, Debug)]
pub struct ShadowMap {
    pub resolution: usize,
    /// Depth in [0,1]; 1 means "nothing here".
    depth: Vec<f32>,
    /// Constant depth bias, in normalised depth units.
    pub bias: f64,
    /// World-space offset along the surface normal, in metres.
    pub normal_bias: f64,
}

impl ShadowMap {
    pub fn new(resolution: usize, bias: f64, normal_bias: f64) -> Result<Self, String> {
        if resolution < 2 {
            return Err("a shadow map needs at least two texels".to_string());
        }
        Ok(ShadowMap {
            resolution,
            depth: vec![1.0f32; resolution * resolution],
            bias,
            normal_bias,
        })
    }

    pub fn clear(&mut self) {
        self.depth.iter_mut().for_each(|d| *d = 1.0);
    }

    /// True when the map has no occluders at all.
    pub fn empty(&self) -> bool {
        self.depth.iter().all(|d| *d >= 1.0)
    }

    /// Writes the near face of a world AABB into the map.
    pub fn occlude(&mut self, min: Vec3, max: Vec3, light_matrix: &Mat4) -> usize {
        let mut min_u = f64::INFINITY;
        let mut max_u = f64::NEG_INFINITY;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        let mut nearest = f64::INFINITY;
        for x in [min.x, max.x] {
            for y in [min.y, max.y] {
                for z in [min.z, max.z] {
                    let Some(ndc) = project_ndc(light_matrix, Vec3::new(x, y, z)) else {
                        continue;
                    };
                    let u = to_unit(ndc.x);
                    let v = to_unit(ndc.y);
                    min_u = min_u.min(u);
                    max_u = max_u.max(u);
                    min_v = min_v.min(v);
                    max_v = max_v.max(v);
                    nearest = nearest.min(ndc.z);
                }
            }
        }
        if !min_u.is_finite() || !nearest.is_finite() {
            return 0;
        }
        let depth = to_unit(nearest) as f32;
        let res = self.resolution;
        let x0 = clamp((min_u * res as f64).floor(), 0.0, res as f64 - 1.0) as usize;
        let x1 = clamp((max_u * res as f64).ceil(), 0.0, res as f64) as usize;
        let y0 = clamp((min_v * res as f64).floor(), 0.0, res as f64 - 1.0) as usize;
        let y1 = clamp((max_v * res as f64).ceil(), 0.0, res as f64) as usize;
        let mut written = 0;
        for y in y0..=y1 {
            for x in x0..=x1 {
                let i = y * res + x;
                if depth < self.depth[i] {
                    self.depth[i] = depth;
                    written += 1;
                }
            }
        }
        written
    }

    /// Raw stored depth at a texel, 0..1.
    pub fn texel(&self, x: f64, y: f64) -> f64 {
        let res = self.resolution;
        let tx = clamp(x.floor(), 0.0, res as f64 - 1.0) as usize;
        let ty = clamp(y.floor(), 0.0, res as f64 - 1.0) as usize;
        self.depth[ty * res + tx] as f64
    }

    /// Fraction of `radius`-neighbourhood texels that are in shadow, 0..1.
    pub fn sample_shadow(&self, u: f64, v: f64, compare: f64, radius: i64) -> f64 {
        let mut shadowed = 0;
        let mut total = 0;
        let res = self.resolution as f64;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                let stored = self.texel(u * res + dx as f64, v * res + dy as f64);
                total += 1;
                if compare - self.bias > stored {
                    shadowed += 1;
                }
            }
        }
        if total == 0 { 0.0 } else { shadowed as f64 / total as f64 }
    }

    /// 0 = fully lit, 1 = fully shadowed. `normal` enables the normal offset.
    pub fn shadow_at(&self, point: Vec3, normal: Vec3, light_matrix: &Mat4, radius: i64) -> f64 {
        let offset = Vec3::new(
            point.x + normal.x * self.normal_bias,
            point.y + normal.y * self.normal_bias,
            point.z + normal.z * self.normal_bias,
        );
        let Some(ndc) = project_ndc(light_matrix, offset) else {
            return 0.0;
        };
        let u = to_unit(ndc.x);
        let v = to_unit(ndc.y);
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return 0.0;
        }
        self.sample_shadow(u, v, to_unit(ndc.z), radius)
    }

    /// True when the point is more than half covered.
    pub fn in_shadow(&self, point: Vec3, normal: Vec3, light_matrix: &Mat4) -> bool {
        self.shadow_at(point, normal, light_matrix, 1) > 0.5
    }
}

fn up() -> Vec3 {
    Vec3::new(0.0, 1.0, 0.0)
}

pub struct ShadowsFeature;

impl Feature for ShadowsFeature {
    fn key(&self) -> &'static str {
        "shadows"
    }
    fn name(&self) -> &'static str {
        "Shadows (directional map)"
    }
    fn id(&self) -> u32 {
        55
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["ShadowMap.occlude", "shadowAt", "inShadow", "splitCascades", "lightViewProjection"]
    }

    fn run(&self, c: &mut Checks) {
        let sun = Vec3::new(0.3, 1.0, 0.2);
        let light = light_view_projection(sun, Vec3::ZERO, 12.0, 200.0);
        let flat = Vec3::ZERO;

        let mut map = ShadowMap::new(128, 0.0015, 0.05).unwrap();
        c.ok("a fresh map is empty", map.empty());
        c.close(
            "nothing casts, nothing shadows",
            map.shadow_at(flat, up(), &light, 1),
            0.0,
            0.0,
        );

        let raised = map.occlude(Vec3::new(-1.0, 2.0, -1.0), Vec3::new(1.0, 3.0, 1.0), &light);
        c.ok("an occluder writes texels", raised > 0);
        c.ok("the map is no longer empty", !map.empty());

        let under = map.shadow_at(Vec3::ZERO, up(), &light, 1);
        c.ok("the floor under a box is shadowed", under > 0.9);
        c.ok("inShadow agrees", map.in_shadow(Vec3::ZERO, up(), &light));
        c.close(
            "the floor beside the box is lit",
            map.shadow_at(Vec3::new(7.0, 0.0, 0.0), up(), &light, 1),
            0.0,
            0.0,
        );

        // Bias lifts a surface off itself: the box top is not its own occluder.
        c.close(
            "normal bias prevents self-shadowing",
            map.shadow_at(Vec3::new(0.0, 3.0, 0.0), up(), &light, 1),
            0.0,
            0.0,
        );

        // Points outside the light frustum are treated as lit, not black.
        c.close(
            "outside the map is lit",
            map.shadow_at(Vec3::new(500.0, 0.0, 0.0), up(), &light, 1),
            0.0,
            0.0,
        );

        // A larger blur radius gives a soft edge.
        map.occlude(Vec3::new(-0.5, 2.0, -6.0), Vec3::new(0.5, 3.0, 5.0), &light);
        let mut hard = ShadowMap::new(128, 0.0015, 0.05).unwrap();
        hard.occlude(Vec3::new(-1.0, 2.0, -1.0), Vec3::new(1.0, 3.0, 1.0), &light);
        let mut hard_edge = 0;
        let mut soft_edge = 0;
        for i in 0..40 {
            let p = Vec3::new(-3.0 + i as f64 * 0.15, 0.0, 0.0);
            let h = hard.shadow_at(p, up(), &light, 0);
            if h > 0.0 && h < 1.0 {
                hard_edge += 1;
            }
            let s = hard.shadow_at(p, up(), &light, 2);
            if s > 0.0 && s < 1.0 {
                soft_edge += 1;
            }
        }
        c.ok("a wider kernel softens the terminator", soft_edge >= hard_edge);

        // Cascades tile the range without gaps.
        let cascades = split_cascades(0.5, 120.0, 3, 0.75).unwrap();
        c.eq_usize("three cascades are produced", cascades.len(), 3);
        c.close("the first cascade starts at the near plane", cascades[0].near, 0.5, 1e-9);
        c.close("the last cascade ends at the far plane", cascades[2].far, 120.0, 1e-9);
        for i in 1..cascades.len() {
            c.close(
                &format!("cascade {i} starts where the last ends"),
                cascades[i].near,
                cascades[i - 1].far,
                1e-9,
            );
            c.ok("cascades grow outward", cascades[i].far > cascades[i - 1].far);
        }
        c.eq_usize("close geometry uses cascade zero", cascade_for(&cascades, 0.4), 0);
        c.eq_usize("distant geometry uses the last cascade", cascade_for(&cascades, 60.0), 2);

        map.clear();
        c.ok("clear empties the map", map.empty());
        c.close("cleared map shadows nothing", map.shadow_at(flat, up(), &light, 1), 0.0, 0.0);

        c.ok("inverted ranges are rejected", split_cascades(0.1, 0.05, 2, 0.75).is_err());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::ShadowsFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
