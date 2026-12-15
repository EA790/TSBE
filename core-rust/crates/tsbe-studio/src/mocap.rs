//! mocap — turning front-camera landmarks into a 3D pose.
//!
//! One camera cannot measure depth, so this module does what every single-view
//! mocap tool does: it estimates a scale from the subject's apparent size and
//! back-projects the landmarks at that depth. A one-euro filter smooths the
//! result without the lag of a plain low-pass, and retargeting re-expresses the
//! solved directions on the target rig's bone lengths so a 1.9 m actor drives a
//! 1.6 m character without the feet sliding.
//!
//! Simplified: input is a landmark sequence, not decoded video — decoding and
//! landmark inference belong to the platform camera layer and are not in this
//! crate. There is no occlusion solve, no two-view refinement and no finger or
//! facial mocap here (the face has its own module). Frames where a joint is
//! occluded keep the last confident value and are flagged to the caller.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::Vec3;

/// One detected joint in image space. `visibility` is the detector's
/// confidence, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landmark {
    pub x: f64,
    pub y: f64,
    pub visibility: f64,
}

impl Landmark {
    pub fn new(x: f64, y: f64, visibility: f64) -> Landmark {
        Landmark { x, y, visibility: visibility.clamp(0.0, 1.0) }
    }
}

/// Pinhole intrinsics in pixels. `focal` is the same for x and y on a square
/// pixel sensor, which phone cameras are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub focal: f64,
    pub cx: f64,
    pub cy: f64,
}

impl Camera {
    pub fn new(focal: f64, cx: f64, cy: f64) -> Camera {
        Camera { focal, cx, cy }
    }

    /// Depth from apparent size: a subject `real_height` metres tall that spans
    /// `pixels` in the image is at `focal * real_height / pixels`.
    pub fn depth_for(&self, real_height: f64, pixels: f64) -> f64 {
        if pixels <= 1e-6 {
            return 0.0;
        }
        self.focal * real_height / pixels
    }

    /// Back-project an image point at a known depth. The result is in metres,
    /// y up (image y grows downward, which flips here).
    pub fn lift(&self, p: Landmark, depth: f64) -> Vec3 {
        Vec3::new(
            (p.x - self.cx) * depth / self.focal,
            -(p.y - self.cy) * depth / self.focal,
            depth,
        )
    }
}

/// One-euro filter (Casiez et al. 2012): a low-pass whose cutoff rises with the
/// signal's speed. Slow motion is smoothed hard, fast motion is not lagged.
#[derive(Clone, Debug, PartialEq)]
pub struct OneEuro {
    pub min_cutoff: f64,
    pub beta: f64,
    pub d_cutoff: f64,
    x_prev: Option<f64>,
    dx_prev: f64,
}

impl OneEuro {
    pub fn new(min_cutoff: f64, beta: f64, d_cutoff: f64) -> OneEuro {
        OneEuro { min_cutoff: min_cutoff.max(1e-3), beta, d_cutoff: d_cutoff.max(1e-3), x_prev: None, dx_prev: 0.0 }
    }

    fn alpha(cutoff: f64, dt: f64) -> f64 {
        let tau = 1.0 / (2.0 * std::f64::consts::PI * cutoff);
        1.0 / (1.0 + tau / dt.max(1e-9))
    }

    pub fn filter(&mut self, x: f64, dt: f64) -> f64 {
        let Some(prev) = self.x_prev else {
            self.x_prev = Some(x);
            return x;
        };
        let dx = (x - prev) / dt.max(1e-9);
        let ad = Self::alpha(self.d_cutoff, dt);
        let dx_hat = ad * dx + (1.0 - ad) * self.dx_prev;
        let cutoff = self.min_cutoff + self.beta * dx_hat.abs();
        let a = Self::alpha(cutoff, dt);
        let x_hat = a * x + (1.0 - a) * prev;
        self.x_prev = Some(x_hat);
        self.dx_prev = dx_hat;
        x_hat
    }

    pub fn value(&self) -> Option<f64> {
        self.x_prev
    }
}

/// A per-joint smoothed solve. Keeps the last confident position for joints the
/// detector lost, and reports which ones were carried over.
///
/// `filters` is indexed `joint * 3 + channel`: one filter per axis. Sharing one
/// filter across x/y/z makes the y estimate depend on how fast x moved, which
/// is exactly the kind of bug a flat height check catches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MocapSolver {
    pub filters: Vec<OneEuro>,
    pub last: Vec<Vec3>,
    pub carried: Vec<bool>,
    pub min_visibility: f64,
}

impl MocapSolver {
    pub fn new(joints: usize, min_visibility: f64) -> MocapSolver {
        MocapSolver {
            filters: vec![OneEuro::new(1.5, 0.05, 1.0); joints * 3],
            last: vec![Vec3::new(0.0, 0.0, 0.0); joints],
            carried: vec![false; joints],
            min_visibility: min_visibility.clamp(0.0, 1.0),
        }
    }

    /// Solve one frame. `real_height` is the subject's height in metres and
    /// `pixel_height` the landmark bounding-box height, which is what sets the
    /// depth for the whole frame.
    pub fn solve_frame(
        &mut self,
        camera: &Camera,
        landmarks: &[Landmark],
        real_height: f64,
        pixel_height: f64,
        dt: f64,
    ) -> Vec<Vec3> {
        let depth = camera.depth_for(real_height, pixel_height);
        let mut out = Vec::with_capacity(landmarks.len());
        for (i, landmark) in landmarks.iter().enumerate() {
            while self.filters.len() < (i + 1) * 3 {
                self.filters.push(OneEuro::new(1.5, 0.05, 1.0));
            }
            if self.last.len() <= i {
                self.last.push(Vec3::new(0.0, 0.0, 0.0));
                self.carried.push(false);
            }
            if landmark.visibility < self.min_visibility {
                self.carried[i] = true;
                out.push(self.last[i]);
                continue;
            }
            self.carried[i] = false;
            let lifted = camera.lift(*landmark, depth);
            let base = i * 3;
            // One filter per axis, so a fast x does not drag the y estimate.
            let fx = self.filters[base].filter(lifted.x, dt);
            let fy = self.filters[base + 1].filter(lifted.y, dt);
            let fz = self.filters[base + 2].filter(lifted.z, dt);
            let filtered = Vec3::new(fx, fy, fz);
            self.last[i] = filtered;
            out.push(filtered);
        }
        out
    }

    /// True when any joint in the last frame was carried over.
    pub fn any_carried(&self) -> bool {
        self.carried.iter().any(|c| *c)
    }
}

/// Re-express a solved chain on target bone lengths. Direction comes from the
/// source; length comes from `target_lengths`, so proportions change but the
/// pose does not. Returns joints root-first.
pub fn retarget(source: &[Vec3], target_lengths: &[f64]) -> Vec<Vec3> {
    if source.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(source.len());
    out.push(Vec3::new(0.0, 0.0, 0.0));
    for (i, length) in target_lengths.iter().enumerate() {
        let Some(next) = source.get(i + 1) else {
            break;
        };
        let dir = next.sub(source[i]);
        let dir = if dir.length() < 1e-9 { Vec3::new(0.0, 1.0, 0.0) } else { dir.normalized() };
        let placed = out[i].add(dir.scale(*length));
        out.push(placed);
    }
    out
}

/// Bone-length normalisation error of a chain against target lengths.
pub fn length_error(chain: &[Vec3], target_lengths: &[f64]) -> f64 {
    chain
        .windows(2)
        .zip(target_lengths)
        .map(|(pair, want)| (pair[0].sub(pair[1]).length() - want).abs())
        .fold(0.0, f64::max)
}

pub struct MocapFeature;

impl Feature for MocapFeature {
    fn key(&self) -> &'static str {
        "studio.p5.mocap"
    }
    fn name(&self) -> &'static str {
        "Mocap from front-camera video"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["Camera::depth_for", "Camera::lift", "MocapSolver::solve_frame", "retarget", "OneEuro::filter"]
    }
    fn run(&self, c: &mut Checks) {
        // Depth from apparent size: doubling the subject halves the depth.
        let camera = Camera::new(1000.0, 640.0, 360.0);
        let near = camera.depth_for(1.8, 600.0);
        let far = camera.depth_for(1.8, 300.0);
        c.close("depth at 600 px", near, 3.0, 1e-9);
        c.close("depth doubles when the subject halves", far, 2.0 * near, 1e-9);
        c.ok("zero pixels gives zero", camera.depth_for(1.8, 0.0) == 0.0);

        // A landmark at the principal point back-projects onto the optical axis.
        let centre = camera.lift(Landmark::new(640.0, 360.0, 1.0), 4.0);
        c.close("centre x is zero", centre.x, 0.0, 1e-9);
        c.close("centre y is zero", centre.y, 0.0, 1e-9);
        c.close("centre z is depth", centre.z, 4.0, 1e-9);

        // Off-centre: 110 px right of centre at 3 m is 0.33 m right.
        let right = camera.lift(Landmark::new(750.0, 360.0, 1.0), 3.0);
        c.close("lateral offset", right.x, 0.33, 1e-9);
        // Image y grows down; world y grows up.
        let down = camera.lift(Landmark::new(640.0, 460.0, 1.0), 3.0);
        c.ok("image down is world down", down.y < 0.0);

        // Solved frames preserve geometry: a 300 px head-to-toe span at a
        // constant depth gives constant world height.
        let mut solver = MocapSolver::new(2, 0.5);
        let head = Landmark::new(640.0, 100.0, 0.99);
        let feet = Landmark::new(640.0, 400.0, 0.99);
        let frame = solver.solve_frame(&camera, &[head, feet], 1.8, 300.0, 1.0 / 30.0);
        c.close("solved world height", (frame[0].y - frame[1].y).abs(), 1.8, 1e-6);
        c.ok("no joints carried on a clean frame", !solver.any_carried());

        // An occluded joint keeps the last confident value.
        let mut occluded = solver.solve_frame(
            &camera,
            &[Landmark::new(640.0, 100.0, 0.99), Landmark::new(640.0, 400.0, 0.05)],
            1.8,
            300.0,
            1.0 / 30.0,
        );
        c.ok("occluded frame flags carry", solver.any_carried());
        c.close("occluded joint holds its height", occluded[1].y, frame[1].y, 1e-9);
        // ...and recovers on the next good frame.
        occluded = solver.solve_frame(&camera, &[head, feet], 1.8, 300.0, 1.0 / 30.0);
        c.ok("recovers confidence", !solver.any_carried());

        // One-euro filter: a constant stays constant, noise is reduced.
        let mut constant = OneEuro::new(1.0, 0.0, 1.0);
        let mut last = 0.0;
        for _ in 0..30 {
            last = constant.filter(5.0, 1.0 / 60.0);
        }
        c.close("constant passes through", last, 5.0, 1e-6);

        let mut noisy = OneEuro::new(1.0, 0.0, 1.0);
        let mut raw_span: f64 = 0.0;
        let mut filtered_span: f64 = 0.0;
        let mut prev_out: Option<f64> = None;
        let mut prev_in: Option<f64> = None;
        for i in 0..200 {
            let x = if i % 2 == 0 { 1.0 } else { -1.0 };
            let out = noisy.filter(x, 1.0 / 60.0);
            if let Some(p) = prev_in {
                raw_span = raw_span.max((x - p).abs());
            }
            if let Some(p) = prev_out {
                filtered_span = filtered_span.max((out - p).abs());
            }
            prev_in = Some(x);
            prev_out = Some(out);
        }
        c.ok("filter reduces jitter", filtered_span < raw_span * 0.5);

        // Retarget puts the pose on the target's bone lengths, keeping direction.
        let source = vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 1.0),
        ];
        let target = retarget(&source, &[0.5, 0.75]);
        c.eq_usize("retarget keeps joint count", target.len(), 3);
        c.close("upper arm hits target length", target[0].sub(target[1]).length(), 0.5, 1e-9);
        c.close("forearm hits target length", target[1].sub(target[2]).length(), 0.75, 1e-9);
        c.ok("retarget keeps the bend", target[2].z > target[1].z);
        c.close("retarget length error", length_error(&target, &[0.5, 0.75]), 0.0, 1e-9);

        // Degenerate source direction falls back to up instead of NaN.
        let degenerate = retarget(&[Vec3::new(1.0, 1.0, 1.0), Vec3::new(1.0, 1.0, 1.0)], &[1.0]);
        c.ok("degenerate direction is finite", degenerate[1].y.is_finite() && degenerate[1].y > 0.0);
        c.ok("empty source retargets to empty", retarget(&[], &[1.0]).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        MocapFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn filter_lags_a_step_but_converges() {
        let mut f = OneEuro::new(2.0, 0.0, 1.0);
        f.filter(0.0, 1.0 / 60.0);
        let first = f.filter(1.0, 1.0 / 60.0);
        assert!(first > 0.0 && first < 1.0, "first response should be partial: {first}");
        let mut v = first;
        for _ in 0..200 {
            v = f.filter(1.0, 1.0 / 60.0);
        }
        assert!((v - 1.0).abs() < 1e-3, "{v}");
    }

    #[test]
    fn solve_frame_is_deterministic() {
        let camera = Camera::new(900.0, 320.0, 240.0);
        let lm = [Landmark::new(300.0, 120.0, 1.0), Landmark::new(340.0, 400.0, 1.0)];
        let mut a = MocapSolver::new(2, 0.5);
        let mut b = MocapSolver::new(2, 0.5);
        for _ in 0..5 {
            assert_eq!(a.solve_frame(&camera, &lm, 1.7, 280.0, 1.0 / 30.0), b.solve_frame(&camera, &lm, 1.7, 280.0, 1.0 / 30.0));
        }
    }

    #[test]
    fn retarget_handles_more_lengths_than_joints() {
        let source = vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 1.0, 0.0)];
        let out = retarget(&source, &[1.0, 2.0, 3.0]);
        assert_eq!(out.len(), 2);
    }
}
