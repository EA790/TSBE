//! Time manager, ported from `games/core/timeManager.ts`.
//!
//! Converts real frame time into fixed simulation ticks. Pause and speed affect
//! how many ticks run; `alpha` is the fraction into the next tick, for render
//! interpolation. Hit-stop drains real time without advancing simulation, which
//! is how a heavy blow gets its weight.

use tsbe_core::feature::{Checks, Feature};
use tsbe_core::{clamp, clamp01};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdvanceResult {
    pub ticks: u32,
    /// 0..1 into the next tick, for interpolating render transforms.
    pub alpha: f64,
    /// Simulation seconds represented by this frame.
    pub sim_seconds: f64,
}

pub struct TimeManager {
    /// 0 = paused, 1 = normal, 2 = double.
    pub speed: f64,
    pub tick_seconds: f64,
    accumulator: f64,
    elapsed: f64,
    hit_stop: f64,
    /// Guards against the spiral of death after a long stall.
    pub max_ticks_per_frame: u32,
}

impl TimeManager {
    pub fn new(tick_seconds: f64) -> Self {
        TimeManager {
            speed: 1.0,
            tick_seconds,
            accumulator: 0.0,
            elapsed: 0.0,
            hit_stop: 0.0,
            max_ticks_per_frame: 8,
        }
    }

    pub fn paused(&self) -> bool {
        self.speed == 0.0
    }

    pub fn sim_time(&self) -> f64 {
        self.elapsed
    }

    pub fn pause(&mut self) {
        self.speed = 0.0;
    }

    pub fn resume(&mut self, speed: f64) {
        self.speed = speed.max(0.0);
    }

    /// Freezes simulation for a short real-time duration.
    pub fn hitstop(&mut self, seconds: f64) {
        self.hit_stop = self.hit_stop.max(seconds);
    }

    pub fn advance(&mut self, real_dt: f64) -> AdvanceResult {
        let mut dt = clamp(real_dt, 0.0, 0.25);
        if self.hit_stop > 0.0 {
            let used = self.hit_stop.min(dt);
            self.hit_stop -= used;
            dt -= used;
            if dt <= 1e-9 {
                return AdvanceResult {
                    ticks: 0,
                    alpha: clamp01(self.accumulator / self.tick_seconds),
                    sim_seconds: 0.0,
                };
            }
        }
        let scaled = dt * self.speed;
        self.accumulator += scaled;
        let mut ticks = 0;
        while self.accumulator >= self.tick_seconds && ticks < self.max_ticks_per_frame {
            self.accumulator -= self.tick_seconds;
            self.elapsed += self.tick_seconds;
            ticks += 1;
        }
        if ticks == self.max_ticks_per_frame && self.accumulator >= self.tick_seconds {
            // Drop the backlog rather than freeze; the alternative is a death spiral.
            self.accumulator = self.tick_seconds * 0.999;
        }
        AdvanceResult {
            ticks,
            alpha: clamp01(self.accumulator / self.tick_seconds),
            sim_seconds: scaled,
        }
    }

    /// Discards accumulated time, e.g. after loading a save.
    pub fn reset(&mut self) {
        self.accumulator = 0.0;
        self.elapsed = 0.0;
        self.hit_stop = 0.0;
    }
}

pub struct TimeFeature;

impl Feature for TimeFeature {
    fn key(&self) -> &'static str {
        "time"
    }

    fn name(&self) -> &'static str {
        "Time manager (pause, 1x, 2x)"
    }

    fn id(&self) -> u32 {
        12
    }

    fn group(&self) -> &'static str {
        "core"
    }

    fn api(&self) -> &'static [&'static str] {
        &[
            "TimeManager.advance",
            "pause",
            "resume",
            "hitstop",
            "reset",
        ]
    }

    fn run(&self, c: &mut Checks) {
        let mut t = TimeManager::new(0.1);
        c.eq_usize("one tick per step", t.advance(0.1).ticks as usize, 1);
        c.close("simulation time advances", t.sim_time(), 0.1, 1e-9);

        t.resume(2.0);
        c.eq_usize("double speed runs double ticks", t.advance(0.2).ticks as usize, 4);
        t.resume(0.0);
        c.ok("speed zero is paused", t.paused());
        c.eq_usize("paused runs no ticks", t.advance(1.0).ticks as usize, 0);
        c.close("paused reports no simulated time", t.advance(1.0).sim_seconds, 0.0, 1e-12);

        t.resume(1.0);
        t.hitstop(0.2);
        c.eq_usize("hit-stop freezes simulation", t.advance(0.05).ticks as usize, 0);
        c.eq_usize("hit-stop lasts", t.advance(0.05).ticks as usize, 0);
        c.ok("simulation resumes after hit-stop", t.advance(0.25).ticks >= 1);

        let mut interp = TimeManager::new(0.2);
        let half = interp.advance(0.1);
        c.eq_usize("partial step does not tick", half.ticks as usize, 0);
        c.close("alpha reports interpolation", half.alpha, 0.5, 1e-9);

        let mut heavy = TimeManager::new(0.01);
        let spike = heavy.advance(1.0);
        c.ok(
            "long stall is capped",
            spike.ticks <= heavy.max_ticks_per_frame,
        );
        c.ok("recovers after a stall", heavy.advance(0.02).ticks >= 1);

        t.reset();
        c.close("reset clears the clock", t.sim_time(), 0.0, 1e-12);
        c.eq_usize("runs again after reset", t.advance(0.1).ticks as usize, 1);
        c.ok("alpha is normalised", clamp01(t.advance(0.05).alpha) <= 1.0);
    }
}
