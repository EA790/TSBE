//! 3D particles, ported from `games/three/particles3d.ts`.
//!
//! A fixed pool in world space. Emission accumulates fractionally, particles
//! integrate gravity and drag, and billboards are sorted back-to-front from the
//! camera. Screen size is derived from distance and field of view, so a spark
//! looks the same size at any resolution.

use crate::rng::Rng;
use tsbe_core::clamp01;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;
use tsbe_core::lerp;

#[derive(Clone, Copy, Debug, Default)]
pub struct Particle3D {
    pub alive: bool,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub vx: f64,
    pub vy: f64,
    pub vz: f64,
    pub age: f64,
    pub life: f64,
    pub size: f64,
    /// 0..1 colour ramp position.
    pub tint: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Emitter3DConfig {
    pub origin: Vec3,
    pub rate: f64,
    pub life: f64,
    pub speed: f64,
    /// Cone half-angle in radians; PI spreads in every direction.
    pub spread: f64,
    pub gravity: Vec3,
    pub drag: f64,
    pub size: f64,
    pub capacity: usize,
    /// Unit direction the cone points along.
    pub direction: Option<Vec3>,
}

impl Default for Emitter3DConfig {
    fn default() -> Self {
        Emitter3DConfig {
            origin: Vec3::ZERO,
            rate: 40.0,
            life: 1.2,
            speed: 4.0,
            spread: std::f64::consts::PI,
            gravity: Vec3::new(0.0, -9.8, 0.0),
            drag: 0.98,
            size: 0.2,
            capacity: 256,
            direction: None,
        }
    }
}

pub struct ParticleSystem3D {
    pub pool: Vec<Particle3D>,
    pub config: Emitter3DConfig,
    rng: Rng,
    carry: f64,
    spawned: usize,
}

impl ParticleSystem3D {
    pub fn new(rng: Rng, config: Emitter3DConfig) -> Self {
        let pool = vec![Particle3D::default(); config.capacity];
        ParticleSystem3D { pool, config, rng, carry: 0.0, spawned: 0 }
    }

    pub fn alive(&self) -> usize {
        self.pool.iter().filter(|p| p.alive).count()
    }

    fn direction(&mut self) -> Vec3 {
        // Uniform on the sphere, then narrowed toward the cone axis.
        let u = self.rng.float() * 2.0 - 1.0;
        let theta = self.rng.float() * std::f64::consts::PI * 2.0;
        let r = (1.0 - u * u).max(0.0).sqrt();
        let unit = Vec3::new(r * theta.cos(), u, r * theta.sin());
        let axis = match self.config.direction {
            None => return unit,
            Some(axis) => axis,
        };
        let len = (axis.x * axis.x + axis.y * axis.y + axis.z * axis.z).sqrt();
        let len = if len == 0.0 { 1.0 } else { len };
        let a = Vec3::new(axis.x / len, axis.y / len, axis.z / len);
        let cos_limit = self.config.spread.min(std::f64::consts::PI).cos();
        if unit.x * a.x + unit.y * a.y + unit.z * a.z >= cos_limit {
            return unit;
        }
        // Outside the cone: fall back to the axis with a small seeded offset.
        Vec3::new(a.x + unit.x * 0.25, a.y + unit.y * 0.25, a.z + unit.z * 0.25)
    }

    pub fn spawn(&mut self) -> Option<usize> {
        let slot = self.pool.iter().position(|p| !p.alive)?;
        let dir = self.direction();
        let speed = self.config.speed * (0.6 + self.rng.float() * 0.8);
        let p = &mut self.pool[slot];
        p.alive = true;
        p.x = self.config.origin.x;
        p.y = self.config.origin.y;
        p.z = self.config.origin.z;
        p.vx = dir.x * speed;
        p.vy = dir.y * speed;
        p.vz = dir.z * speed;
        p.age = 0.0;
        p.life = self.config.life * (0.75 + self.rng.float() * 0.5);
        p.size = self.config.size * (0.7 + self.rng.float() * 0.6);
        p.tint = self.rng.float();
        self.spawned += 1;
        Some(slot)
    }

    pub fn emit(&mut self, count: usize) -> usize {
        let mut made = 0;
        for _ in 0..count {
            if self.spawn().is_some() {
                made += 1;
            }
        }
        made
    }

    pub fn update(&mut self, dt: f64) {
        self.carry += self.config.rate * dt;
        let whole = self.carry.floor() as usize;
        self.carry -= whole as f64;
        self.emit(whole);

        let drag = self.config.drag.powf(dt * 60.0);
        for p in self.pool.iter_mut() {
            if !p.alive {
                continue;
            }
            p.age += dt;
            if p.age >= p.life {
                p.alive = false;
                continue;
            }
            p.vx = (p.vx + self.config.gravity.x * dt) * drag;
            p.vy = (p.vy + self.config.gravity.y * dt) * drag;
            p.vz = (p.vz + self.config.gravity.z * dt) * drag;
            p.x += p.vx * dt;
            p.y += p.vy * dt;
            p.z += p.vz * dt;
        }
    }

    /// Alpha and scale over life, same easing as the 2D system.
    pub fn shade(&self, p: &Particle3D) -> (f64, f64) {
        let t = clamp01(p.age / p.life);
        (1.0 - t * t, lerp(1.0, 0.35, t))
    }

    /// World-space size projected to pixels.
    pub fn screen_size(&self, p: &Particle3D, camera: Vec3, pixels_per_unit_at_one: f64) -> f64 {
        let dx = p.x - camera.x;
        let dy = p.y - camera.y;
        let dz = p.z - camera.z;
        let d = (dx * dx + dy * dy + dz * dz).sqrt().max(0.1);
        (p.size * pixels_per_unit_at_one) / d
    }

    /// Alive particles, furthest from the camera first.
    pub fn sorted(&self, camera: Vec3) -> Vec<usize> {
        let mut alive: Vec<usize> = self
            .pool
            .iter()
            .enumerate()
            .filter(|(_, p)| p.alive)
            .map(|(i, _)| i)
            .collect();
        alive.sort_by(|a, b| {
            let pa = &self.pool[*a];
            let pb = &self.pool[*b];
            let da = ((pb.x - camera.x).powi(2) + (pb.y - camera.y).powi(2) + (pb.z - camera.z).powi(2)).sqrt();
            let db = ((pa.x - camera.x).powi(2) + (pa.y - camera.y).powi(2) + (pa.z - camera.z).powi(2)).sqrt();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        });
        alive
    }

    pub fn stats(&self) -> (usize, usize, usize) {
        (self.spawned, self.alive(), self.config.capacity)
    }
}

fn config(overrides: impl FnOnce(&mut Emitter3DConfig)) -> Emitter3DConfig {
    let mut cfg = Emitter3DConfig::default();
    overrides(&mut cfg);
    cfg
}

pub struct Particles3dFeature;

impl Feature for Particles3dFeature {
    fn key(&self) -> &'static str {
        "particles3d"
    }
    fn name(&self) -> &'static str {
        "3D particles"
    }
    fn id(&self) -> u32 {
        53
    }
    fn group(&self) -> &'static str {
        "3d"
    }
    fn api(&self) -> &'static [&'static str] {
        &["ParticleSystem3D.update", "spawn", "emit", "shade", "sorted", "screenSize"]
    }

    fn run(&self, c: &mut Checks) {
        let mut ps = ParticleSystem3D::new(
            Rng::new(21),
            config(|cfg| {
                cfg.rate = 30.0;
                cfg.life = 2.0;
                cfg.capacity = 64;
            }),
        );
        ps.update(1.0 / 60.0);
        c.eq_usize("fractional emission waits", ps.alive(), 0);
        ps.update(1.0 / 60.0);
        c.eq_usize("two frames at 30/s emit one particle", ps.alive(), 1);

        let index = ps.pool.iter().position(|x| x.alive).unwrap();
        let vy0 = ps.pool[index].vy;
        ps.update(0.1);
        c.ok("gravity pulls the particle down", ps.pool[index].vy < vy0);
        c.ok("age advances", ps.pool[index].age > 0.0);

        // Expiry returns slots to the pool.
        let mut short = ParticleSystem3D::new(
            Rng::new(4),
            config(|cfg| {
                cfg.rate = 500.0;
                cfg.life = 0.1;
                cfg.capacity = 16;
            }),
        );
        short.update(0.05);
        c.ok("particles spawn", short.alive() > 0);
        c.ok("capacity caps a burst", short.alive() <= 16);
        short.update(0.15);
        c.eq_usize("expired particles are recycled", short.alive(), 0);

        // Determinism.
        let mut a = ParticleSystem3D::new(
            Rng::new(9),
            config(|cfg| {
                cfg.rate = 20.0;
                cfg.capacity = 8;
            }),
        );
        let mut b = ParticleSystem3D::new(
            Rng::new(9),
            config(|cfg| {
                cfg.rate = 20.0;
                cfg.capacity = 8;
            }),
        );
        a.update(0.4);
        b.update(0.4);
        let positions = |sys: &ParticleSystem3D| {
            sys.pool
                .iter()
                .filter(|x| x.alive)
                .map(|x| format!("{:.3},{:.3},{:.3}", x.x, x.y, x.z))
                .collect::<Vec<_>>()
                .join(";")
        };
        c.eq_str("same seed produces the same particles", &positions(&a), &positions(&b));

        // Alpha fades with age.
        let mut fade = ParticleSystem3D::new(
            Rng::new(1),
            config(|cfg| {
                cfg.rate = 0.0;
                cfg.life = 1.0;
                cfg.capacity = 2;
            }),
        );
        let q = fade.spawn().unwrap();
        c.close("fresh particle is opaque", fade.shade(&fade.pool[q]).0, 1.0, 1e-9);
        fade.pool[q].age = 0.5;
        let mid = fade.shade(&fade.pool[q]).0;
        c.ok("particle fades", mid < 1.0 && mid > 0.0);
        fade.pool[q].age = fade.pool[q].life;
        c.close("dead particle is transparent", fade.shade(&fade.pool[q]).0, 0.0, 1e-9);

        // Depth sorting and perspective size.
        let mut depth = ParticleSystem3D::new(
            Rng::new(2),
            config(|cfg| {
                cfg.rate = 0.0;
                cfg.capacity = 4;
            }),
        );
        let near_p = depth.spawn().unwrap();
        depth.pool[near_p].z = -1.0;
        let far_p = depth.spawn().unwrap();
        depth.pool[far_p].z = -20.0;
        let order = depth.sorted(Vec3::ZERO);
        c.ok(
            "far particles draw first",
            order[0] == far_p && order[1] == near_p,
        );
        c.ok(
            "nearer particles look larger",
            depth.screen_size(&depth.pool[near_p], Vec3::ZERO, 500.0)
                > depth.screen_size(&depth.pool[far_p], Vec3::ZERO, 500.0),
        );

        // A cone keeps emission on one side.
        let mut jet = ParticleSystem3D::new(
            Rng::new(7),
            config(|cfg| {
                cfg.rate = 0.0;
                cfg.capacity = 64;
                cfg.direction = Some(Vec3::new(0.0, 1.0, 0.0));
                cfg.spread = 0.3;
                cfg.speed = 10.0;
            }),
        );
        let mut upwards = 0;
        for _ in 0..20 {
            let slot = jet.spawn().unwrap();
            if jet.pool[slot].vy > 0.0 {
                upwards += 1;
            }
        }
        c.ok("a narrow cone emits along its axis", upwards >= 16);

        c.eq_usize("stats report capacity", fade.stats().2, 2);
        let mut full = ParticleSystem3D::new(
            Rng::new(3),
            config(|cfg| {
                cfg.rate = 0.0;
                cfg.capacity = 1;
            }),
        );
        full.spawn();
        c.ok("a full pool returns null", full.spawn().is_none());
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = tsbe_core::run_feature(&super::Particles3dFeature);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 10);
    }
}
