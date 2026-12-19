//! Pace arithmetic: the even-pace mark, the forecast and the run-out time.
//!
//! A port of `pace`, `active_ms`, `add_active_ms`, `ends_at_ms` and `track_weekend` from the Plasma
//! widget's `usage.py`. The weekly window counts weekday time only (Mon 00:00 to Fri 24:00 in the
//! given time zone); the 5-hour session counts plain clock time. Times are epoch milliseconds as
//! `f64`, like the Python original, so fractional run-out times survive.
//!
//! Every function takes the time zone, so the tests can pin one; the app passes `chrono::Local`.

use chrono::{
    DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, Offset, TimeZone,
};
use serde_json::{json, Map, Value};

pub const SESSION_MS: f64 = 5.0 * 3600.0 * 1000.0;
pub const WEEK_MS: f64 = 7.0 * 86400.0 * 1000.0;
/// Reset times this close are the same window (the API's are slightly off).
pub const SAME_RESET_MS: f64 = 10.0 * 60.0 * 1000.0;
/// No forecast in the first tenth of the window, where it is noise.
pub const MIN_ELAPSED: f64 = 0.1;

/// Where the average pace leads, for one window.
#[derive(Debug, Clone, PartialEq)]
pub struct Forecast {
    /// Percent used at the end of the counting time, at the average pace so far.
    pub projected: f64,
    /// When the limit is reached at this pace, if before the reset.
    pub runs_out_at_ms: Option<f64>,
    /// Counting time between running out and the reset (0 when it does not run out).
    pub early_ms: f64,
    /// Counting time in the whole window.
    pub active_ms: f64,
    /// The last moment of counting time: the reset, or the end of Friday for a weekend reset.
    pub ends_at_ms: f64,
}

/// A local wall-clock time as epoch ms. Like Python's `datetime(...).timestamp()` (fold=0): an
/// ambiguous time takes its first occurrence, a time in a daylight-saving gap takes the offset from
/// before the gap.
pub fn local_ms<Tz: TimeZone>(tz: &Tz, naive: NaiveDateTime) -> f64 {
    match tz.from_local_datetime(&naive) {
        LocalResult::Single(t) | LocalResult::Ambiguous(t, _) => t.timestamp_millis() as f64,
        LocalResult::None => {
            // Offset in force before the gap: try a day earlier, then a few hours earlier.
            let before = [Duration::hours(24), Duration::hours(6), Duration::hours(3)]
                .iter()
                .find_map(|back| tz.from_local_datetime(&(naive - *back)).earliest())
                .map(|t| t.offset().fix().local_minus_utc() as i64)
                .unwrap_or(0);
            (naive.and_utc().timestamp_millis() - before * 1000) as f64
        }
    }
}

pub fn local_date<Tz: TimeZone>(tz: &Tz, ms: f64) -> NaiveDate {
    let utc = DateTime::from_timestamp_millis(ms.floor() as i64).unwrap_or_default();
    utc.with_timezone(tz).date_naive()
}

pub fn midnight_ms<Tz: TimeZone>(tz: &Tz, day: NaiveDate) -> f64 {
    local_ms(tz, day.and_hms_opt(0, 0, 0).expect("midnight exists"))
}

fn is_weekday(day: NaiveDate) -> bool {
    day.weekday().num_days_from_monday() < 5
}

fn next_day(day: NaiveDate) -> NaiveDate {
    day.succ_opt().expect("date in range")
}

/// Milliseconds between a and b that count: weekday time, or all of it when `weekdays` is false.
pub fn active_ms<Tz: TimeZone>(tz: &Tz, a: f64, b: f64, weekdays: bool) -> f64 {
    if b <= a {
        return 0.0;
    }
    if !weekdays {
        return b - a;
    }
    let mut total = 0.0;
    let mut day = local_date(tz, a);
    while midnight_ms(tz, day) < b {
        if is_weekday(day) {
            let end = b.min(midnight_ms(tz, next_day(day)));
            let begin = a.max(midnight_ms(tz, day));
            total += (end - begin).max(0.0);
        }
        day = next_day(day);
    }
    total
}

/// The moment when `ms` more counting time has passed after t, skipping weekends.
pub fn add_active_ms<Tz: TimeZone>(tz: &Tz, t: f64, ms: f64, weekdays: bool) -> f64 {
    if !weekdays {
        return t + ms;
    }
    let mut ms = ms;
    let mut day = local_date(tz, t);
    // A guard against a non-finite input; real inputs end within a few weeks.
    for _ in 0..100_000 {
        if is_weekday(day) {
            let begin = t.max(midnight_ms(tz, day));
            let room = midnight_ms(tz, next_day(day)) - begin;
            if ms <= room {
                return begin + ms;
            }
            ms -= room.max(0.0);
        }
        day = next_day(day);
    }
    f64::INFINITY
}

/// The last moment of counting time before the reset (a Saturday reset: Saturday 00:00).
pub fn ends_at_ms<Tz: TimeZone>(tz: &Tz, reset: f64, weekdays: bool) -> f64 {
    if !weekdays {
        return reset;
    }
    let mut t = reset;
    loop {
        let day = local_date(tz, t - 1.0);
        if is_weekday(day) {
            return t;
        }
        t = midnight_ms(tz, day);
    }
}

/// (evenUsed, forecast) for one window, or (None, None) once it has reset or when unknown.
///
/// evenUsed: percent used if usage were spread evenly over the counting time, starting from what was
/// already used at weekends (`weekend_used`). forecast: where the average weekday pace leads.
pub fn pace<Tz: TimeZone>(
    tz: &Tz,
    used: Option<f64>,
    resets_at: Option<f64>,
    length_ms: f64,
    weekdays: bool,
    weekend_used: f64,
    now: f64,
) -> (Option<f64>, Option<Forecast>) {
    let (Some(used), Some(resets_at)) = (used, resets_at) else {
        return (None, None);
    };
    if resets_at <= now {
        return (None, None);
    }
    let start = resets_at - length_ms;
    let total = active_ms(tz, start, resets_at, weekdays);
    if total <= 0.0 {
        return (None, None);
    }
    let w = if weekdays {
        weekend_used.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let elapsed = active_ms(tz, start, now.min(resets_at), weekdays);
    let even = w + (100.0 - w) * elapsed / total;
    if elapsed / total < MIN_ELAPSED {
        return (Some(even), None);
    }
    let rate = (used - w).max(0.0) / elapsed; // percent per counting millisecond
    let projected = used + rate * (total - elapsed);
    let runs_out = if used >= 100.0 {
        Some(now)
    } else if projected > 100.0 {
        Some(add_active_ms(tz, now, (100.0 - used) / rate, weekdays))
    } else {
        None
    };
    let early_ms = runs_out.map_or(0.0, |r| active_ms(tz, r, resets_at, weekdays));
    (
        Some(even),
        Some(Forecast {
            projected,
            runs_out_at_ms: runs_out,
            early_ms,
            active_ms: total,
            ends_at_ms: ends_at_ms(tz, resets_at, weekdays),
        }),
    )
}

/// A JSON number (not a bool), as f64.
pub fn number(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64)
}

/// Percent of the weekly figure that was used on weekends; keeps its record in `state["weekly"]`.
///
/// The reading alone can't say when the use happened, so each new reading's increase is split by how
/// much of the time since the previous reading was weekend. With no record at all (first run, mid
/// window) the past is unknown: start at 0 and don't split. Returns (weekend_used, changed).
pub fn track_weekend<Tz: TimeZone>(
    tz: &Tz,
    state: &mut Map<String, Value>,
    used: Option<f64>,
    reset: Option<f64>,
    fetched_at: Option<f64>,
) -> (f64, bool) {
    let (Some(used), Some(reset), Some(fetched_at)) = (used, reset, fetched_at) else {
        return (0.0, false);
    };
    let old = state
        .get("weekly")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let old_reset = number(old.get("resetsAtMs"));
    let at = number(old.get("atMs"));
    let before = number(old.get("used"));
    let weekend = number(old.get("weekendUsed"));

    let record = match (old_reset, at, before) {
        (Some(old_reset), Some(at), Some(before)) => {
            let new_window = (reset - old_reset).abs() > SAME_RESET_MS;
            let (at, before, weekend) = if new_window {
                // Everything since the window began counts, split the same way.
                (reset - WEEK_MS, 0.0, Some(0.0))
            } else {
                (at, before, weekend)
            };
            let mut weekend = weekend.unwrap_or(0.0).max(0.0).min(before);
            if fetched_at <= at {
                // Nothing newer than the record.
                return (if new_window { 0.0 } else { weekend }, false);
            }
            if used >= before {
                let weekend_share = 1.0 - active_ms(tz, at, fetched_at, true) / (fetched_at - at);
                weekend += (used - before) * weekend_share;
            }
            // A figure that went down: take it as it is and keep the weekend part within it.
            weekend = weekend.min(used);
            json!({"resetsAtMs": reset, "atMs": fetched_at, "used": used, "weekendUsed": weekend})
        }
        _ => json!({"resetsAtMs": reset, "atMs": fetched_at, "used": used, "weekendUsed": 0.0}),
    };
    let weekend_used = number(record.get("weekendUsed")).unwrap_or(0.0);
    let changed = !same_record(state.get("weekly"), &record);
    state.insert("weekly".into(), record);
    (weekend_used, changed)
}

/// Records compare by value: 10 and 10.0 are the same number.
fn same_record(old: Option<&Value>, new: &Value) -> bool {
    let (Some(old), Some(new)) = (old.and_then(Value::as_object), new.as_object()) else {
        return false;
    };
    old.len() == new.len()
        && new.iter().all(
            |(k, v)| match (old.get(k).and_then(Value::as_f64), v.as_f64()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
        )
}
