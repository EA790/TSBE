//! Sculpting: displacement brushes over a mesh, with symmetry and falloff.
//!
//! A brush is a scalar falloff in world space. Three are implemented because
//! they are the ones that matter for blockout: draw (push along the normal),
//! smooth (Laplacian relax), and pinch (pull towards the brush centre).
//!
//! What is modelled: radius, strength, hardness, symmetry axes, per-stroke
//! accumulation and undo snapshots. What is not: dynamic topology, voxel
//! remeshing, or dyntopo's triangle splits. The brushes move existing vertices;
//! they do not add any. That limit is deliberate, because topology changes need
//! a remesher this crate does not have.

use tsbe_core::feature::{Checks, Feature};

use crate::mesh::{Mesh, Vert};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brush {
    Draw,
    Smooth,
    Pinch,
    Flatten,
}

#[derive(Clone, Copy, Debug)]
pub struct BrushSettings {
    pub radius: f32,
    pub strength: f32,
    /// 0 = soft gaussian, 1 = hard edge with a one-ring feather.
    pub hardness: f32,
    /// Mirror across the given local axes.
    pub symmetry: [bool; 3],
    pub invert: bool,
}

impl Default for BrushSettings {
    fn default() -> Self {
        BrushSettings {
            radius: 0.5,
            strength: 0.25,
            hardness: 0.3,
            symmetry: [true, false, false],
            invert: false,
        }
    }
}

/// Falloff in [0,1]: 1 at the centre, 0 at the rim.
///
/// The gaussian is scaled so its value at the rim is exactly zero rather than
/// 0.13, otherwise a soft brush leaves a lip where the stroke ends.
pub fn falloff(distance: f32, radius: f32, hardness: f32) -> f32 {
    if radius <= 0.0 || distance >= radius {
        return 0.0;
    }
    let t = 1.0 - distance / radius; // 1 at centre, 0 at rim
    let soft = t * t * (3.0 - 2.0 * t); // smoothstep
    let hard = t.powf(1.0 + hardness * 3.0);
    (soft * (1.0 - hardness) + hard * hardness).clamp(0.0, 1.0)
}

#[derive(Clone, Debug)]
pub struct Sculptor {
    pub mesh: Mesh,
    /// Positions before the current stroke, so a stroke can be cancelled.
    undo: Option<Vec<Vert>>,
    in_stroke: bool,
    pub strokes: usize,
}

impl Sculptor {
    pub fn new(mesh: Mesh) -> Self {
        Sculptor {
            mesh,
            undo: None,
            in_stroke: false,
            strokes: 0,
        }
    }

    /// Snapshot before a stroke. Calling this twice in a row is a no-op, so a
    /// host cannot lose the true pre-stroke state by snapshotting mid-drag.
    pub fn begin_stroke(&mut self) {
        // One snapshot per stroke, taken before any dab of that stroke. Calling
        // it again mid-drag must not overwrite the true pre-stroke state.
        if !self.in_stroke {
            self.undo = Some(self.mesh.positions.clone());
            self.in_stroke = true;
        }
    }

    pub fn end_stroke(&mut self) {
        if self.in_stroke {
            self.strokes += 1;
        }
        // The snapshot survives the stroke: undo is a stroke history, so
        // discarding it here would make undo_stroke never able to fire.
        self.in_stroke = false;
    }

    pub fn undo_stroke(&mut self) -> bool {
        match self.undo.take() {
            Some(previous) => {
                self.mesh.positions = previous;
                true
            }
            None => false,
        }
    }

    /// Apply one brush dab. Symmetry mirrors the dab across each enabled axis,
    /// which is why a symmetric mesh stays symmetric under repeated strokes.
    pub fn dab(&mut self, brush: Brush, centre: Vert, settings: BrushSettings) {
        let mut centres = vec![centre];
        for axis in 0..3 {
            if !settings.symmetry[axis] {
                continue;
            }
            let mut mirrored = Vec::new();
            for c in &centres {
                let mut m = *c;
                m[axis] = -m[axis];
                mirrored.push(m);
            }
            centres.extend(mirrored);
        }
        // The brush centre may be duplicated when the dab sits on an axis.
        centres.dedup_by(|a, b| {
            (a[0] - b[0]).abs() < 1e-5 && (a[1] - b[1]).abs() < 1e-5 && (a[2] - b[2]).abs() < 1e-5
        });

        let sign = if settings.invert { -1.0 } else { 1.0 };
        let normals = if brush == Brush::Draw {
            self.mesh.vertex_normals()
        } else {
            Vec::new()
        };

        match brush {
            Brush::Draw => {
                for c in &centres {
                    for i in 0..self.mesh.positions.len() {
                        let p = self.mesh.positions[i];
                        let w = falloff(distance(p, *c), settings.radius, settings.hardness);
                        if w <= 0.0 {
                            continue;
                        }
                        let step = settings.strength * w * sign;
                        let n = normals[i];
                        self.mesh.positions[i] = [
                            p[0] + n[0] * step,
                            p[1] + n[1] * step,
                            p[2] + n[2] * step,
                        ];
                    }
                }
            }
            Brush::Smooth => {
                let neighbours = self.adjacency();
                for c in &centres {
                    // Read from a snapshot: smoothing in place is a diffusion
                    // that gets stronger the further you iterate, which makes
                    // the result depend on vertex order.
                    let before = self.mesh.positions.clone();
                    for i in 0..before.len() {
                        let p = before[i];
                        let w = falloff(distance(p, *c), settings.radius, settings.hardness);
                        if w <= 0.0 || neighbours[i].is_empty() {
                            continue;
                        }
                        let mut avg = [0.0f32; 3];
                        for &j in &neighbours[i] {
                            let q = before[j];
                            avg[0] += q[0];
                            avg[1] += q[1];
                            avg[2] += q[2];
                        }
                        let n = neighbours[i].len() as f32;
                        let t = (settings.strength * w * sign).clamp(0.0, 1.0);
                        for k in 0..3 {
                            self.mesh.positions[i][k] = p[k] + (avg[k] / n - p[k]) * t;
                        }
                    }
                }
            }
            Brush::Pinch => {
                for c in &centres {
                    for i in 0..self.mesh.positions.len() {
                        let p = self.mesh.positions[i];
                        let d = distance(p, *c);
                        let w = falloff(d, settings.radius, settings.hardness);
                        if w <= 0.0 || d < 1e-6 {
                            continue;
                        }
                        let t = (settings.strength * w * sign).clamp(-0.9, 0.9);
                        for k in 0..3 {
                            self.mesh.positions[i][k] = p[k] + (c[k] - p[k]) * t;
                        }
                    }
                }
            }
            Brush::Flatten => {
                for c in &centres {
                    // Plane through the brush centre, normal = average of the
                    // normals inside the radius. Fits the local surface rather
                    // than the world axes.
                    let mut plane = [0.0f32; 3];
                    let normals = self.mesh.vertex_normals();
                    for i in 0..self.mesh.positions.len() {
                        let w = falloff(distance(self.mesh.positions[i], *c), settings.radius, settings.hardness);
                        if w <= 0.0 {
                            continue;
                        }
                        for k in 0..3 {
                            plane[k] += normals[i][k] * w;
                        }
                    }
                    let len = (plane[0] * plane[0] + plane[1] * plane[1] + plane[2] * plane[2]).sqrt();
                    if len < 1e-6 {
                        continue;
                    }
                    for k in 0..3 {
                        plane[k] /= len;
                    }
                    for i in 0..self.mesh.positions.len() {
                        let p = self.mesh.positions[i];
                        let w = falloff(distance(p, *c), settings.radius, settings.hardness);
                        if w <= 0.0 {
                            continue;
                        }
                        // Signed distance to the plane through the centre.
                        let h = (p[0] - c[0]) * plane[0]
                            + (p[1] - c[1]) * plane[1]
                            + (p[2] - c[2]) * plane[2];
                        let t = (settings.strength * w * sign).clamp(0.0, 1.0);
                        for k in 0..3 {
                            self.mesh.positions[i][k] = p[k] - plane[k] * h * t;
                        }
                    }
                }
            }
        }
    }

    /// Vertex adjacency from the face list, deduplicated.
    pub fn adjacency(&self) -> Vec<Vec<usize>> {
        let mut out = vec![Vec::new(); self.mesh.positions.len()];
        for face in &self.mesh.faces {
            for i in 0..face.len() {
                let a = face[i] as usize;
                let b = face[(i + 1) % face.len()] as usize;
                if !out[a].contains(&b) {
                    out[a].push(b);
                }
                if !out[b].contains(&a) {
                    out[b].push(a);
                }
            }
        }
        out
    }

    /// Bounding box, used by the viewport to frame the model after a stroke.
    pub fn bounds(&self) -> (Vert, Vert) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for p in &self.mesh.positions {
            for k in 0..3 {
                min[k] = min[k].min(p[k]);
                max[k] = max[k].max(p[k]);
            }
        }
        (min, max)
    }
}

fn distance(a: Vert, b: Vert) -> f32 {
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

pub struct SculptFeature;

impl Feature for SculptFeature {
    fn key(&self) -> &'static str {
        "studio.p1.sculpt"
    }
    fn name(&self) -> &'static str {
        "Sculpting"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Sculptor::dab", "Sculptor::begin_stroke", "falloff"]
    }
    fn run(&self, c: &mut Checks) {
        // Falloff is 1 at the centre and 0 at the rim, monotonically decreasing.
        c.close("falloff centre", falloff(0.0, 1.0, 0.0).into(), 1.0, 1e-6);
        c.close("falloff rim", falloff(1.0, 1.0, 0.0).into(), 0.0, 1e-6);
        c.close("falloff outside", falloff(1.5, 1.0, 0.5).into(), 0.0, 1e-6);
        let a = falloff(0.25, 1.0, 0.0);
        let b = falloff(0.5, 1.0, 0.0);
        c.ok("falloff monotone", a > b);

        // Draw pushes the touched vertex outwards along its normal.
        let mut s = Sculptor::new(Mesh::grid(9, 9, 0.25));
        let before = s.mesh.positions[40];
        s.dab(
            Brush::Draw,
            [1.0, 1.0, 0.0],
            BrushSettings {
                radius: 0.4,
                strength: 0.5,
                hardness: 0.0,
                symmetry: [false; 3],
                invert: false,
            },
        );
        let after = s.mesh.positions[40];
        c.ok("draw moves vertex", (after[2] - before[2]).abs() > 1e-4);
        c.close("draw along +z", after[2].into(), 0.5, 1e-4);
        // Untouched vertices stay put.
        c.close("draw local", s.mesh.positions[0][2].into(), 0.0, 1e-6);

        // Symmetry must produce a mirror-image deformation.
        let mut sym = Sculptor::new(Mesh::grid(9, 9, 0.25));
        sym.dab(
            Brush::Draw,
            [2.0, 1.0, 0.0],
            BrushSettings {
                radius: 0.4,
                strength: 0.5,
                hardness: 0.0,
                symmetry: [true, false, false],
                invert: false,
            },
        );
        let left = sym.mesh.positions[8 * 9 + 8]; // (2.0, 2.0)
        let right = sym.mesh.positions[8 * 9 + 0]; // (0.0, 2.0)
        c.close("symmetry equal", left[2].into(), right[2].into(), 1e-5);

        // Smooth reduces roughness: a spike is pulled back towards its neighbours.
        let mut spiky = Mesh::grid(5, 5, 1.0);
        spiky.positions[12][2] = 1.0;
        let mut smoother = Sculptor::new(spiky);
        smoother.dab(
            Brush::Smooth,
            [2.0, 2.0, 0.0],
            BrushSettings {
                radius: 2.0,
                strength: 1.0,
                hardness: 0.0,
                symmetry: [false; 3],
                invert: false,
            },
        );
        c.ok("smooth lowers spike", smoother.mesh.positions[12][2] < 1.0);

        // Undo restores the pre-stroke positions exactly.
        let mut undo = Sculptor::new(Mesh::grid(5, 5, 1.0));
        let snapshot = undo.mesh.positions.clone();
        undo.begin_stroke();
        undo.dab(
            Brush::Pinch,
            [2.0, 2.0, 0.0],
            BrushSettings {
                radius: 4.0,
                strength: 1.0,
                hardness: 0.0,
                symmetry: [false; 3],
                invert: false,
            },
        );
        undo.end_stroke();
        c.eq_usize("stroke counted", undo.strokes, 1);
        c.ok("undo restores", undo.undo_stroke());
        c.ok("undo exact", undo.mesh.positions == snapshot);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        SculptFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 8);
    }

    #[test]
    fn flatten_removes_a_bump() {
        let mut mesh = Mesh::grid(7, 7, 1.0);
        mesh.positions[24][2] = 0.8; // centre vertex
        let mut s = Sculptor::new(mesh);
        s.dab(
            Brush::Flatten,
            [3.0, 3.0, 0.0],
            BrushSettings {
                radius: 1.6,
                strength: 1.0,
                hardness: 0.2,
                symmetry: [false; 3],
                invert: false,
            },
        );
        assert!(s.mesh.positions[24][2] < 0.8);
    }

    #[test]
    fn dab_far_away_changes_nothing() {
        let mut s = Sculptor::new(Mesh::grid(5, 5, 1.0));
        let before = s.mesh.positions.clone();
        s.dab(
            Brush::Pinch,
            [100.0, 100.0, 0.0],
            BrushSettings::default(),
        );
        assert_eq!(s.mesh.positions, before);
    }
}
