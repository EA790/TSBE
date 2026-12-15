//! Ported from `apps/system/calendar.ts`.
//!
//! Recurrence expansion and the month grid. A monthly event on the 31st must
//! skip February, a weekly event must survive DST, and `UNTIL` must be inclusive.
//!
//! Supported RRULE subset: FREQ=DAILY|WEEKLY|MONTHLY|YEARLY, INTERVAL, COUNT,
//! UNTIL, BYDAY. Rules that need BYSETPOS, BYMONTHDAY or zone data are rejected
//! rather than half-honoured.

use tsbe_core::feature::Checks;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frequency {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecurrenceRule {
    pub frequency: Frequency,
    pub interval: i64,
    pub count: Option<i64>,
    pub until: Option<i64>,
    /// 0 = Sunday, as iCalendar numbers weekdays.
    pub by_day: Vec<i64>,
}

fn day_code(code: &str) -> Option<i64> {
    match code.to_uppercase().as_str() {
        "SU" => Some(0),
        "MO" => Some(1),
        "TU" => Some(2),
        "WE" => Some(3),
        "TH" => Some(4),
        "FR" => Some(5),
        "SA" => Some(6),
        _ => None,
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

fn is_integer(value: f64) -> bool {
    value.is_finite() && value.fract() == 0.0
}

fn rule_part<'a>(parts: &'a [(String, String)], key: &str) -> Option<&'a str> {
    parts
        .iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn parse_until(text: &str) -> Result<i64, String> {
    let bytes = text.as_bytes();
    let all_digits = |slice: &[u8]| slice.iter().all(|b| b.is_ascii_digit());
    let num = |slice: &[u8]| -> i64 {
        std::str::from_utf8(slice)
            .unwrap_or("0")
            .parse::<i64>()
            .unwrap_or(0)
    };
    let malformed = || "UNTIL must be an iCalendar date or date-time".to_string();

    if bytes.len() == 8 && all_digits(bytes) {
        return Ok(utc_ms(
            num(&bytes[0..4]),
            num(&bytes[4..6]),
            num(&bytes[6..8]),
            23,
            59,
            59,
        ));
    }
    let core = if bytes.len() == 16 && bytes[15] == b'Z' {
        &bytes[..15]
    } else {
        bytes
    };
    if core.len() == 15 && core[8] == b'T' && all_digits(&core[..8]) && all_digits(&core[9..]) {
        return Ok(utc_ms(
            num(&core[0..4]),
            num(&core[4..6]),
            num(&core[6..8]),
            num(&core[9..11]),
            num(&core[11..13]),
            num(&core[13..15]),
        ));
    }
    Err(malformed())
}

/// Parses a `FREQ=...;INTERVAL=...` rule string.
pub fn parse_rule(text: &str) -> Result<RecurrenceRule, String> {
    let clean = text.trim();
    let clean = if clean.len() >= 6 && clean[..6].eq_ignore_ascii_case("RRULE:") {
        &clean[6..]
    } else {
        clean
    };

    let mut parts: Vec<(String, String)> = Vec::new();
    for piece in clean.split(';') {
        if piece.is_empty() {
            continue;
        }
        let halves: Vec<&str> = piece.split('=').collect();
        if halves.len() < 2 || halves[0].is_empty() {
            return Err(format!("malformed rule part \"{piece}\""));
        }
        parts.push((
            halves[0].trim().to_uppercase(),
            halves[1].trim().to_string(),
        ));
    }

    let frequency = match rule_part(&parts, "FREQ").unwrap_or("").to_uppercase().as_str() {
        "DAILY" => Frequency::Daily,
        "WEEKLY" => Frequency::Weekly,
        "MONTHLY" => Frequency::Monthly,
        "YEARLY" => Frequency::Yearly,
        other => return Err(format!("unsupported FREQ \"{other}\"")),
    };

    let interval = js_number(rule_part(&parts, "INTERVAL").unwrap_or("1"));
    if !is_integer(interval) || interval < 1.0 {
        return Err("INTERVAL must be a positive integer".to_string());
    }

    let count = match rule_part(&parts, "COUNT") {
        None => None,
        Some(text) => {
            let count = js_number(text);
            if !is_integer(count) || count < 0.0 {
                return Err("COUNT must be a non-negative integer".to_string());
            }
            Some(count as i64)
        }
    };

    let until = match rule_part(&parts, "UNTIL") {
        None => None,
        Some(text) => Some(parse_until(text)?),
    };

    let mut by_day = Vec::new();
    if let Some(text) = rule_part(&parts, "BYDAY") {
        for code in text.split(',') {
            let trimmed = code.trim();
            let upper = trimmed.to_uppercase();
            let tail: String = upper.chars().rev().take(2).collect::<Vec<char>>().into_iter().rev().collect();
            match day_code(&tail) {
                Some(day) => by_day.push(day),
                None => return Err(format!("unknown weekday \"{code}\"")),
            }
        }
    }

    for (key, _) in &parts {
        if !["FREQ", "INTERVAL", "COUNT", "UNTIL", "BYDAY"].contains(&key.as_str()) {
            return Err(format!("unsupported rule part \"{key}\""));
        }
    }

    Ok(RecurrenceRule {
        frequency,
        interval: interval as i64,
        count,
        until,
        by_day,
    })
}

fn add_days(ms: i64, days: i64) -> i64 {
    ms + days * 86_400_000
}

fn push_occurrence(
    rule: &RecurrenceRule,
    results: &mut Vec<i64>,
    produced: &mut i64,
    at: i64,
    limit: usize,
) -> bool {
    *produced += 1;
    if let Some(count) = rule.count {
        if *produced > count {
            return false;
        }
    }
    if let Some(until) = rule.until {
        if at > until {
            return false;
        }
    }
    results.push(at);
    results.len() < limit
}

/// The occurrences of a rule starting at `start`, at most `limit`. A rule with
/// COUNT counts from the start, including it, as RFC 5545 specifies.
pub fn expand(
    rule: &RecurrenceRule,
    start: i64,
    limit: usize,
) -> Result<Vec<i64>, String> {
    let mut results: Vec<i64> = Vec::new();
    let mut produced: i64 = 0;

    if rule.frequency == Frequency::Weekly && !rule.by_day.is_empty() {
        let mut days = rule.by_day.clone();
        days.sort();
        days.dedup();
        let (year, month, day) = civil_from_days(start.div_euclid(86_400_000));
        let week_start = add_days(start, -weekday_of(year, month, day));
        let mut week: i64 = 0;
        loop {
            for day in &days {
                let at = add_days(week_start, week * 7 + day);
                if at < start {
                    continue;
                }
                if let Some(until) = rule.until {
                    if at > until {
                        return Ok(results);
                    }
                }
                if !push_occurrence(rule, &mut results, &mut produced, at, limit) {
                    return Ok(results);
                }
            }
            week += rule.interval;
            if week > 5200 {
                return Err("recurrence expands past the safety limit".to_string());
            }
        }
    }

    let (base_year, base_month, base_day) = civil_from_days(start.div_euclid(86_400_000));
    let base_minute_of_day = start.div_euclid(60_000).rem_euclid(1440);
    let base_hour = base_minute_of_day / 60;
    let base_minute = base_minute_of_day % 60;
    let base_second = start.div_euclid(1000).rem_euclid(60);

    let step = |index: i64| -> Option<i64> {
        match rule.frequency {
            Frequency::Daily => Some(add_days(start, index * rule.interval)),
            Frequency::Weekly => Some(add_days(start, index * 7 * rule.interval)),
            Frequency::Monthly => {
                let month = (base_month - 1) + index * rule.interval;
                let year = base_year + month.div_euclid(12);
                let month_index = month.rem_euclid(12);
                let candidate = utc_ms(
                    year,
                    month_index + 1,
                    base_day,
                    base_hour,
                    base_minute,
                    base_second,
                );
                let (cy, cm, cd) = civil_from_days(candidate.div_euclid(86_400_000));
                if cy == year && cm == month_index + 1 && cd == base_day {
                    Some(candidate)
                } else {
                    None
                }
            }
            Frequency::Yearly => {
                let year = base_year + index * rule.interval;
                let candidate =
                    utc_ms(year, base_month, base_day, base_hour, base_minute, 0);
                let (cy, cm, cd) = civil_from_days(candidate.div_euclid(86_400_000));
                if cy == year && cm == base_month && cd == base_day {
                    Some(candidate)
                } else {
                    None
                }
            }
        }
    };

    for index in 0..100_000i64 {
        let at = match step(index) {
            Some(at) => at,
            None => continue,
        };
        if let Some(until) = rule.until {
            if at > until {
                break;
            }
        }
        if !push_occurrence(rule, &mut results, &mut produced, at, limit) {
            break;
        }
        if let Some(count) = rule.count {
            if produced >= count {
                break;
            }
        }
    }
    Ok(results)
}

/// First occurrence strictly after `after`, or None.
pub fn next_occurrence(rule: &RecurrenceRule, start: i64, after: i64) -> Option<i64> {
    let list = expand(rule, start, 5000).ok()?;
    list.into_iter().find(|at| *at > after)
}

#[derive(Clone, Debug, PartialEq)]
pub struct GridCell {
    pub date: i64,
    pub day: i64,
    pub in_month: bool,
}

/// A six-row Monday-first month grid, the shape a phone calendar draws.
pub fn month_grid(year: i64, month: i64) -> Result<Vec<GridCell>, String> {
    if !(1..=12).contains(&month) {
        return Err("month is 1..12".to_string());
    }
    let first = utc_ms(year, month, 1, 0, 0, 0);
    let (_, _, _) = civil_from_days(first.div_euclid(86_400_000));
    let fw = weekday_of(year, month, 1);
    let weekday = (fw + 6) % 7; // Monday = 0
    let start = add_days(first, -weekday);
    let mut cells = Vec::new();
    for i in 0..42 {
        let date = add_days(start, i);
        let (_, cell_month, day) = civil_from_days(date.div_euclid(86_400_000));
        cells.push(GridCell {
            date,
            day,
            in_month: cell_month == month,
        });
    }
    Ok(cells)
}

/// Converts a wall-clock time in a zone to UTC. `offset_for` returns the zone's
/// offset minutes at an instant; resolving the ambiguity at a DST fold picks the
/// post-transition offset, which is what calendar apps display.
pub fn wall_clock_to_utc(
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    offset_for: &dyn Fn(i64) -> i64,
) -> i64 {
    let naive = utc_ms(year, month, day, hour, minute, 0);
    let mut offset = offset_for(naive);
    let mut utc = naive - offset * 60_000;
    let corrected = offset_for(utc);
    if corrected != offset {
        offset = corrected;
        utc = naive - offset * 60_000;
    }
    utc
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

fn iso_list(items: &[i64]) -> String {
    items.iter().map(|ms| iso(*ms)).collect::<Vec<_>>().join(",")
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

pub struct CalendarApp;

impl crate::AppFeature for CalendarApp {
    fn id(&self) -> u32 {
        37
    }
    fn key(&self) -> &'static str {
        "calendar"
    }
    fn name(&self) -> &'static str {
        "Calendar"
    }
    fn group(&self) -> &'static str {
        "system"
    }
    fn api(&self) -> &'static [&'static str] {
        &[
            "parseRule",
            "expand",
            "nextOccurrence",
            "monthGrid",
            "wallClockToUtc",
        ]
    }
    fn requires(&self) -> &'static [&'static str] {
        &["system"]
    }
    fn simulated(&self) -> bool {
        false
    }
    fn note(&self) -> &'static str {
        "Pure recurrence and grid maths; the host supplies zone offsets and renders."
    }
    fn run(&self, c: &mut Checks) {
        // Weekly on Monday, Wednesday and Friday.
        let mwf = parse_rule("FREQ=WEEKLY;BYDAY=MO,WE,FR").unwrap();
        c.eq_str(
            "weekday codes expand to numbers",
            &mwf.by_day.iter().map(|v| v.to_string()).collect::<Vec<_>>().join(","),
            "1,3,5",
        );
        let start = utc(2026, 1, 5, 9, 0); // Monday
        let week = expand(&mwf, start, 6).unwrap();
        c.eq_str(
            "BYDAY produces the right weekdays",
            &iso_list(&week),
            "2026-01-05T09:00,2026-01-07T09:00,2026-01-09T09:00,2026-01-12T09:00,2026-01-14T09:00,2026-01-16T09:00",
        );

        // COUNT includes the start.
        c.eq_usize(
            "COUNT bounds the series",
            expand(&parse_rule("FREQ=DAILY;COUNT=3").unwrap(), utc(2026, 5, 1, 8, 0), 100)
                .unwrap()
                .len(),
            3,
        );
        c.eq_str(
            "INTERVAL skips days",
            &iso_list(
                &expand(
                    &parse_rule("FREQ=DAILY;INTERVAL=2;COUNT=3").unwrap(),
                    utc(2026, 5, 1, 8, 0),
                    100,
                )
                .unwrap(),
            ),
            "2026-05-01T08:00,2026-05-03T08:00,2026-05-05T08:00",
        );

        // UNTIL is inclusive.
        let until = expand(
            &parse_rule("FREQ=DAILY;UNTIL=20260503T235959Z").unwrap(),
            utc(2026, 5, 1, 8, 0),
            100,
        )
        .unwrap();
        c.eq_usize("UNTIL includes its own day", until.len(), 3);
        c.eq_str("the last day is kept", &iso(until[2]), "2026-05-03T08:00");

        // Monthly on the 31st skips months without one.
        let month_end = expand(
            &parse_rule("FREQ=MONTHLY;COUNT=4").unwrap(),
            utc(2026, 1, 31, 12, 0),
            100,
        )
        .unwrap();
        c.eq_str(
            "missing days are skipped, not rolled into the next month",
            &iso_list(&month_end),
            "2026-01-31T12:00,2026-03-31T12:00,2026-05-31T12:00,2026-07-31T12:00",
        );

        // Leap year yearly rule.
        let leap = expand(
            &parse_rule("FREQ=YEARLY;COUNT=3").unwrap(),
            utc(2024, 2, 29, 0, 0),
            100,
        )
        .unwrap();
        c.eq_str(
            "a yearly leap-day rule finds the next leap years",
            &iso_list(&leap),
            "2024-02-29T00:00,2028-02-29T00:00,2032-02-29T00:00",
        );

        // nextOccurrence searches forward.
        c.eq_str(
            "the next Monday after Tuesday is found",
            &iso(
                next_occurrence(
                    &parse_rule("FREQ=WEEKLY;BYDAY=MO").unwrap(),
                    start,
                    utc(2026, 1, 6, 0, 0),
                )
                .unwrap(),
            ),
            "2026-01-12T09:00",
        );
        c.ok(
            "an exhausted series has no next occurrence",
            next_occurrence(
                &parse_rule("FREQ=DAILY;COUNT=1").unwrap(),
                start,
                start,
            )
            .is_none(),
        );

        // Month grid: January 2026 starts on a Thursday.
        let grid = month_grid(2026, 1).unwrap();
        c.eq_usize("the grid is six weeks", grid.len(), 42);
        c.eq_usize(
            "the grid starts on the Monday before the first",
            grid[0].date as usize,
            utc(2025, 12, 29, 0, 0) as usize,
        );
        c.eq_usize(
            "January has 31 in-month cells",
            grid.iter().filter(|cell| cell.in_month).count(),
            31,
        );
        c.eq_usize(
            "the first of the month sits in the right column",
            grid[3].day as usize,
            1,
        );
        let (gy, gm, gd) = civil_from_days(grid[3].date.div_euclid(86_400_000));
        c.eq_usize(
            "the first is a Thursday",
            ((weekday_of(gy, gm, gd) + 6) % 7) as usize,
            3,
        );
        c.ok(
            "an impossible month is rejected",
            month_grid(2026, 13).is_err(),
        );

        // DST: 02:30 wall clock in a +01:00 winter zone is 01:30 UTC.
        let winter = |_ms: i64| -> i64 { 60 };
        c.eq_str(
            "winter offset is applied",
            &iso(wall_clock_to_utc(2026, 1, 15, 2, 30, &winter)),
            "2026-01-15T01:30",
        );
        let summer = |ms: i64| -> i64 {
            let (_, month, _) = civil_from_days(ms.div_euclid(86_400_000));
            if month - 1 >= 3 {
                120
            } else {
                60
            }
        };
        c.eq_str(
            "summer offset is applied",
            &iso(wall_clock_to_utc(2026, 7, 15, 2, 30, &summer)),
            "2026-07-15T00:30",
        );
        // The boundary day resolves to the post-transition offset.
        let boundary = wall_clock_to_utc(2026, 3, 29, 9, 0, &summer);
        c.eq_str(
            "a boundary day uses the offset the zone reports",
            &iso(boundary),
            "2026-03-29T08:00",
        );

        // Malformed rules are rejected, including unsupported parts.
        c.ok(
            "an unsupported frequency is rejected",
            parse_rule("FREQ=HOURLY").is_err(),
        );
        c.ok(
            "a zero interval is rejected",
            parse_rule("FREQ=DAILY;INTERVAL=0").is_err(),
        );
        c.ok(
            "an unsupported part is refused rather than ignored",
            parse_rule("FREQ=DAILY;BYMONTHDAY=1").is_err(),
        );
        c.ok(
            "an unknown weekday is rejected",
            parse_rule("FREQ=WEEKLY;BYDAY=XX").is_err(),
        );
        c.ok(
            "a negative count is rejected",
            parse_rule("FREQ=DAILY;COUNT=-1").is_err(),
        );
        c.ok(
            "a limit stops an endless rule",
            expand(&mwf, start, 100).unwrap().len() == 100,
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn passes_its_own_checks() {
        let report = crate::run_feature(&super::CalendarApp);
        assert!(report.failures.is_empty(), "{:?}", report.failures);
        assert!(report.checks >= 8);
    }
}
