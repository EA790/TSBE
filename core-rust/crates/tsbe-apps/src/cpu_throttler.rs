//! Ported from `apps/system/cpuThrottler.ts`.
//!
//! The parts of CPU control that live above the kernel: a token bucket for rate
//! limiting, a fair scheduler that charges each task by cost over weight, thermal
//! clock caps and a PID loop for holding a target temperature. A task's virtual
//! runtime advances by `cost / weight`, so a task with twice the weight advances
//! half as fast and receives twice the CPU over time.

use tsbe_core::feature::Checks;

/// A leaky bucket: burst up to `capacity`, refill at a steady rate.
pub struct TokenBucket {
    tokens: f64,
    last_refill: f64,
    capacity: f64,
    refill_per_second: f64,
}

impl TokenBucket {
    pub fn new(capacity: f64, refill_per_second: f64, now: f64) -> Result<TokenBucket, String> {
        if !(capacity > 0.0) {
            return Err("a bucket capacity must be positive".to_string());
        }
        if refill_per_second < 0.0 {
            return Err("a refill rate cannot be negative".to_string());
        }
        Ok(TokenBucket {
            tokens: capacity,
            last_refill: now,
            capacity,
            refill_per_second,
        })
    }

    fn refill(&mut self, now: f64) -> Result<(), String> {
        if now < self.last_refill {
            return Err("time cannot run backwards".to_string());
        }
        let elapsed = (now - self.last_refill) / 1000.0;
        if elapsed > 0.0 {
            self.tokens = self.capacity.min(self.tokens + elapsed * self.refill_per_second);
            self.last_refill = now;
        }
        Ok(())
    }

    pub fn available(&mut self, now: f64) -> Result<f64, String> {
        self.refill(now)?;
        Ok(self.tokens)
    }

    /// Consumes a whole number of tokens or none at all; no partial debits.
    pub fn try_consume(&mut self, count: f64, now: f64) -> Result<bool, String> {
        if count < 0.0 {
            return Err("a token count cannot be negative".to_string());
        }
        self.refill(now)?;
        if count > self.tokens {
            return Ok(false);
        }
        self.tokens -= count;
        Ok(true)
    }

    pub fn reset(&mut self, now: f64) -> Result<(), String> {
        if now < 0.0 {
            return Err("a timestamp cannot be negative".to_string());
        }
        self.tokens = self.capacity;
        self.last_refill = now;
        Ok(())
    }
}

/// Active time as a percentage of the period; over-scheduling is a bug, not 100%.
pub fn duty_cycle(active_ms: f64, period_ms: f64) -> Result<f64, String> {
    if period_ms <= 0.0 {
        return Err("a period must be positive".to_string());
    }
    if active_ms < 0.0 {
        return Err("active time cannot be negative".to_string());
    }
    if active_ms > period_ms {
        return Err("active time cannot exceed the period".to_string());
    }
    Ok((active_ms / period_ms) * 100.0)
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThermalPolicy {
    pub level: &'static str,
    /// Allowed clock as a fraction of maximum.
    pub clock_ratio: f64,
    /// Clock reduction as a percentage.
    pub throttle_percent: f64,
}

/// Clock caps by temperature, with hysteresis left to the caller's sampling.
pub fn thermal_policy(temp_c: f64) -> Result<ThermalPolicy, String> {
    if !temp_c.is_finite() || !(-40.0..=150.0).contains(&temp_c) {
        return Err(format!("not a plausible temperature: {temp_c}"));
    }
    let level = if temp_c < 40.0 {
        "none"
    } else if temp_c < 45.0 {
        "light"
    } else if temp_c < 50.0 {
        "heavy"
    } else {
        "emergency"
    };
    let clock_ratio = match level {
        "none" => 1.0,
        "light" => 0.8,
        "heavy" => 0.6,
        _ => 0.4,
    };
    Ok(ThermalPolicy {
        level,
        clock_ratio,
        throttle_percent: (1.0 - clock_ratio) * 100.0,
    })
}

/// Normalises positive weights to percentages that sum to 100.
pub fn cpu_shares(weights: &[f64]) -> Result<Vec<f64>, String> {
    if weights.is_empty() {
        return Err("at least one weight is required".to_string());
    }
    for weight in weights {
        if !(*weight > 0.0) {
            return Err("a weight must be positive".to_string());
        }
    }
    let total: f64 = weights.iter().sum();
    Ok(weights.iter().map(|weight| (weight / total) * 100.0).collect())
}

#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    pub id: String,
    pub weight: f64,
    /// Accumulated service; lower runs next.
    pub vruntime: f64,
}

fn task(id: &str, weight: f64, vruntime: f64) -> Task {
    Task {
        id: id.to_string(),
        weight,
        vruntime,
    }
}

/// The task with the smallest virtual runtime; ties break by id for determinism.
pub fn pick_next(tasks: &[Task]) -> Result<Task, String> {
    let mut best = tasks.first().ok_or("there is nothing to schedule")?;
    for candidate in &tasks[1..] {
        if candidate.vruntime < best.vruntime
            || (candidate.vruntime == best.vruntime && candidate.id < best.id)
        {
            best = candidate;
        }
    }
    Ok(best.clone())
}

/// Charges a task for `cost_ms` of service. Heavier tasks advance more slowly.
pub fn charge(task: &Task, cost_ms: f64) -> Result<Task, String> {
    if !(task.weight > 0.0) {
        return Err("a task weight must be positive".to_string());
    }
    if cost_ms < 0.0 {
        return Err("service time cannot be negative".to_string());
    }
    Ok(Task {
        vruntime: task.vruntime + cost_ms / task.weight,
        ..task.clone()
    })
}

#[derive(Clone, Copy, Debug)]
pub struct PidGains {
    pub kp: f64,
    pub ki: f64,
    pub kd: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PidState {
    pub integral: f64,
    pub previous_error: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PidStep {
    pub output: f64,
    pub state: PidState,
}

/// One PID update. The integral is clamped to stop windup: without that cap a
/// long excursion leaves the term saturated and the loop overshoots for minutes.
pub fn pid_step(
    target: f64,
    actual: f64,
    gains: PidGains,
    state: PidState,
    dt_seconds: f64,
    bounds: (f64, f64),
    integral_limit: f64,
) -> Result<PidStep, String> {
    if !(dt_seconds > 0.0) {
        return Err("a PID step needs a positive time delta".to_string());
    }
    if bounds.0 > bounds.1 {
        return Err("PID bounds are inverted".to_string());
    }
    if integral_limit <= 0.0 {
        return Err("an integral limit must be positive".to_string());
    }
    let error = target - actual;
    let integral = (-integral_limit).max(integral_limit.min(state.integral + error * dt_seconds));
    let derivative = (error - state.previous_error) / dt_seconds;
    let raw = gains.kp * error + gains.ki * integral + gains.kd * derivative;
    Ok(PidStep {
        output: bounds.0.max(bounds.1.min(raw)),
        state: PidState {
            integral,
            previous_error: error,
        },
    })
}

fn list(values: &[f64]) -> String {
    values
        .iter()
        .map(|value| {
            let mut text = format!("{value}");
            if text.ends_with(".0") {
                text.truncate(text.len() - 2);
            }
            text
        })
        .collect::<Vec<_>>()
        .join(",")
}

pub struct CpuThrottlerApp;

impl crate::AppFeature for CpuThrottlerApp {
    fn id(&self) -> u32 {
        44
    }
    fn key(&self) -> &'static str {
        "cpu-throttler"
    }
    fn name(&self) -> &'static str {
        "CPU Throttler"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &["TokenBucket", "dutyCycle", "thermalPolicy", "cpuShares", "pickNext", "charge", "pidStep"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system", "device"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Rate limiting, fairness and thermal policy are real; the host applies them to processes."
    }
    fn run(&self, c: &mut Checks) {
        let mut bucket = TokenBucket::new(100.0, 10.0, 0.0).unwrap();
        c.close("a bucket starts full", bucket.available(0.0).unwrap(), 100.0, 1e-9);
        c.ok(
            "a burst within capacity succeeds",
            bucket.try_consume(80.0, 0.0).unwrap(),
        );
        c.close("tokens are debited", bucket.available(0.0).unwrap(), 20.0, 1e-9);
        c.ok(
            "a request beyond the balance fails whole",
            !bucket.try_consume(30.0, 0.0).unwrap(),
        );
        c.close("and debits nothing", bucket.available(0.0).unwrap(), 20.0, 1e-9);
        c.close(
            "two seconds refill twenty tokens",
            bucket.available(2000.0).unwrap(),
            40.0,
            1e-9,
        );
        c.ok(
            "the refilled balance can be spent",
            bucket.try_consume(40.0, 2000.0).unwrap(),
        );
        c.close("refill adds the elapsed rate", bucket.available(10_000.0).unwrap(), 80.0, 1e-9);
        c.close("but never exceeds capacity", bucket.available(20_000.0).unwrap(), 100.0, 1e-9);
        c.ok(
            "time cannot run backwards",
            bucket.available(9000.0).is_err(),
        );
        c.ok("a zero capacity is rejected", TokenBucket::new(0.0, 1.0, 0.0).is_err());
        c.ok("a negative refill is rejected", TokenBucket::new(1.0, -1.0, 0.0).is_err());
        c.ok(
            "a negative debit is rejected",
            bucket.try_consume(-1.0, 20_000.0).is_err(),
        );
        let mut slow = TokenBucket::new(10.0, 1.0, 5000.0).unwrap();
        c.close(
            "a bucket can start at a later clock",
            slow.available(5000.0).unwrap(),
            10.0,
            1e-9,
        );
        slow.reset(6000.0).unwrap();
        c.close(
            "reset refills and re-bases the clock",
            slow.available(6000.0).unwrap(),
            10.0,
            1e-9,
        );

        c.close("half the period is fifty percent", duty_cycle(50.0, 100.0).unwrap(), 50.0, 1e-9);
        c.close("no active time is zero", duty_cycle(0.0, 100.0).unwrap(), 0.0, 1e-9);
        c.close("a full period is one hundred percent", duty_cycle(100.0, 100.0).unwrap(), 100.0, 1e-9);
        c.ok("over-scheduling is rejected, not clamped", duty_cycle(101.0, 100.0).is_err());
        c.ok("negative active time is rejected", duty_cycle(-1.0, 100.0).is_err());
        c.ok("a zero period is rejected", duty_cycle(1.0, 0.0).is_err());

        c.eq_str("a cool chip is unthrottled", thermal_policy(30.0).unwrap().level, "none");
        c.close(
            "and runs at full clock",
            thermal_policy(30.0).unwrap().clock_ratio,
            1.0,
            1e-9,
        );
        c.eq_str("forty-two degrees is light throttling", thermal_policy(42.0).unwrap().level, "light");
        c.close(
            "light caps the clock at eighty percent",
            thermal_policy(42.0).unwrap().clock_ratio,
            0.8,
            1e-9,
        );
        c.eq_str("forty-seven degrees is heavy", thermal_policy(47.0).unwrap().level, "heavy");
        c.eq_str("fifty-five degrees is emergency", thermal_policy(55.0).unwrap().level, "emergency");
        c.close(
            "emergency removes sixty percent of the clock",
            thermal_policy(55.0).unwrap().throttle_percent,
            60.0,
            1e-9,
        );
        c.eq_str(
            "the boundary belongs to the hotter class",
            thermal_policy(45.0).unwrap().level,
            "heavy",
        );
        c.ok("an implausible temperature is rejected", thermal_policy(500.0).is_err());

        c.eq_str("weights normalise to shares", &list(&cpu_shares(&[1.0, 1.0, 2.0]).unwrap()), "25,25,50");
        c.close(
            "shares sum to one hundred",
            cpu_shares(&[1.0, 2.0, 3.0]).unwrap().iter().sum::<f64>(),
            100.0,
            1e-9,
        );
        c.ok("no weights is rejected", cpu_shares(&[]).is_err());
        c.ok("a zero weight is rejected", cpu_shares(&[1.0, 0.0]).is_err());

        let a = task("a", 1.0, 0.0);
        let b = task("b", 2.0, 0.0);
        c.eq_str("a tie breaks by id", &pick_next(&[a.clone(), b.clone()]).unwrap().id, "a");
        let after_a = charge(&a, 100.0).unwrap();
        c.close(
            "a unit-weight task advances by its full cost",
            after_a.vruntime,
            100.0,
            1e-9,
        );
        c.eq_str(
            "the uncharged task runs next",
            &pick_next(&[after_a.clone(), b.clone()]).unwrap().id,
            "b",
        );
        let after_b = charge(&b, 100.0).unwrap();
        c.close(
            "a double-weight task advances half as fast",
            after_b.vruntime,
            50.0,
            1e-9,
        );
        c.eq_str(
            "so the heavier task is picked again",
            &pick_next(&[after_a.clone(), after_b.clone()]).unwrap().id,
            "b",
        );
        c.close("zero service changes nothing", charge(&b, 0.0).unwrap().vruntime, 0.0, 1e-9);
        c.ok("there is always something to schedule", pick_next(&[]).is_err());
        c.ok(
            "a zero weight is rejected",
            charge(&task("x", 0.0, 0.0), 1.0).is_err(),
        );
        c.ok("negative service is rejected", charge(&a, -1.0).is_err());
        c.ok(
            "equal cost advances a heavier task less",
            charge(&b, 10.0).unwrap().vruntime < charge(&a, 10.0).unwrap().vruntime,
        );

        let gains = PidGains { kp: 2.0, ki: 0.0, kd: 0.0 };
        let first = pid_step(
            60.0,
            50.0,
            gains,
            PidState::default(),
            1.0,
            (-100.0, 100.0),
            1000.0,
        )
        .unwrap();
        c.close("proportional output is gain times error", first.output, 20.0, 1e-9);
        c.close("the error is remembered", first.state.previous_error, 10.0, 1e-9);
        let integral = pid_step(
            60.0,
            50.0,
            PidGains { kp: 0.0, ki: 1.0, kd: 0.0 },
            PidState::default(),
            2.0,
            (-100.0, 100.0),
            1000.0,
        )
        .unwrap();
        c.close("integral output accumulates error over time", integral.output, 20.0, 1e-9);
        c.close("and the integral is stored", integral.state.integral, 20.0, 1e-9);
        let derivative = pid_step(
            60.0,
            50.0,
            PidGains { kp: 0.0, ki: 0.0, kd: 1.0 },
            PidState::default(),
            2.0,
            (-100.0, 100.0),
            1000.0,
        )
        .unwrap();
        c.close("derivative output is the error change over time", derivative.output, 5.0, 1e-9);
        let clamped = pid_step(
            1000.0,
            0.0,
            PidGains { kp: 1.0, ki: 0.0, kd: 0.0 },
            PidState::default(),
            1.0,
            (-1.0, 1.0),
            10_000.0,
        )
        .unwrap();
        c.close("output is clamped to its bounds", clamped.output, 1.0, 1e-9);
        let windup = pid_step(
            1.0,
            0.0,
            PidGains { kp: 0.0, ki: 1.0, kd: 0.0 },
            PidState { integral: 99.0, previous_error: 0.0 },
            1.0,
            (-1.0, 1.0),
            10.0,
        )
        .unwrap();
        c.close("the integral is capped against windup", windup.state.integral, 10.0, 1e-9);
        c.ok(
            "a zero time delta is rejected",
            pid_step(1.0, 0.0, gains, PidState::default(), 0.0, (-1.0, 1.0), 10_000.0).is_err(),
        );
        c.ok(
            "inverted bounds are rejected",
            pid_step(1.0, 0.0, gains, PidState::default(), 1.0, (2.0, 1.0), 10_000.0).is_err(),
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CpuThrottlerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
