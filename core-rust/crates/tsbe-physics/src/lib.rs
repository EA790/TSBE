//! Rapier-backed rigid body world.
//!
//! The deterministic grid maths that used to live in `tsbe-core` is gone: this
//! crate is the physics engine the game rules call. Rapier gives us proper
//! constraint solving, a BVH broadphase, sleeping islands and ray casts, which a
//! hand-rolled sphere-vs-box loop cannot.
//!
//! Two things matter for a game core:
//!
//! * **A fixed timestep.** Rapier integrates whatever `dt` you set, so a frame
//!   hitch would change the simulation. `World::advance` takes a variable frame
//!   time and feeds the solver whole fixed substeps, carrying the remainder.
//! * **Reproducibility.** Rapier is deterministic for a fixed build, fixed step
//!   order and fixed input. `digest` hashes the state at 1e-4 so a replay can be
//!   compared without depending on exact float bits.

use rapier3d::prelude::*;
use tsbe_core::feature::{Checks, Feature};

/// The physics step. 120 Hz keeps fast projectiles from tunnelling a thin wall
/// without needing CCD on every body.
pub const FIXED_DT: f32 = 1.0 / 120.0;

/// A handle into the world's body list, stable for the lifetime of the world.
pub type BodyId = usize;

pub struct World {
    inner: PhysicsWorld,
    bodies: Vec<RigidBodyHandle>,
    accumulator: f32,
    steps: u64,
    /// Optional ground plane height, used to rebuild it when the world is reset.
    ground: Option<RigidBodyHandle>,
}

impl Default for World {
    fn default() -> Self {
        World::new()
    }
}

impl World {
    pub fn new() -> World {
        let mut inner = PhysicsWorld::default();
        inner.integration_parameters.dt = FIXED_DT;
        World {
            inner,
            bodies: Vec::new(),
            accumulator: 0.0,
            steps: 0,
            ground: None,
        }
    }

    /// A static cuboid whose top face sits at `y`.
    pub fn add_ground(&mut self, y: f64, half_extent: f64) -> BodyId {
        let half = half_extent.max(1.0) as f32;
        let (handle, _) = self.inner.insert(
            RigidBodyBuilder::fixed().translation(Vec3::new(0.0, (y as f32) - 0.5, 0.0)),
            ColliderBuilder::cuboid(half, 0.5, half).friction(0.8),
        );
        self.ground = Some(handle);
        self.bodies.push(handle);
        self.bodies.len() - 1
    }

    pub fn add_sphere(&mut self, position: [f64; 3], radius: f64, mass: f64) -> BodyId {
        let (handle, _) = self.inner.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vec3::new(position[0] as f32,
                    position[1] as f32,
                    position[2] as f32,
                ))
                .additional_mass(mass.max(0.0) as f32),
            ColliderBuilder::ball(radius.max(0.001) as f32)
                .restitution(0.3)
                .friction(0.6),
        );
        self.bodies.push(handle);
        self.bodies.len() - 1
    }

    pub fn add_box(&mut self, position: [f64; 3], half: [f64; 3], mass: f64) -> BodyId {
        let (handle, _) = self.inner.insert(
            RigidBodyBuilder::dynamic()
                .translation(Vec3::new(position[0] as f32,
                    position[1] as f32,
                    position[2] as f32,
                ))
                .additional_mass(mass.max(0.0) as f32),
            ColliderBuilder::cuboid(half[0] as f32, half[1] as f32, half[2] as f32)
                .restitution(0.1)
                .friction(0.8),
        );
        self.bodies.push(handle);
        self.bodies.len() - 1
    }

    /// A non-moving collider, for walls and props.
    pub fn add_static_box(&mut self, position: [f64; 3], half: [f64; 3]) -> BodyId {
        let (handle, _) = self.inner.insert(
            RigidBodyBuilder::fixed().translation(Vec3::new(position[0] as f32,
                position[1] as f32,
                position[2] as f32,
            )),
            ColliderBuilder::cuboid(half[0] as f32, half[1] as f32, half[2] as f32),
        );
        self.bodies.push(handle);
        self.bodies.len() - 1
    }

    pub fn set_velocity(&mut self, id: BodyId, velocity: [f64; 3]) {
        if let Some(body) = self.inner.bodies.get_mut(self.bodies[id]) {
            body.set_linvel(
                Vec3::new(velocity[0] as f32,
                    velocity[1] as f32,
                    velocity[2] as f32,
                ),
                true,
            );
        }
    }

    pub fn position(&self, id: BodyId) -> [f64; 3] {
        let t = self.inner.bodies[self.bodies[id]].translation();
        [t.x as f64, t.y as f64, t.z as f64]
    }

    pub fn velocity(&self, id: BodyId) -> [f64; 3] {
        let v = self.inner.bodies[self.bodies[id]].linvel();
        [v.x as f64, v.y as f64, v.z as f64]
    }

    pub fn is_sleeping(&self, id: BodyId) -> bool {
        self.inner.bodies[self.bodies[id]].is_sleeping()
    }

    pub fn steps(&self) -> u64 {
        self.steps
    }

    pub fn len(&self) -> usize {
        self.bodies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bodies.is_empty()
    }

    /// One fixed substep, whatever the caller asked for.
    pub fn step(&mut self) {
        self.inner.integration_parameters.dt = FIXED_DT;
        self.inner.step();
        self.steps += 1;
    }

    /// Advances by a frame's worth of time in whole fixed substeps. A huge frame
    /// time is clamped rather than spiralling into hundreds of substeps.
    pub fn advance(&mut self, frame_dt: f64) {
        if !(frame_dt > 0.0) || !frame_dt.is_finite() {
            return;
        }
        self.accumulator += frame_dt as f32;
        let mut ran = 0;
        while self.accumulator >= FIXED_DT && ran < 8 {
            self.step();
            self.accumulator -= FIXED_DT;
            ran += 1;
        }
        if ran == 8 {
            self.accumulator = 0.0;
        }
    }

    /// A ray against every collider. Returns the hit point and the distance.
    pub fn raycast(&self, origin: [f64; 3], direction: [f64; 3], max_distance: f64) -> Option<([f64; 3], f64)> {
        let dir = Vec3::new(direction[0] as f32,
            direction[1] as f32,
            direction[2] as f32,
        );
        if dir.length_squared() < f32::EPSILON {
            return None;
        }
        let ray = Ray::new(
            Vec3::new(origin[0] as f32, origin[1] as f32, origin[2] as f32),
            dir.normalize(),
        );
        self.inner
            .cast_ray(&ray, max_distance as f32, true, QueryFilter::default())
            .map(|(_, toi)| {
                let unit = dir.normalize();
                (
                    [
                        origin[0] + (unit.x as f64) * (toi as f64),
                        origin[1] + (unit.y as f64) * (toi as f64),
                        origin[2] + (unit.z as f64) * (toi as f64),
                    ],
                    toi as f64,
                )
            })
    }

    /// Quantised state hash. Two worlds built the same way must agree.
    pub fn digest(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for handle in &self.bodies {
            let body = &self.inner.bodies[*handle];
            let p = body.translation();
            let v = body.linvel();
            for value in [p.x, p.y, p.z, v.x, v.y, v.z] {
                let quantised = (value * 10_000.0).round() as i64;
                for byte in quantised.to_le_bytes() {
                    hash ^= u64::from(byte);
                    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
        }
        hash
    }
}

pub struct PhysicsFeature;

impl Feature for PhysicsFeature {
    fn key(&self) -> &'static str {
        "physics"
    }

    fn name(&self) -> &'static str {
        "Physics"
    }

    fn run(&self, c: &mut Checks) {
        // 1-3. A dropped ball comes to rest exactly on its radius.
        let mut world = World::new();
        world.add_ground(0.0, 20.0);
        let ball = world.add_sphere([0.0, 4.0, 0.0], 0.5, 1.0);
        for _ in 0..600 {
            world.step();
        }
        c.close("a dropped sphere settles at its radius", world.position(ball)[1], 0.5, 0.02);
        c.close("a settled sphere has no vertical speed", world.velocity(ball)[1], 0.0, 0.05);
        c.ok("rapier puts the resting sphere to sleep", world.is_sleeping(ball));

        // 4-5. Boxes rest on their half-height, not on the ground plane.
        let mut boxed = World::new();
        boxed.add_ground(0.0, 20.0);
        let cube = boxed.add_box([0.0, 3.0, 0.0], [0.5, 0.5, 0.5], 1.0);
        for _ in 0..600 {
            boxed.step();
        }
        c.close("a box rests at its half height", boxed.position(cube)[1], 0.5, 0.02);

        // 6-8. Ray casts hit what is in front and miss what is not.
        let mut rays = World::new();
        rays.add_ground(0.0, 20.0);
        let target = rays.add_sphere([0.0, 1.0, 0.0], 0.5, 1.0);
        for _ in 0..240 {
            rays.step();
        }
        let top = rays.position(target)[1] + 0.5;
        let hit = rays.raycast([0.0, 6.0, 0.0], [0.0, -1.0, 0.0], 100.0);
        c.ok("a ray from above hits the sphere", hit.is_some());
        if let Some((point, distance)) = hit {
            c.close("the hit lands on the sphere's crown", point[1], top, 0.05);
            c.close("the hit distance matches the height", distance, 6.0 - top, 0.05);
        }
        c.ok("a ray aimed away misses", rays.raycast([0.0, 6.0, 0.0], [0.0, 1.0, 0.0], 100.0).is_none());
        c.ok("a zero-length direction is rejected", rays.raycast([0.0, 6.0, 0.0], [0.0, 0.0, 0.0], 100.0).is_none());

        // 9. A wall stops a horizontal ray.
        let mut walled = World::new();
        walled.add_ground(0.0, 20.0);
        walled.add_static_box([0.0, 1.0, -5.0], [3.0, 2.0, 0.2]);
        // Rapier builds its query pipeline during a step; query after one.
        walled.step();
        c.ok("a wall blocks a horizontal ray", walled.raycast([0.0, 1.0, 0.0], [0.0, 0.0, -1.0], 100.0).is_some());

        // 10. Head-on collision preserves momentum on the free axis.
        let mut pair = World::new();
        let left = pair.add_sphere([-2.0, 1.0, 0.0], 0.5, 1.0);
        let right = pair.add_sphere([2.0, 1.0, 0.0], 0.5, 1.0);
        pair.set_velocity(left, [3.0, 0.0, 0.0]);
        pair.set_velocity(right, [-3.0, 0.0, 0.0]);
        for _ in 0..240 {
            pair.step();
        }
        let total = pair.velocity(left)[0] + pair.velocity(right)[0];
        c.close("momentum is conserved head-on", total, 0.0, 0.2);
        c.ok("the spheres bounce apart", pair.position(left)[0] < pair.position(right)[0]);

        // 11. A stack stays standing instead of sinking into itself.
        let mut stack = World::new();
        stack.add_ground(0.0, 20.0);
        for level in 0..3 {
            stack.add_box([0.0, 0.55 + level as f64, 0.0], [0.5, 0.5, 0.5], 1.0);
        }
        for _ in 0..480 {
            stack.step();
        }
        let top = stack.position(2)[1];
        c.ok("a three-box stack does not sink through the floor", top > 1.4);

        // 12-13. Determinism and input validation.
        let build = || {
            let mut w = World::new();
            w.add_ground(0.0, 20.0);
            w.add_sphere([0.3, 3.0, -0.2], 0.5, 1.0);
            w.add_box([0.0, 2.0, 0.5], [0.4, 0.4, 0.4], 2.0);
            for _ in 0..240 {
                w.step();
            }
            (w.digest(), w.steps())
        };
        let (first, steps) = build();
        let (second, _) = build();
        c.eq_str("two identical worlds digest the same", &format!("{first:016x}"), &format!("{second:016x}"));
        c.ok("a fixed step count advances deterministically", steps >= 100);

        let mut clocked = World::new();
        clocked.add_ground(0.0, 20.0);
        clocked.advance(-1.0);
        clocked.advance(f64::NAN);
        c.eq_usize("an invalid frame time is ignored", clocked.steps() as usize, 0);
        clocked.advance(1.0 / 30.0);
        c.ok("a frame advances whole fixed substeps", clocked.steps() >= 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ball_rests_on_the_ground() {
        let mut world = World::new();
        world.add_ground(0.0, 20.0);
        let ball = world.add_sphere([0.0, 5.0, 0.0], 1.0, 1.0);
        for _ in 0..900 {
            world.step();
        }
        assert!((world.position(ball)[1] - 1.0).abs() < 0.02);
    }

    #[test]
    fn a_static_body_does_not_fall() {
        let mut world = World::new();
        let wall = world.add_static_box([0.0, 3.0, 0.0], [1.0, 1.0, 1.0]);
        for _ in 0..120 {
            world.step();
        }
        assert!((world.position(wall)[1] - 3.0).abs() < 1e-6);
    }

    #[test]
    fn advance_carries_the_remainder() {
        let mut world = World::new();
        world.advance(0.001);
        assert_eq!(world.steps(), 0);
        world.advance(0.001);
        assert_eq!(world.steps(), 0);
        world.advance(0.01);
        assert!(world.steps() >= 1);
    }
}
