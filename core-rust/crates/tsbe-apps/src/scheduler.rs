//! Ported from `apps/system/scheduler.ts`.
//!
//! Cron parsing and next-run computation, which is the part of a scheduler that
//! can be pure. The host wakes the device; this decides *when*.
//!
//! Supported: five fields, `*`, lists, ranges, steps, and month/weekday names.
//! Day-of-month and day-of-week follow the traditional rule — when both are
//! restricted a matching day in *either* counts.

use tsbe_core::feature::Checks;

#[derive(Clone, Debug, PartialEq)]
pub struct CompiledCron {
    pub minutes: Vec<i64>,
    pub hours: Vec<i64>,
    pub days_of_month: Vec<i64>,
    pub months: Vec<i64>,
    pub days_of_week: Vec<i64>,
    pub dom_restricted: bool,
    pub dow_restricted: bool,
    pub expression: String,
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const DAYS: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

fn named(part: &str, base: i64, names: &[&str]) -> Result<i64, String> {
    let lower = part.to_lowercase();
    match names.iter().position(|name| *name == lower) {
        Some(index) => Ok(base + index as i64),
        None => Err(format!("unknown name \"{part}\" in a cron field")),
    }
}

fn js_number(text: &str) -> f64 {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        0.0
    } else {
        trimmed.parse::<f64>().unwrap_or(f64::NAN)
    }
}

fn parse_value(
    token: &str,
    names: Option<&[&str]>,
    base: i64,
) -> Result<i64, String> {
    if let Some(names) = names {
        if token.chars().any(|ch| ch.is_ascii_alphabetic()) {
            return named(token, base, names);
        }
    }
    if token.is_empty() || !token.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(format!("\"{token}\" is not a cron value"));
    }
    token
        .parse::<i64>()
        .map_err(|_| format!("\"{token}\" is not a cron value"))
}

fn parse_field(
    text: &str,
    min: i64,
    max: i64,
    names: Option<&[&str]>,
    base: i64,
) -> Result<Vec<i64>, String> {
    let mut values: Vec<i64> = Vec::new();
    for part in text.split(',') {
        if part.is_empty() {
            return Err("empty list item in a cron field".to_string());
        }
        let pieces: Vec<&str> = part.split('/').collect();
        if pieces.len() > 2 {
            return Err(format!("too many slashes in \"{part}\""));
        }
        let range_text = pieces[0];
        let step_text = pieces.get(1).copied();
        let step = match step_text {
            None => 1,
            Some(text) => {
                let step = js_number(text);
                if !step.is_finite() || step.fract() != 0.0 || step < 1.0 {
                    return Err(format!("invalid step in \"{part}\""));
                }
                step as i64
            }
        };

        let (from, to) = if range_text == "*" {
            (min, max)
        } else if !range_text.is_empty() && range_text.contains('-') {
            let halves: Vec<&str> = range_text.split('-').collect();
            let a = parse_value(halves[0], names, base)?;
            let b = parse_value(halves.get(1).copied().unwrap_or(""), names, base)?;
            (a, b)
        } else {
            let from = parse_value(range_text, names, base)?;
            let to = if step_text.is_none() { from } else { max };
            (from, to)
        };
        if from < min || to > max || from > to {
            return Err(format!("range {from}-{to} is outside {min}-{max}"));
        }
        let mut value = from;
        while value <= to {
            if !values.contains(&value) {
                values.push(value);
            }
            value += step;
        }
    }
    values.sort();
    Ok(values)
}

/// Parses a five-field cron expression. Returns an error on anything malformed.
pub fn parse_cron(expression: &str) -> Result<CompiledCron, String> {
    let trimmed = expression.trim();
    let fields: Vec<&str> = trimmed.split_whitespace().collect();
    if fields.len() != 5 {
        return Err(format!(
            "a cron expression needs five fields, got {}",
            fields.len()
        ));
    }
    let days_of_week = parse_field(fields[4], 0, 7, Some(&DAYS), 0)?
        .into_iter()
        .map(|value| if value == 7 { 0 } else { value })
        .collect();

    Ok(CompiledCron {
        minutes: parse_field(fields[0], 0, 59, None, 0)?,
        hours: parse_field(fields[1], 0, 23, None, 0)?,
        days_of_month: parse_field(fields[2], 1, 31, None, 0)?,
        months: parse_field(fields[3], 1, 12, Some(&MONTHS), 1)?,
        days_of_week,
        dom_restricted: fields[2] != "*",
        dow_restricted: fields[4] != "*",
        expression: trimmed.to_string(),
    })
}

fn offset_at(ms: i64, fixed: i64, offset_for: Option<&dyn Fn(i64) -> i64>) -> i64 {
    match offset_for {
        Some(f) => f(ms),
        None => fixed,
    }
}

fn day_matches(cron: &CompiledCron, year: i64, month: i64, day: i64) -> bool {
    if !cron.months.contains(&month) {
        return false;
    }
    let weekday = weekday_of(year, month, day);
    let dom_hit = cron.days_of_month.contains(&day);
    let dow_hit = cron.days_of_week.contains(&weekday);
    if cron.dom_restricted && cron.dow_restricted {
        return dom_hit || dow_hit;
    }
    dom_hit && dow_hit
}

/// The first matching time strictly after `from`. Searches up to five years so
/// that a leap-day schedule resolves, then errors rather than looping forever.
pub fn next_run(
    cron: &CompiledCron,
    from: i64,
    fixed_offset: i64,
    offset_for: Option<&dyn Fn(i64) -> i64>,
) -> Result<i64, String> {
    let start = from.div_euclid(60_000) * 60_000 + 60_000;

    for day_offset in 0..=(366 * 5) {
        // Work in the zone's calendar day, not in UTC.
        let probe = start + day_offset * 86_400_000;
        let offset = offset_at(probe, fixed_offset, offset_for);
        let local = probe + offset * 60_000;
        let (year, month, day) = civil_from_days(local.div_euclid(86_400_000));
        if !day_matches(cron, year, month, day) {
            continue;
        }
        for hour in &cron.hours {
            for minute in &cron.minutes {
                let candidate = utc_ms(year, month, day, *hour, *minute, 0) - offset * 60_000;
                if candidate > from {
                    return Ok(candidate);
                }
            }
        }
    }
    Err(format!(
        "no run of \"{}\" within five years",
        cron.expression
    ))
}

pub fn next_run_str(
    expression: &str,
    from: i64,
    fixed_offset: i64,
    offset_for: Option<&dyn Fn(i64) -> i64>,
) -> Result<i64, String> {
    next_run(&parse_cron(expression)?, from, fixed_offset, offset_for)
}

/// The next `count` runs, for a preview list.
pub fn next_runs(
    cron: &CompiledCron,
    from: i64,
    count: usize,
    fixed_offset: i64,
    offset_for: Option<&dyn Fn(i64) -> i64>,
) -> Result<Vec<i64>, String> {
    let mut runs = Vec::new();
    let mut cursor = from;
    for _ in 0..count {
        cursor = next_run(cron, cursor, fixed_offset, offset_for)?;
        runs.push(cursor);
    }
    Ok(runs)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CatchUp {
    pub due: Vec<i64>,
    /// Runs dropped because the device was off longer than the missed-run limit.
    pub dropped: usize,
    pub next: i64,
}

/// Runs that should fire now, after the device was asleep. A capped catch-up is
/// deliberate: an app that missed a week of a five-minute job should not launch
/// two thousand copies at once.
pub fn catch_up(
    cron: &CompiledCron,
    last_check: i64,
    now: i64,
    limit: usize,
    fixed_offset: i64,
    offset_for: Option<&dyn Fn(i64) -> i64>,
) -> Result<CatchUp, String> {
    let mut due = Vec::new();
    let mut dropped = 0usize;
    let mut cursor = last_check;
    loop {
        let run = next_run(cron, cursor, fixed_offset, offset_for)?;
        if run > now {
            return Ok(CatchUp {
                due,
                dropped,
                next: run,
            });
        }
        if due.len() < limit {
            due.push(run);
        } else {
            dropped += 1;
        }
        cursor = run;
    }
}

/// True when a run time falls on the schedule (used by the tests and by sync).
pub fn matches(
    cron: &CompiledCron,
    at: i64,
    fixed_offset: i64,
    offset_for: Option<&dyn Fn(i64) -> i64>,
) -> bool {
    let offset = offset_at(at, fixed_offset, offset_for);
    let local = at + offset * 60_000;
    let (year, month, day) = civil_from_days(local.div_euclid(86_400_000));
    if !day_matches(cron, year, month, day) {
        return false;
    }
    let minute_of_day = local.div_euclid(60_000).rem_euclid(1440);
    let hour = minute_of_day / 60;
    let minute = minute_of_day % 60;
    cron.hours.contains(&hour) && cron.minutes.contains(&minute)
}

fn iso(ms: i64) -> String {
    let (y, m, d) = civil_from_days(ms.div_euclid(86_400_000));
    let minute_of_day = ms.div_euclid(60_000).rem_euclid(1440);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}",
        minute_of_day / 60,
        minute_of_day % 60
    )
}

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn weekday_of(y: i64, m: i64, d: i64) -> i64 {
    ((days_from_civil(y, m, d) + 4) % 7 + 7) % 7
}

fn utc_ms(y: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> i64 {
    let mm = month - 1;
    let y = y + mm.div_euclid(12);
    let m = mm.rem_euclid(12) + 1;
    days_from_civil(y, m, day) * 86_400_000
        + hour * 3_600_000
        + minute * 60_000
        + second * 1000
}

fn utc(y: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
    utc_ms(y, month, day, hour, minute, 0)
}

pub struct SchedulerApp;

impl crate::AppFeature for SchedulerApp {
    fn id(&self) -> u32 {
        8
    }
    fn key(&self) -> &'static str {
        "scheduler"
    }
    fn name(&self) -> &'static str {
        "Scheduler"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &["parseCron", "nextRun", "nextRuns", "catchUp", "matches"]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Computes run times; the host wakes the process and holds the zone data."
    }
    fn run(&self, c: &mut Checks) {
        let quarter = parse_cron("*/15 * * * *").unwrap();
        c.eq_str(
            "a step expands to its minutes",
            &quarter.minutes.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "0,15,30,45",
        );
        c.eq_usize("a star expands to the whole range", quarter.hours.len(), 24);

        let start = utc(2026, 1, 1, 0, 7);
        c.eq_str(
            "the next quarter hour is found",
            &iso(next_run(&quarter, start, 0, None).unwrap()),
            "2026-01-01T00:15",
        );
        let runs = next_runs(&quarter, start, 3, 0, None).unwrap();
        c.eq_str(
            "runs are consecutive",
            &runs.iter().map(|ms| iso(*ms)).collect::<Vec<_>>().join(","),
            "2026-01-01T00:15,2026-01-01T00:30,2026-01-01T00:45",
        );

        // Daily at 02:30, and a weekday-only morning job.
        c.eq_str(
            "a fixed daily time is found",
            &iso(next_run_str("30 2 * * *", start, 0, None).unwrap()),
            "2026-01-01T02:30",
        );
        c.eq_str(
            "a weekend is skipped for a weekday job",
            &iso(next_run_str("0 9 * * 1-5", utc(2026, 1, 2, 10, 0), 0, None).unwrap()),
            "2026-01-05T09:00",
        );

        // The day-of-month / day-of-week OR rule.
        let first_or_monday = parse_cron("0 0 1 * 1").unwrap();
        c.ok(
            "both day fields are marked restricted",
            first_or_monday.dom_restricted && first_or_monday.dow_restricted,
        );
        c.eq_str(
            "a Monday satisfies the OR rule",
            &iso(next_run(&first_or_monday, utc(2026, 1, 2, 0, 0), 0, None).unwrap()),
            "2026-01-05T00:00",
        );
        c.eq_str(
            "and so does the following Monday",
            &iso(next_run(&first_or_monday, utc(2026, 1, 6, 0, 0), 0, None).unwrap()),
            "2026-01-12T00:00",
        );

        // Names are accepted.
        let named = parse_cron("0 6 * jan-mar mon").unwrap();
        c.eq_str(
            "month names expand",
            &named.months.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "1,2,3",
        );
        c.eq_str(
            "weekday names expand",
            &named.days_of_week.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "1",
        );
        c.eq_str(
            "a named schedule runs in the new year",
            &iso(next_run(&named, utc(2025, 12, 31, 0, 0), 0, None).unwrap()),
            "2026-01-05T06:00",
        );

        // Leap day needs a multi-year search.
        c.eq_str(
            "the next leap day is found",
            &iso(next_run_str("0 0 29 2 *", utc(2026, 1, 1, 0, 0), 0, None).unwrap()),
            "2028-02-29T00:00",
        );

        // A zone offset shifts the wall clock, which is the whole point.
        c.eq_str(
            "a +02:00 zone runs at 07:00 UTC",
            &iso(next_run_str("0 9 * * *", utc(2026, 1, 1, 0, 0), 120, None).unwrap()),
            "2026-01-01T07:00",
        );

        // DST: a host offset function is consulted per candidate day.
        let summer = |ms: i64| -> i64 {
            if unixtime_month(ms) >= 3 {
                120
            } else {
                60
            }
        };
        let dst_runs = next_runs(
            &parse_cron("0 9 * * *").unwrap(),
            utc(2026, 3, 28, 12, 0),
            3,
            0,
            Some(&summer),
        )
        .unwrap();
        c.eq_str(
            "a +01:00 day still follows the host offset",
            &dst_runs.iter().map(|ms| iso(*ms)).collect::<Vec<_>>().join(","),
            "2026-03-29T08:00,2026-03-30T08:00,2026-03-31T08:00",
        );
        c.eq_str(
            "the same schedule shifts when the host reports +02:00",
            &iso(next_run_str("0 9 * * *", utc(2026, 4, 1, 0, 0), 0, Some(&summer)).unwrap()),
            "2026-04-01T07:00",
        );

        // matches agrees with nextRun.
        let run = next_run(&quarter, start, 0, None).unwrap();
        c.ok(
            "a computed run matches the schedule",
            matches(&quarter, run, 0, None),
        );
        c.ok(
            "the minute after does not",
            !matches(&quarter, run + 60_000, 0, None),
        );

        // Catch-up is capped.
        let hourly = parse_cron("0 * * * *").unwrap();
        let missed = catch_up(
            &hourly,
            utc(2026, 1, 1, 0, 0),
            utc(2026, 1, 1, 5, 30),
            3,
            0,
            None,
        )
        .unwrap();
        c.eq_usize("catch-up stops at the limit", missed.due.len(), 3);
        c.eq_usize("runs beyond the limit are counted as dropped", missed.dropped, 2);
        c.eq_str(
            "the next future run is still reported",
            &iso(missed.next),
            "2026-01-01T06:00",
        );
        c.eq_usize(
            "nothing is due before the next run",
            catch_up(
                &hourly,
                utc(2026, 1, 1, 0, 0),
                utc(2026, 1, 1, 0, 30),
                10,
                0,
                None,
            )
            .unwrap()
            .due
            .len(),
            0,
        );

        // Malformed input fails loudly.
        c.ok(
            "a four-field expression is rejected",
            parse_cron("* * * *").is_err(),
        );
        c.ok(
            "an out-of-range minute is rejected",
            parse_cron("60 * * * *").is_err(),
        );
        c.ok(
            "day zero is rejected",
            parse_cron("0 0 0 * *").is_err(),
        );
        c.ok(
            "an unknown weekday name is rejected",
            parse_cron("* * * * funday").is_err(),
        );
        c.ok(
            "a zero step is rejected",
            parse_cron("*/0 * * * *").is_err(),
        );
        c.ok(
            "an impossible date is reported, not looped forever",
            next_run_str("0 0 30 2 *", utc(2026, 1, 1, 0, 0), 0, None).is_err(),
        );
    }
}

/// UTC month (0-based) of a timestamp, for the host-offset simulation.
fn unixtime_month(ms: i64) -> i64 {
    let (_, m, _) = civil_from_days(ms.div_euclid(86_400_000));
    m - 1
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::SchedulerApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
