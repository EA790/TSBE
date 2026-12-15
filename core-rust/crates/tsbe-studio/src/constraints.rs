//! constraints — position-based dynamics for joints and springs.
//!
//! Bodies are point masses with an inverse mass. Constraints are solved
//! Gauss-Seidel: each iteration walks the constraint list and moves the two
//! bodies to satisfy it, weighted by inverse mass, so a heavy body moves less
//! than a light one. Velocity is then recovered from the position delta divided
//! by the step, which is the standard PBD loop.
//!
//! Simplified: no rotational inertia, no contact manifold, no sleeping, and no
//! warm starting. Distance, hinge (angle limit), spring and fixed joints are the
//! four shapes the panels expose; everything else is a Designed row. Iteration
//! count is the tunable, and the tests pin down convergence rather than claiming
//! a fixed frame rate.

use tsbe_core::feature::{Checks, Feature};

pub type Vec3 = [f32; 3];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub fn length(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

pub fn normalise(a: Vec3) -> Vec3 {
    let len = length(a);
    if len < 1e-9 {
        [0.0, 1.0, 0.0]
    } else {
        scale(a, 1.0 / len)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub position: Vec3,
    pub previous: Vec3,
    pub velocity: Vec3,
    /// 0 means pinned.
    pub inverse_mass: f32,
}

impl Body {
    pub fn dynamic(position: Vec3, mass: f32) -> Body {
        Body {
            position,
            previous: position,
            velocity: [0.0; 3],
            inverse_mass: if mass > 0.0 { 1.0 / mass } else { 0.0 },
        }
    }

    pub fn pinned(position: Vec3) -> Body {
        Body {
            position,
            previous: position,
            velocity: [0.0; 3],
            inverse_mass: 0.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Joint {
    /// Holds two bodies `rest` apart.
    Distance { a: usize, b: usize, rest: f32 },
    /// Holds an angle between the bone `a -> b` and `a -> c` within limits.
    Hinge { a: usize, b: usize, c: usize, min: f32, max: f32 },
    /// Pull toward `rest` with a stiffness in [0,1].
    Spring { a: usize, b: usize, rest: f32, stiffness: f32 },
    /// Welds `b` to `a` exactly.
    Fixed { a: usize, b: usize },
}

#[derive(Clone, Debug, PartialEq)]
pub struct World {
    pub bodies: Vec<Body>,
    pub joints: Vec<Joint>,
    pub gravity: Vec3,
}

impl World {
    pub fn new() -> World {
        World {
            bodies: Vec::new(),
            joints: Vec::new(),
            gravity: [0.0, -9.81, 0.0],
        }
    }

    pub fn add(&mut self, body: Body) -> usize {
        self.bodies.push(body);
        self.bodies.len() - 1
    }

    /// One step: integrate, solve `iterations` times, recover velocity.
    pub fn step(&mut self, dt: f32, iterations: usize) {
        if dt <= 0.0 {
            return;
        }
        for body in &mut self.bodies {
            if body.inverse_mass == 0.0 {
                continue;
            }
            body.previous = body.position;
            body.velocity = add(body.velocity, scale(self.gravity, dt));
            body.position = add(body.position, scale(body.velocity, dt));
        }
        for _ in 0..iterations.max(1) {
            self.solve();
        }
        for body in &mut self.bodies {
            if body.inverse_mass == 0.0 {
                continue;
            }
            body.velocity = scale(sub(body.position, body.previous), 1.0 / dt);
        }
    }

    fn solve(&mut self) {
        for i in 0..self.joints.len() {
            match self.joints[i].clone() {
                Joint::Distance { a, b, rest } => self.solve_distance(a, b, rest, 1.0),
                Joint::Spring { a, b, rest, stiffness } => {
                    self.solve_distance(a, b, rest, stiffness.clamp(0.0, 1.0))
                }
                Joint::Fixed { a, b } => {
                    // To close the gap, `a` moves along +delta and `b` along
                    // -delta, which is exactly what a rest length of zero means.
                    let delta = sub(self.bodies[b].position, self.bodies[a].position);
                    self.solve_distance_delta(a, b, delta, 1.0);
                }
                Joint::Hinge { a, b, c, min, max } => self.solve_hinge(a, b, c, min, max),
            }
        }
    }

    fn solve_distance(&mut self, a: usize, b: usize, rest: f32, stiffness: f32) {
        let delta = sub(self.bodies[b].position, self.bodies[a].position);
        let len = length(delta);
        if len < 1e-9 {
            return;
        }
        let error = len - rest;
        let correction = scale(delta, error / len * stiffness);
        self.solve_distance_delta(a, b, correction, 1.0);
    }

    /// Move `b` by `-correction` and `a` by `+correction`, split by inverse mass.
    fn solve_distance_delta(&mut self, a: usize, b: usize, correction: Vec3, _unused: f32) {
        let wa = self.bodies[a].inverse_mass;
        let wb = self.bodies[b].inverse_mass;
        let total = wa + wb;
        if total <= 1e-9 {
            return;
        }
        self.bodies[a].position = add(self.bodies[a].position, scale(correction, wa / total));
        self.bodies[b].position = add(self.bodies[b].position, scale(correction, -wb / total));
    }

    fn solve_hinge(&mut self, a: usize, b: usize, c: usize, min: f32, max: f32) {
        let u = normalise(sub(self.bodies[b].position, self.bodies[a].position));
        let v = normalise(sub(self.bodies[c].position, self.bodies[a].position));
        let cos = dot(u, v).clamp(-1.0, 1.0);
        let angle = cos.acos();
        let target = angle.clamp(min, max);
        if (angle - target).abs() < 1e-5 {
            return;
        }
        // Rotate `c` about `a` toward the limit plane by the smallest correction.
        let axis = {
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            normalise(cross)
        };
        let delta = target - angle;
        let r = sub(self.bodies[c].position, self.bodies[a].position);
        // Rodrigues rotation of r about axis by delta.
        let (s, ctheta) = (delta.sin(), delta.cos());
        let k = axis;
        let rotated = add(
            add(scale(r, ctheta), scale([
                k[1] * r[2] - k[2] * r[1],
                k[2] * r[0] - k[0] * r[2],
                k[0] * r[1] - k[1] * r[0],
            ], s)),
            scale(k, dot(k, r) * (1.0 - ctheta)),
        );
        let wc = self.bodies[c].inverse_mass;
        let wa = self.bodies[a].inverse_mass;
        let total = wc + wa;
        if total <= 1e-9 {
            return;
        }
        let new_c = add(self.bodies[a].position, rotated);
        let move_c = scale(sub(new_c, self.bodies[c].position), wc / total);
        self.bodies[c].position = add(self.bodies[c].position, move_c);
        self.bodies[a].position = add(self.bodies[a].position, scale(move_c, -wa / wc.max(1e-9)));
    }

    /// Total kinetic energy, used by tests to prove a spring settles.
    pub fn kinetic_energy(&self) -> f32 {
        self.bodies
            .iter()
            .filter(|b| b.inverse_mass > 0.0)
            .map(|b| 0.5 * dot(b.velocity, b.velocity) / b.inverse_mass)
            .sum()
    }

    /// Sum of absolute constraint errors, the convergence measure.
    pub fn residual(&self) -> f32 {
        let mut total = 0.0;
        for joint in &self.joints {
            if let Joint::Distance { a, b, rest } = joint {
                let len = length(sub(self.bodies[*b].position, self.bodies[*a].position));
                total += (len - rest).abs();
            }
        }
        total
    }
}

pub struct ConstraintsFeature;

impl Feature for ConstraintsFeature {
    fn key(&self) -> &'static str {
        "studio.p2.constraints"
    }
    fn name(&self) -> &'static str {
        "Constraints and joints"
    }
    fn group(&self) -> &'static str {
        "studio"
    }
    fn api(&self) -> &'static [&'static str] {
        &["World::step", "World::residual", "Joint::Distance", "Joint::Hinge"]
    }
    fn run(&self, c: &mut Checks) {
        // A pendulum: pinned anchor, one dynamic bob on a distance joint.
        let mut world = World::new();
        world.gravity = [0.0, -9.81, 0.0];
        let anchor = world.add(Body::pinned([0.0, 10.0, 0.0]));
        let bob = world.add(Body::dynamic([2.0, 10.0, 0.0], 1.0));
        world.joints.push(Joint::Distance { a: anchor, b: bob, rest: 2.0 });
        for _ in 0..240 {
            world.step(1.0 / 120.0, 8);
        }
        let dist = length(sub(world.bodies[bob].position, world.bodies[anchor].position));
        c.close("pendulum keeps length", dist as f64, 2.0, 2e-2);
        c.ok("pendulum swings down", world.bodies[bob].position[1] < 10.0);

        // Gauss-Seidel converges: residual falls with more iterations.
        let make = || {
            let mut w = World::new();
            w.gravity = [0.0; 3];
            let a = w.add(Body::pinned([0.0, 0.0, 0.0]));
            let b = w.add(Body::dynamic([3.0, 0.0, 0.0], 1.0));
            let cc = w.add(Body::dynamic([6.0, 0.0, 0.0], 1.0));
            w.joints.push(Joint::Distance { a, b, rest: 2.0 });
            w.joints.push(Joint::Distance { a: b, b: cc, rest: 2.0 });
            w
        };
        let mut coarse = make();
        coarse.step(1.0 / 60.0, 2);
        let mut fine = make();
        fine.step(1.0 / 60.0, 40);
        c.ok("more iterations reduce error", fine.residual() < coarse.residual() + 1e-4);
        c.close("chain reaches rest", fine.residual() as f64, 0.0, 1e-2);

        // Heavier body moves less (mass ratio).
        let mut ratio = World::new();
        ratio.gravity = [0.0; 3];
        let light = ratio.add(Body::dynamic([0.0, 0.0, 0.0], 1.0));
        let heavy = ratio.add(Body::dynamic([4.0, 0.0, 0.0], 4.0));
        ratio.joints.push(Joint::Distance { a: light, b: heavy, rest: 2.0 });
        let before_light = ratio.bodies[light].position[0];
        let before_heavy = ratio.bodies[heavy].position[0];
        ratio.solve();
        let light_moved = (ratio.bodies[light].position[0] - before_light).abs();
        let heavy_moved = (ratio.bodies[heavy].position[0] - before_heavy).abs();
        c.ok("heavier moves less", heavy_moved < light_moved);
        c.close("mass ratio is 4:1", (light_moved / heavy_moved.max(1e-6)) as f64, 4.0, 0.2);

        // Hinge clamps an angle beyond its limit.
        let mut hinge = World::new();
        hinge.gravity = [0.0; 3];
        let h0 = hinge.add(Body::pinned([0.0, 0.0, 0.0]));
        let h1 = hinge.add(Body::pinned([0.0, 1.0, 0.0]));
        let h2 = hinge.add(Body::dynamic([0.0, 0.0, 1.0], 1.0));
        hinge.joints.push(Joint::Hinge {
            a: h0,
            b: h1,
            c: h2,
            min: 0.5,
            max: 1.0,
        });
        let angle_before = dot(
            normalise(sub(hinge.bodies[h1].position, hinge.bodies[h0].position)),
            normalise(sub(hinge.bodies[h2].position, hinge.bodies[h0].position)),
        )
        .acos();
        c.close("hinge starts out of range", angle_before as f64, std::f64::consts::FRAC_PI_2, 0.1);
        for _ in 0..20 {
            hinge.solve();
        }
        let angle_after = dot(
            normalise(sub(hinge.bodies[h1].position, hinge.bodies[h0].position)),
            normalise(sub(hinge.bodies[h2].position, hinge.bodies[h0].position)),
        )
        .acos();
        c.ok("hinge clamps into range", (0.45..=1.05).contains(&angle_after));

        // Spring settles at its rest length and loses energy.
        let mut spring = World::new();
        spring.gravity = [0.0; 3];
        let s0 = spring.add(Body::pinned([0.0, 0.0, 0.0]));
        let s1 = spring.add(Body::dynamic([5.0, 0.0, 0.0], 1.0));
        spring.joints.push(Joint::Spring { a: s0, b: s1, rest: 2.0, stiffness: 0.3 });
        let start_energy = length(sub(spring.bodies[s1].position, spring.bodies[s0].position));
        for _ in 0..400 {
            spring.step(1.0 / 60.0, 4);
        }
        let settled = length(sub(spring.bodies[s1].position, spring.bodies[s0].position));
        c.ok("spring shortens toward rest", settled < start_energy);
        c.close("spring reaches rest", settled as f64, 2.0, 0.1);
        c.ok("spring loses energy", spring.kinetic_energy() < 1.0);

        // Fixed joint welds exactly.
        let mut welded = World::new();
        welded.gravity = [0.0; 3];
        let w0 = welded.add(Body::dynamic([0.0, 0.0, 0.0], 1.0));
        let w1 = welded.add(Body::dynamic([0.5, 0.2, 0.0], 1.0));
        welded.joints.push(Joint::Fixed { a: w0, b: w1 });
        for _ in 0..10 {
            welded.solve();
        }
        c.close("fixed welds", length(sub(welded.bodies[w1].position, welded.bodies[w0].position)) as f64, 0.0, 1e-3);

        // A pinned body never moves under gravity.
        let mut pinned = World::new();
        let p = pinned.add(Body::pinned([1.0, 2.0, 3.0]));
        for _ in 0..60 {
            pinned.step(1.0 / 60.0, 4);
        }
        c.ok("pinned stays put", pinned.bodies[p].position == [1.0, 2.0, 3.0]);

        // Zero or negative dt is a no-op.
        let mut idle = World::new();
        let i = idle.add(Body::dynamic([0.0, 1.0, 0.0], 1.0));
        idle.step(0.0, 4);
        c.ok("zero dt is a no-op", idle.bodies[i].position == [0.0, 1.0, 0.0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        ConstraintsFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }

    #[test]
    fn free_body_falls_under_gravity() {
        let mut world = World::new();
        let b = world.add(Body::dynamic([0.0, 10.0, 0.0], 1.0));
        world.step(1.0, 1);
        // v = g*t = -9.81, so y = 10 - 9.81.
        assert!((world.bodies[b].velocity[1] + 9.81).abs() < 1e-3);
        assert!((world.bodies[b].position[1] - 0.19).abs() < 1e-2);
    }

    #[test]
    fn two_pinned_bodies_do_not_move() {
        let mut world = World::new();
        let a = world.add(Body::pinned([0.0, 0.0, 0.0]));
        let b = world.add(Body::pinned([5.0, 0.0, 0.0]));
        world.joints.push(Joint::Distance { a, b, rest: 1.0 });
        let before = world.bodies.clone();
        world.step(1.0 / 60.0, 8);
        assert_eq!(world.bodies, before);
    }

    #[test]
    fn distance_constraint_is_symmetric() {
        let mut world = World::new();
        world.gravity = [0.0; 3];
        let a = world.add(Body::dynamic([0.0, 0.0, 0.0], 1.0));
        let b = world.add(Body::dynamic([4.0, 0.0, 0.0], 1.0));
        world.joints.push(Joint::Distance { a, b, rest: 2.0 });
        world.solve();
        // Equal masses: each moves 1.0 toward the other.
        assert!((world.bodies[a].position[0] - 1.0).abs() < 1e-4);
        assert!((world.bodies[b].position[0] - 3.0).abs() < 1e-4);
    }
}
