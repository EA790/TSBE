//! CPU particle simulation for visual effects.
//!
//! Real here: a fixed-capacity pool, spawn-rate accumulation that carries fractional
//! particles between steps, gravity and linear drag, lifetime retirement, colour/alpha
//! and size curves over normalised age, and a seeded xorshift so a run is reproducible
//! bit for bit.
//!
//! Simplified: particles are points with no collision, no sorting and no soft
//! particles; each particle is integrated independently, so there is no
//! particle-to-particle force. Drag is an exponential velocity decay rather than a
//! quadratic air-drag term, and integration is semi-implicit Euler, which matches the
//! analytic velocity but trails the analytic position by `0.5·g·dt·t` for a ballistic
//! particle. Colour is blended in linear RGB with no tone mapping here.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::math::Vec3;

/// Deterministic xorshift64* generator. Small, seedable and dependency free.
#[derive(Clone, Debug)]
pub struct Rng {
    state: u64,
}
impl Rng {
    pub fn new(seed: u64) -> Self {
        Rng { state: seed | 1 }
    }
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.state = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in [0,1).
    pub fn next_f64(&mut self) -> f64 { (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 }
    pub fn range(&mut self, low: f64, high: f64) -> f64 { low + (high - low) * self.next_f64() }

    /// Uniform point inside a unit-radius ball, via rejection-free cube root.
    pub fn unit_ball(&mut self) -> Vec3 {
        loop {
            let p = Vec3::new(
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
                self.range(-1.0, 1.0),
            );
            if p.dot(p) <= 1.0 {
                return p;
            }
        }
    }
}

/// RGBA, linear, alpha in [0,1].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}
impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Rgba { r, g, b, a }
    }
    pub fn lerp(self, other: Rgba, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        Rgba::new(
            self.r + (other.r - self.r) * t,
            self.g + (other.g - self.g) * t,
            self.b + (other.b - self.b) * t,
            self.a + (other.a - self.a) * t,
        )
    }
}

/// A piecewise-linear curve of `(age, value)` stops, sorted by age on build.
#[derive(Clone, Debug, Default)]
pub struct Curve {
    pub stops: Vec<(f32, f32)>,
}
impl Curve {
    pub fn new(stops: &[(f32, f32)]) -> Self {
        let mut stops = stops.to_vec();
        stops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        Curve { stops }
    }
    pub fn sample(&self, t: f32) -> f32 {
        let t = t.clamp(0.0, 1.0);
        match self.stops.first() {
            None => 0.0,
            Some(first) if t <= first.0 => first.1,
            Some(_) => {
                for pair in self.stops.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    if t >= a.0 && t <= b.0 {
                        let span = b.0 - a.0;
                        let f = if span.abs() < 1.0e-9 { 0.0 } else { (t - a.0) / span };
                        return a.1 + (b.1 - a.1) * f;
                    }
                }
                self.stops.last().map(|s| s.1).unwrap_or(0.0)
            }
        }
    }
}

/// A colour ramp over normalised age.
#[derive(Clone, Debug, Default)]
pub struct ColorRamp {
    pub stops: Vec<(f32, Rgba)>,
}
impl ColorRamp {
    pub fn new(stops: &[(f32, Rgba)]) -> Self {
        let mut stops = stops.to_vec();
        stops.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        ColorRamp { stops }
    }
    pub fn sample(&self, t: f32) -> Rgba {
        let t = t.clamp(0.0, 1.0);
        match self.stops.first() {
            None => Rgba::new(1.0, 1.0, 1.0, 1.0),
            Some(first) if t <= first.0 => first.1,
            Some(_) => {
                for pair in self.stops.windows(2) {
                    let (a, b) = (pair[0], pair[1]);
                    if t >= a.0 && t <= b.0 {
                        let span = b.0 - a.0;
                        let f = if span.abs() < 1.0e-9 { 0.0 } else { (t - a.0) / span };
                        return a.1.lerp(b.1, f);
                    }
                }
                self.stops.last().map(|s| s.1).unwrap_or(Rgba::new(1.0, 1.0, 1.0, 1.0))
            }
        }
    }
}

/// One live particle.
#[derive(Clone, Copy, Debug)]
pub struct Particle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f64,
    pub lifetime: f64,
    pub seed: u64,
}
impl Particle {
    /// Normalised age in [0,1].
    pub fn normalized_age(&self) -> f32 {
        if self.lifetime <= 0.0 {
            1.0
        } else {
            (self.age / self.lifetime).clamp(0.0, 1.0) as f32
        }
    }
    pub fn is_dead(&self) -> bool { self.age >= self.lifetime }
}

/// Emission settings. Emission is a point source with a small spawn radius.
#[derive(Clone, Debug)]
pub struct Emitter {
    pub origin: Vec3,
    pub spawn_rate: f64,
    pub lifetime: (f64, f64),
    pub spawn_radius: f64,
    pub initial_speed: (f64, f64),
    pub gravity: Vec3,
    pub drag: f64,
    pub capacity: usize,
}
impl Emitter {
    pub fn fountain() -> Self {
        Emitter { origin: Vec3::ZERO, spawn_rate: 60.0, lifetime: (0.8, 1.2), spawn_radius: 0.05,
            initial_speed: (4.0, 6.0), gravity: Vec3::new(0.0, -9.8, 0.0), drag: 0.4, capacity: 512 }
    }
}

/// The simulation: emitter, pool, fractional spawn accumulator and RNG.
#[derive(Clone, Debug)]
pub struct ParticleSystem {
    pub emitter: Emitter,
    pub particles: Vec<Particle>,
    pub accumulator: f64,
    pub rng: Rng,
    pub elapsed: f64,
    pub spawned: u64,
}
impl ParticleSystem {
    pub fn new(emitter: Emitter, seed: u64) -> Self {
        ParticleSystem {
            emitter,
            particles: Vec::new(),
            accumulator: 0.0,
            rng: Rng::new(seed),
            elapsed: 0.0,
            spawned: 0,
        }
    }
    fn spawn_one(&mut self) {
        if self.particles.len() >= self.emitter.capacity {
            return;
        }
        let offset = self.rng.unit_ball().scale(self.emitter.spawn_radius);
        let direction = self.rng.unit_ball().normalized();
        let speed = self.rng.range(self.emitter.initial_speed.0, self.emitter.initial_speed.1);
        let life = self.rng.range(self.emitter.lifetime.0, self.emitter.lifetime.1);
        let seed = self.rng.next_u64();
        self.particles.push(Particle {
            position: self.emitter.origin.add(offset),
            velocity: direction.scale(speed),
            age: 0.0,
            lifetime: life.max(1.0e-4),
            seed,
        });
        self.spawned += 1;
    }

    /// Advance by `dt`: age and retire, emit from the accumulator, then integrate.
    pub fn step(&mut self, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        self.elapsed += dt;
        self.accumulator += self.emitter.spawn_rate * dt;
        while self.accumulator >= 1.0 {
            self.spawn_one();
            self.accumulator -= 1.0;
        }
        let gravity = self.emitter.gravity;
        let damping = (-self.emitter.drag * dt).exp();
        for particle in &mut self.particles {
            particle.velocity = particle.velocity.scale(damping).add(gravity.scale(dt));
            particle.position = particle.position.add(particle.velocity.scale(dt));
            particle.age += dt;
        }
        self.particles.retain(|p| !p.is_dead());
    }

    /// Advance a fixed number of uniform steps.
    pub fn run(&mut self, seconds: f64, dt: f64) {
        if dt <= 0.0 {
            return;
        }
        let steps = (seconds / dt).round() as usize;
        for _ in 0..steps {
            self.step(dt);
        }
    }
    pub fn color_of(&self, particle: &Particle, ramp: &ColorRamp) -> Rgba { ramp.sample(particle.normalized_age()) }
    pub fn size_of(&self, particle: &Particle, curve: &Curve) -> f32 { curve.sample(particle.normalized_age()) }

    /// Positions rounded to f32 bits, for a reproducibility comparison.
    pub fn position_bits(&self) -> Vec<[u64; 3]> {
        self.particles
            .iter()
            .map(|p| [p.position.x.to_bits(), p.position.y.to_bits(), p.position.z.to_bits()])
            .collect()
    }

    /// A single particle with no emission, used for the analytic checks.
    pub fn single(seed: u64, velocity: Vec3, gravity: Vec3, lifetime: f64) -> ParticleSystem {
        let mut emitter = Emitter::fountain();
        emitter.spawn_rate = 0.0;
        emitter.gravity = gravity;
        emitter.drag = 0.0;
        let mut system = ParticleSystem::new(emitter, seed);
        system.particles.push(Particle {
            position: Vec3::ZERO,
            velocity,
            age: 0.0,
            lifetime,
            seed: 7,
        });
        system
    }
}

/// The demo ramp: white-hot to smoke, fading out at the end.
pub fn demo_ramp() -> ColorRamp {
    ColorRamp::new(&[
        (0.0, Rgba::new(1.0, 0.95, 0.8, 1.0)),
        (0.4, Rgba::new(1.0, 0.6, 0.2, 0.9)),
        (1.0, Rgba::new(0.3, 0.3, 0.35, 0.0)),
    ])
}

/// The demo size curve: grow fast, then shrink away.
pub fn demo_size() -> Curve { Curve::new(&[(0.0, 0.1), (0.25, 0.35), (1.0, 0.0)]) }

pub struct VfxFeature;
impl Feature for VfxFeature {
    fn key(&self) -> &'static str { "studio.p3.vfx" }
    fn name(&self) -> &'static str { "Particle VFX" }
    fn group(&self) -> &'static str { "studio" }
    fn api(&self) -> &'static [&'static str] {
        &["ParticleSystem::step", "ParticleSystem::run", "Rng::next_f64", "ColorRamp::sample"]
    }
    fn run(&self, c: &mut Checks) {
        // Spawn accumulation: 10/s at 0.05 s is half a particle per step.
        let mut emitter = Emitter::fountain();
        emitter.spawn_rate = 10.0;
        emitter.gravity = Vec3::ZERO;
        emitter.drag = 0.0;
        emitter.lifetime = (100.0, 100.0);
        let mut system = ParticleSystem::new(emitter.clone(), 42);
        system.step(0.05);
        c.eq_usize("half a particle waits", system.particles.len(), 0);
        system.step(0.05);
        c.eq_usize("accumulated spawn", system.particles.len(), 1);
        for _ in 0..10 {
            system.step(0.1);
        }
        c.eq_usize("rate times time", system.particles.len(), 11);
        // Gravity matches the analytic velocity when there is no drag.
        let mut ballistic = ParticleSystem::single(1, Vec3::ZERO, Vec3::new(0.0, -9.8, 0.0), 10.0);
        let dt = 0.01;
        for _ in 0..100 {
            ballistic.step(dt);
        }
        let expected = -9.8 * 1.0;
        c.close("gravity velocity", ballistic.particles[0].velocity.y, expected, 1.0e-9);
        c.ok("particle still alive", !ballistic.particles[0].is_dead());
        // Lifetime retirement.
        let mut short = ParticleSystem::single(2, Vec3::ZERO, Vec3::ZERO, 0.25);
        short.step(0.2);
        c.eq_usize("alive before lifetime", short.particles.len(), 1);
        short.step(0.1);
        c.eq_usize("dead at lifetime", short.particles.len(), 0);
        // Determinism: two runs with the same seed agree bit for bit.
        let mut a = ParticleSystem::new(Emitter::fountain(), 1234);
        let mut b = ParticleSystem::new(Emitter::fountain(), 1234);
        a.run(0.5, 1.0 / 60.0);
        b.run(0.5, 1.0 / 60.0);
        c.eq_usize("same particle count", a.particles.len(), b.particles.len());
        c.ok("same seed is identical", a.position_bits() == b.position_bits());
        let mut different = ParticleSystem::new(Emitter::fountain(), 999);
        different.run(0.5, 1.0 / 60.0);
        c.ok("different seed differs", different.position_bits() != a.position_bits());
        // Ramp: alpha is monotone for a linear fade, and endpoints clamp.
        let ramp = ColorRamp::new(&[(0.0, Rgba::new(1.0, 1.0, 1.0, 1.0)), (1.0, Rgba::new(0.0, 0.0, 0.0, 0.0))]);
        let alphas: Vec<f32> = (0..=10).map(|i| ramp.sample(i as f32 / 10.0).a).collect();
        c.ok("alpha ramp monotone", alphas.windows(2).all(|w| w[0] >= w[1]));
        c.close("ramp start alpha", ramp.sample(0.0).a as f64, 1.0, 1.0e-6);
        c.close("ramp end alpha", ramp.sample(1.0).a as f64, 0.0, 1.0e-6);
        c.close("ramp midpoint alpha", ramp.sample(0.5).a as f64, 0.5, 1.0e-6);
        // Size curve peaks then shrinks; ages outside [0,1] clamp.
        let size = demo_size();
        c.ok("size peaks after spawn", size.sample(0.25) > size.sample(0.0));
        c.ok("size shrinks at death", size.sample(1.0) < size.sample(0.25));
        c.close("size clamps below", size.sample(-1.0) as f64, 0.1, 1.0e-6);
        // Pool capacity is enforced; drag slows a particle.
        let mut capped = Emitter::fountain();
        capped.capacity = 5;
        capped.spawn_rate = 1000.0;
        // Long lifetime, so the pool cap is what limits the count, not attrition.
        capped.lifetime = (50.0, 50.0);
        let mut burst = ParticleSystem::new(capped, 5);
        burst.step(1.0);
        c.eq_usize("capacity respected", burst.particles.len(), 5);
        let mut drifting = ParticleSystem::single(3, Vec3::new(1.0, 0.0, 0.0), Vec3::ZERO, 10.0);
        drifting.emitter.drag = 2.0;
        drifting.step(0.5);
        c.ok("drag slows the particle", drifting.particles[0].velocity.x < 1.0);
        c.ok("drag keeps direction", drifting.particles[0].velocity.x > 0.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feature_passes() {
        let mut c = Checks::new();
        VfxFeature.run(&mut c);
        assert!(c.failures.is_empty(), "{:?}", c.failures);
        assert!(c.total >= 10);
    }
    #[test]
    fn gravity_velocity_is_analytic_and_lifetime_kills() {
        let g = Vec3::new(0.0, -9.8, 0.0);
        let mut system = ParticleSystem::single(9, Vec3::new(2.0, 0.0, 0.0), g, 5.0);
        system.run(2.0, 0.01);
        let p = system.particles[0];
        assert!((p.velocity.y - (-9.8 * 2.0)).abs() < 1.0e-9);
        assert!((p.velocity.x - 2.0).abs() < 1.0e-12);
        let mut dies = ParticleSystem::single(9, Vec3::ZERO, Vec3::ZERO, 0.5);
        dies.run(0.4, 0.01);
        assert_eq!(dies.particles.len(), 1);
        dies.run(0.2, 0.01);
        assert_eq!(dies.particles.len(), 0);
    }
    #[test]
    fn same_seed_is_bit_identical_and_spawns_at_rate() {
        let mut a = ParticleSystem::new(Emitter::fountain(), 77);
        let mut b = ParticleSystem::new(Emitter::fountain(), 77);
        a.run(1.0, 1.0 / 30.0);
        b.run(1.0, 1.0 / 30.0);
        assert_eq!(a.position_bits(), b.position_bits());
        assert_eq!(a.spawned, b.spawned);
        let mut c = ParticleSystem::new(Emitter::fountain(), 78);
        c.run(1.0, 1.0 / 30.0);
        assert_ne!(c.position_bits(), a.position_bits());
        let mut emitter = Emitter::fountain();
        emitter.spawn_rate = 8.0;
        emitter.lifetime = (50.0, 50.0);
        let mut system = ParticleSystem::new(emitter, 1);
        for _ in 0..100 {
            system.step(1.0 / 60.0);
        }
        assert_eq!(system.particles.len(), 13);
        assert!(system.accumulator > 0.0 && system.accumulator < 1.0);
    }
}
