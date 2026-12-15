//! Ported from `apps/system/batterySaver.ts`.
//!
//! Battery logic is mostly estimation, and the estimates here name their inputs:
//! drain from a least-squares fit over percent samples, runtime from that rate,
//! health from full-charge versus design capacity, and charge time from the
//! missing capacity at the present current. A zero rate returns infinity rather
//! than a fabricated number.

use tsbe_core::feature::Checks;

#[derive(Clone, Copy, Debug)]
pub struct BatterySample {
    /// Epoch milliseconds.
    pub at: f64,
    /// State of charge, 0..100.
    pub percent: f64,
}

const HOUR_MS: f64 = 3_600_000.0;

/// Percent lost per hour, from the slope of a least-squares fit. Using the fit
/// instead of the first and last reading stops one noisy sample from owning the
/// whole estimate.
pub fn drain_per_hour(samples: &[BatterySample]) -> Result<f64, String> {
    if samples.len() < 2 {
        return Err("a drain rate needs at least two samples".to_string());
    }
    let origin = samples[0].at;
    let points: Vec<(f64, f64)> = samples
        .iter()
        .map(|sample| ((sample.at - origin) / HOUR_MS, sample.percent))
        .collect();
    if points.iter().all(|point| point.0 == 0.0) {
        return Err("the samples share one timestamp".to_string());
    }

    let mean_x = points.iter().map(|pair| pair.0).sum::<f64>() / points.len() as f64;
    let mean_y = points.iter().map(|pair| pair.1).sum::<f64>() / points.len() as f64;
    let mut covariance = 0.0;
    let mut variance = 0.0;
    for (x, y) in &points {
        covariance += (x - mean_x) * (y - mean_y);
        variance += (x - mean_x) * (x - mean_x);
    }
    if variance == 0.0 {
        return Err("the samples share one timestamp".to_string());
    }
    // y falls as the battery drains, so the negated slope is a positive drain.
    Ok(-(covariance / variance))
}

pub fn battery_trend(samples: &[BatterySample]) -> Result<&'static str, String> {
    let rate = drain_per_hour(samples)?;
    if rate > 0.05 {
        Ok("draining")
    } else if rate < -0.05 {
        Ok("charging")
    } else {
        Ok("steady")
    }
}

/// Hours until empty at a constant drain; infinity when nothing is draining.
pub fn project_runtime(percent: f64, drain: f64) -> Result<f64, String> {
    if !(0.0..=100.0).contains(&percent) {
        return Err("a percentage must be within 0..100".to_string());
    }
    if drain < 0.0 {
        return Err("a drain rate cannot be negative".to_string());
    }
    if percent == 0.0 {
        return Ok(0.0);
    }
    Ok(if drain == 0.0 {
        f64::INFINITY
    } else {
        percent / drain
    })
}

/// Full-charge capacity as a percentage of design capacity, capped at 100.
pub fn battery_health(design_mah: f64, full_charge_mah: f64) -> Result<f64, String> {
    if design_mah <= 0.0 {
        return Err("a design capacity must be positive".to_string());
    }
    if full_charge_mah < 0.0 {
        return Err("a full-charge capacity cannot be negative".to_string());
    }
    Ok(((full_charge_mah / design_mah) * 100.0).min(100.0))
}

/// Charge cycles consumed, where one cycle is a full design capacity of throughput.
pub fn used_charge_cycles(total_discharged_mah: f64, design_mah: f64) -> Result<f64, String> {
    if design_mah <= 0.0 {
        return Err("a design capacity must be positive".to_string());
    }
    if total_discharged_mah < 0.0 {
        return Err("discharged capacity cannot be negative".to_string());
    }
    Ok(total_discharged_mah / design_mah)
}

/// The saver policy; charging always disables it, since the wall is the source.
pub fn saver_level(percent: f64, charging: bool) -> Result<&'static str, String> {
    if !(0.0..=100.0).contains(&percent) {
        return Err("a percentage must be within 0..100".to_string());
    }
    if charging {
        return Ok("off");
    }
    if percent < 20.0 {
        Ok("maximum")
    } else if percent < 50.0 {
        Ok("economy")
    } else {
        Ok("off")
    }
}

/// True when the device has been idle long enough to enter doze.
pub fn should_doze(last_interaction: f64, now: f64, idle_ms: f64) -> Result<bool, String> {
    if idle_ms <= 0.0 {
        return Err("an idle window must be positive".to_string());
    }
    if now < last_interaction {
        return Err("time cannot run backwards".to_string());
    }
    Ok(now - last_interaction >= idle_ms)
}

#[derive(Clone, Debug, PartialEq)]
pub struct PowerComponent {
    pub name: String,
    pub milliwatts: f64,
}

/// Components ranked by draw, largest first; the screen usually wins.
pub fn power_rank(components: &[PowerComponent]) -> Result<Vec<PowerComponent>, String> {
    for component in components {
        if component.milliwatts < 0.0 {
            return Err("power draw cannot be negative".to_string());
        }
    }
    let mut ranked = components.to_vec();
    ranked.sort_by(|a, b| {
        b.milliwatts
            .partial_cmp(&a.milliwatts)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(ranked)
}

/// Minutes to reach full at a constant charge current. A current of zero means
/// the cable is connected but not charging, which is not "zero minutes".
pub fn charge_minutes(capacity_mah: f64, current_ma: f64, percent: f64) -> Result<f64, String> {
    if capacity_mah <= 0.0 {
        return Err("a capacity must be positive".to_string());
    }
    if current_ma < 0.0 {
        return Err("a current cannot be negative".to_string());
    }
    if !(0.0..=100.0).contains(&percent) {
        return Err("a percentage must be within 0..100".to_string());
    }
    if current_ma == 0.0 {
        return Ok(f64::INFINITY);
    }
    let missing = capacity_mah * (1.0 - percent / 100.0);
    Ok((missing / current_ma) * 60.0)
}

pub fn is_low_battery(percent: f64, threshold: f64) -> bool {
    percent <= threshold
}

/// `eq` in the TS source is exact equality, which matters for infinity results.
fn same(c: &mut Checks, label: &str, actual: f64, expected: f64) {
    let pass = actual == expected || (actual.is_nan() && expected.is_nan());
    c.ok(label, pass);
}

fn sample(at: f64, percent: f64) -> BatterySample {
    BatterySample { at, percent }
}

pub struct BatterySaverApp;

impl crate::AppFeature for BatterySaverApp {
    fn id(&self) -> u32 {
        42
    }
    fn key(&self) -> &'static str {
        "battery-saver"
    }
    fn name(&self) -> &'static str {
        "Battery Saver"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "drainPerHour",
            "batteryTrend",
            "projectRuntime",
            "batteryHealth",
            "usedChargeCycles",
            "saverLevel",
            "shouldDoze",
            "powerRank",
            "chargeMinutes",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system", "device"]
    }
    fn simulated(&self) -> bool {
        true
    }
    fn note(&self) -> &'static str {
        "Estimation and policy are real; the host reads the battery sensor."
    }
    fn run(&self, c: &mut Checks) {
        let even = [sample(0.0, 100.0), sample(HOUR_MS, 90.0), sample(2.0 * HOUR_MS, 80.0)];
        same(c, "ten percent an hour is measured from the fit", drain_per_hour(&even).unwrap(), 10.0);
        same(
            c,
            "the fit is per hour, not per sample",
            drain_per_hour(&[sample(0.0, 100.0), sample(HOUR_MS / 2.0, 95.0)]).unwrap(),
            10.0,
        );
        // A middle sample off the line still leaves the overall slope at 10 %/h.
        c.close(
            "noise in the middle does not own the slope",
            drain_per_hour(&[sample(0.0, 100.0), sample(HOUR_MS, 92.0), sample(2.0 * HOUR_MS, 80.0)])
                .unwrap(),
            10.0,
            1e-9,
        );
        same(
            c,
            "a rising charge is a negative drain",
            drain_per_hour(&[sample(0.0, 50.0), sample(HOUR_MS, 55.0)]).unwrap(),
            -5.0,
        );
        c.ok(
            "one sample cannot give a rate",
            drain_per_hour(&[sample(0.0, 50.0)]).is_err(),
        );
        c.ok(
            "a shared timestamp cannot give a rate",
            drain_per_hour(&[sample(5.0, 50.0), sample(5.0, 40.0)]).is_err(),
        );

        c.eq_str("a falling line is draining", battery_trend(&even).unwrap(), "draining");
        c.eq_str(
            "a rising line is charging",
            battery_trend(&[sample(0.0, 50.0), sample(HOUR_MS, 51.0)]).unwrap(),
            "charging",
        );
        c.eq_str(
            "a tiny change is steady",
            battery_trend(&[sample(0.0, 50.0), sample(HOUR_MS, 50.01)]).unwrap(),
            "steady",
        );

        same(c, "fifty percent at ten an hour lasts five hours", project_runtime(50.0, 10.0).unwrap(), 5.0);
        same(c, "an empty battery has no runtime", project_runtime(0.0, 10.0).unwrap(), 0.0);
        c.ok(
            "no drain does not mean no runtime",
            project_runtime(50.0, 0.0).unwrap().is_infinite(),
        );
        c.ok("an impossible percentage is rejected", project_runtime(101.0, 10.0).is_err());
        c.ok("a negative drain is rejected", project_runtime(50.0, -1.0).is_err());

        same(
            c,
            "a 3800 mAh full charge on a 4000 mAh design is 95 percent",
            battery_health(4000.0, 3800.0).unwrap(),
            95.0,
        );
        same(c, "health is capped at 100", battery_health(4000.0, 4200.0).unwrap(), 100.0);
        same(c, "a dead cell is zero health", battery_health(4000.0, 0.0).unwrap(), 0.0);
        c.ok("a zero design capacity is rejected", battery_health(0.0, 0.0).is_err());
        same(c, "two design capacities is two cycles", used_charge_cycles(8000.0, 4000.0).unwrap(), 2.0);
        same(c, "no throughput is no cycles", used_charge_cycles(0.0, 4000.0).unwrap(), 0.0);
        c.ok("a zero design capacity is rejected", used_charge_cycles(10.0, 0.0).is_err());

        c.eq_str("a full battery needs no saver", saver_level(80.0, false).unwrap(), "off");
        c.eq_str("a middling battery is economy", saver_level(30.0, false).unwrap(), "economy");
        c.eq_str("a low battery is maximum", saver_level(10.0, false).unwrap(), "maximum");
        c.eq_str("charging disables the saver", saver_level(5.0, true).unwrap(), "off");
        c.ok("a negative percentage is rejected", saver_level(-1.0, false).is_err());

        c.ok("thirty-one idle minutes enter doze", should_doze(0.0, 31.0 * 60_000.0, 30.0 * 60_000.0).unwrap());
        c.ok("twenty-nine do not", !should_doze(0.0, 29.0 * 60_000.0, 30.0 * 60_000.0).unwrap());
        c.ok("the boundary is inclusive", should_doze(0.0, 30.0 * 60_000.0, 30.0 * 60_000.0).unwrap());
        c.ok("time cannot run backwards", should_doze(10.0, 5.0, 30.0 * 60_000.0).is_err());
        c.ok("a zero idle window is rejected", should_doze(0.0, 1.0, 0.0).is_err());

        let ranked = power_rank(&[
            PowerComponent { name: "cpu".to_string(), milliwatts: 500.0 },
            PowerComponent { name: "screen".to_string(), milliwatts: 1200.0 },
            PowerComponent { name: "radio".to_string(), milliwatts: 500.0 },
        ])
        .unwrap();
        c.eq_str(
            "the largest draw leads, ties by name",
            &ranked
                .iter()
                .map(|component| component.name.as_str())
                .collect::<Vec<_>>()
                .join(","),
            "screen,cpu,radio",
        );
        c.ok(
            "a negative draw is rejected",
            power_rank(&[PowerComponent { name: "x".to_string(), milliwatts: -1.0 }]).is_err(),
        );

        same(
            c,
            "half a 4000 mAh pack at 2 A takes an hour",
            charge_minutes(4000.0, 2000.0, 50.0).unwrap(),
            60.0,
        );
        same(c, "a full pack needs no time", charge_minutes(4000.0, 2000.0, 100.0).unwrap(), 0.0);
        c.ok(
            "zero current never fills",
            charge_minutes(4000.0, 0.0, 50.0).unwrap().is_infinite(),
        );
        c.ok("a zero capacity is rejected", charge_minutes(0.0, 1.0, 50.0).is_err());
        c.ok("a negative current is rejected", charge_minutes(4000.0, -1.0, 50.0).is_err());

        c.ok("ten percent is low", is_low_battery(10.0, 15.0));
        c.ok("twenty percent is not low at the default", !is_low_battery(20.0, 15.0));
        c.ok("a custom threshold applies", is_low_battery(20.0, 25.0));
        c.ok("the default threshold is inclusive", is_low_battery(15.0, 15.0));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::BatterySaverApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
