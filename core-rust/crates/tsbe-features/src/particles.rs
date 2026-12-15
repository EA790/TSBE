//! Particle system, ported from `games/render/particles2d.ts`.
//!
//! A fixed pool with deterministic emission. The emitter accumulates fractional
//! spawns, so rate 45/s at 60 fps produces 0.75 particles per frame rather than
//! dropping them. Particles integrate position, drag and gravity.

use crate::rng::Rng;
use tsbe_core::feature::{Checks, Feature};
use tsbe_core::{clamp01, lerp};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Particle {
    pub alive: bool,
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub age: f64,
    pub life: f64,
    pub size: f64,
    /// 0..1 blend used for colour ramps.
    pub tint: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct EmitterConfig {
    pub x: f64,
    pub y: f64,
    pub rate: f64,
    pub life: f64,
    pub speed: f64,
    pub spread: f64,
    pub gravity: f64,
    pub drag: f64,
    pub size: f64,
    pub capacity: usize,
}

impl Default for EmitterConfig {
    fn default() -> Self {
        EmitterConfig {
            x: 0.0,
            y: 0.0,
            rate: 30.0,
            life: 1.0,
            speed: 60.0,
            spread: std::f64::consts::TAU,
            gravity: 200.0,
            drag: 0.98,
            size: 3.0,
            capacity: 200,
        }
    }
}

pub struct ParticleSystem {
    pub pool: Vec<Particle>,
    pub config: EmitterConfig,
    carry: f64,
    spawned: u64,
    rng: Rng,
}

impl ParticleSystem {
    pub fn new(rng: Rng, capacity: usize) -> Self {
        Self::with_config(rng, EmitterConfig { capacity, ..EmitterConfig::default() })
    }

    pub fn with_config(rng: Rng, config: EmitterConfig) -> Self {
        ParticleSystem {
            pool: vec![Particle::default(); config.capacity],
            config,
            carry: 0.0,
            spawned: 0,
            rng,
        }
    }

    pub fn alive(&self) -> usize {
        self.pool.iter().filter(|particle| particle.alive).count()
    }

    pub fn spawn(&mut self) -> Option<usize> {
        let slot = self.pool.iter().position(|particle| !particle.alive)?;
        let config = self.config;
        let angle = self.rng.float() * config.spread - config.spread / 2.0
            - std::f64::consts::FRAC_PI_2;
        let speed = config.speed * (0.6 + self.rng.float() * 0.8);
        let life = config.life * (0.75 + self.rng.float() * 0.5);
        let size = config.size * (0.7 + self.rng.float() * 0.6);
        let tint = self.rng.float();
        let particle = &mut self.pool[slot];
        *particle = Particle {
            alive: true,
            x: config.x,
            y: config.y,
            vx: angle.cos() * speed,
            vy: angle.sin() * speed,
            age: 0.0,
            life,
            size,
            tint,
        };
        self.spawned += 1;
        Some(slot)
    }

    pub fn emit(&mut self, amount: usize) -> usize {
        let mut made = 0;
        for _ in 0..amount {
            if self.spawn().is_some() {
                made += 1;
            }
        }
        made
    }

    pub fn update(&mut self, dt: f64) {
        let config = self.config;
        self.carry += config.rate * dt;
        let whole = self.carry.floor() as usize;
        self.carry -= whole as f64;
        self.emit(whole);

        let drag = config.drag.powf(dt * 60.0);
        for particle in &mut self.pool {
            if !particle.alive {
                continue;
            }
            particle.age += dt;
            if particle.age >= particle.life {
                particle.alive = false;
                continue;
            }
            particle.vy += config.gravity * dt;
            particle.vx *= drag;
            particle.vy *= drag;
            particle.x += particle.vx * dt;
            particle.y += particle.vy * dt;
        }
    }

    /// Alpha and scale for drawing, both easing out over the particle's life.
    pub fn shade(&self, index: usize) -> (f64, f64) {
        let particle = self.pool[index];
        let t = clamp01(particle.age / particle.life);
        (1.0 - t * t, lerp(1.0, 0.35, t))
    }

    pub fn stats(&self) -> (u64, usize, usize) {
        (self.spawned, self.alive(), self.config.capacity)
    }
}

pub struct ParticlesFeature;

impl Feature for ParticlesFeature {
    fn key(&self) -> &'static str {
        "particles"
    }

    fn name(&self) -> &'static str {
        "Particle system"
    }

    fn id(&self) -> u32 {
        8
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &["ParticleSystem.update", "emit", "spawn", "shade", "stats"]
    }

    fn run(&self, c: &mut Checks) {
        let mut ps = ParticleSystem::with_config(
            Rng::new(3),
            EmitterConfig {
                rate: 45.0,
                life: 0.5,
                capacity: 40,
                ..EmitterConfig::default()
            },
        );
        ps.update(1.0 / 60.0);
        c.eq_usize("fractional emission waits", ps.alive(), 0);

        ps.update(1.0 / 60.0);
        c.eq_usize("two frames at 45/s emit one particle", ps.alive(), 1);
        c.eq_usize("spawn counter tracks emission", ps.stats().0 as usize, 1);

        ps.update(0.3);
        c.ok("rate scales with frame time", ps.alive() > 5);
        c.ok("pool capacity is respected", ps.alive() <= 40);

        let mut short = ParticleSystem::with_config(
            Rng::new(4),
            EmitterConfig {
                rate: 1000.0,
                life: 0.1,
                capacity: 20,
                ..EmitterConfig::default()
            },
        );
        short.update(0.05);
        c.ok("particles spawn", short.alive() > 0);
        c.ok("pool limits a burst", short.alive() <= 20);
        short.update(0.1);
        c.eq_usize("expired particles return to the pool", short.alive(), 0);

        let mut a = ParticleSystem::with_config(
            Rng::new(8),
            EmitterConfig {
                rate: 30.0,
                capacity: 10,
                ..EmitterConfig::default()
            },
        );
        let mut b = ParticleSystem::with_config(
            Rng::new(8),
            EmitterConfig {
                rate: 30.0,
                capacity: 10,
                ..EmitterConfig::default()
            },
        );
        a.update(0.2);
        b.update(0.2);
        let a_positions: Vec<(f64, f64)> = a
            .pool
            .iter()
            .filter(|particle| particle.alive)
            .map(|particle| (particle.x, particle.y))
            .collect();
        let b_positions: Vec<(f64, f64)> = b
            .pool
            .iter()
            .filter(|particle| particle.alive)
            .map(|particle| (particle.x, particle.y))
            .collect();
        c.ok("same seed produces the same particles", a_positions == b_positions);

        let mut young = ParticleSystem::with_config(
            Rng::new(1),
            EmitterConfig {
                capacity: 4,
                ..EmitterConfig::default()
            },
        );
        if let Some(index) = young.spawn() {
            c.close("spawn starts at age zero", young.pool[index].age, 0.0, 1e-12);
            c.close("fresh particle is opaque", young.shade(index).0, 1.0, 1e-12);
        }
        let _ = ps.pool.iter().find(|particle| particle.alive);
    }
}
