//! The pace arithmetic and weekend tracking, ported from the Plasma widget's tests (test_usage.py).
//! Fixed time zones, no network, no real files.

use chrono::NaiveDate;
use chrono_tz::Tz;
use claude_usage_bar::pace::{
    self, active_ms, add_active_ms, ends_at_ms, track_weekend, SESSION_MS, WEEK_MS,
};
use serde_json::{json, Map, Value};

const H: f64 = 3600.0 * 1000.0;
const KOLKATA: Tz = chrono_tz::Asia::Kolkata;
const CAIRO: Tz = chrono_tz::Africa::Cairo; // Friday 24 Apr 2026 has only 23 hours here

fn at_in(tz: &Tz, y: i32, m: u32, d: u32, hour: u32, minute: u32) -> f64 {
    pace::local_ms(
        tz,
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(hour, minute, 0)
            .unwrap(),
    )
}
fn at(y: i32, m: u32, d: u32, hour: u32, minute: u32) -> f64 {
    at_in(&KOLKATA, y, m, d, hour, minute)
}
fn close(a: f64, b: f64, delta: f64) {
    assert!((a - b).abs() <= delta, "{a} is not within {delta} of {b}");
}
fn weekly(used: f64, reset: f64, now: f64, w: f64) -> (Option<f64>, Option<pace::Forecast>) {
    pace::pace(&KOLKATA, Some(used), Some(reset), WEEK_MS, true, w, now)
}

#[test]
fn owners_case() {
    // Reset Sat 19 Dec 2026 16:30; the weekend before the window (Sat 12 16:30 to Mon) does not count.
    let (reset, now) = (at(2026, 12, 19, 16, 30), at(2026, 12, 16, 15, 14));
    let (even, f) = weekly(37.0, reset, now, 0.0);
    let f = f.unwrap();
    assert_eq!(f.active_ms, 120.0 * H);
    close(
        active_ms(&KOLKATA, reset - WEEK_MS, now, true) / H,
        63.233,
        0.005,
    );
    close(f.projected, 70.2, 0.05);
    close(even.unwrap(), 52.69, 0.05);
    assert_eq!(f.runs_out_at_ms, None);
    assert_eq!(f.early_ms, 0.0);
    assert_eq!(f.ends_at_ms, at(2026, 12, 19, 0, 0)); // the end of Friday
}

#[test]
fn wednesday_window_with_weekend_use() {
    // Wed 16 Dec 12:00 to Wed 23 Dec 12:00: 120 h of weekdays. Now Tue 12:00, 96 h in; 10% used at the weekend.
    let (reset, now) = (at(2026, 12, 23, 12, 0), at(2026, 12, 22, 12, 0));
    let (even, f) = weekly(50.0, reset, now, 10.0);
    let f = f.unwrap();
    assert_eq!(f.active_ms, 120.0 * H);
    close(even.unwrap(), 10.0 + 90.0 * 0.8, 1e-9);
    close(f.projected, 50.0 + 40.0 / 96.0 * 24.0, 1e-9); // only the 40 used on weekdays sets the pace
    assert_eq!(f.ends_at_ms, reset); // a weekday reset ends the window itself
}

#[test]
fn weekend_use_does_not_raise_the_pace() {
    let (reset, now) = (at(2026, 12, 23, 12, 0), at(2026, 12, 22, 12, 0));
    let with_weekend = weekly(50.0, reset, now, 10.0).1.unwrap();
    let without = weekly(50.0, reset, now, 0.0).1.unwrap();
    assert!(with_weekend.projected < without.projected);
}

#[test]
fn now_on_weekend_before_reset() {
    let (reset, now) = (at(2026, 12, 19, 16, 30), at(2026, 12, 19, 12, 0));
    let (even, f) = weekly(80.0, reset, now, 0.0);
    let f = f.unwrap();
    close(even.unwrap(), 100.0, 1e-9);
    close(f.projected, 80.0, 1e-9); // no weekday time is left
    assert_eq!(f.runs_out_at_ms, None);
    assert_eq!(f.early_ms, 0.0);
}

#[test]
fn weekend_in_the_middle_freezes_the_clock() {
    let reset = at(2026, 12, 23, 12, 0);
    let a = weekly(40.0, reset, at(2026, 12, 19, 0, 1), 0.0).0.unwrap();
    let b = weekly(40.0, reset, at(2026, 12, 20, 12, 0), 0.0).0.unwrap();
    close(a, b, 1e-3);
}

#[test]
fn after_reset_there_is_nothing() {
    let reset = at(2026, 12, 19, 16, 30);
    assert_eq!(
        weekly(90.0, reset, at(2026, 12, 20, 10, 0), 0.0),
        (None, None)
    );
    assert_eq!(weekly(90.0, reset, reset, 0.0), (None, None));
}

#[test]
fn run_out_skips_the_weekend() {
    // Fri 18 Dec 18:00 is 54 h in, 60% used: 40% left at 60/54 per hour.
    let (reset, now) = (at(2026, 12, 23, 12, 0), at(2026, 12, 18, 18, 0));
    let f = weekly(60.0, reset, now, 0.0).1.unwrap();
    close(f.projected, 60.0 + 60.0 / 54.0 * 66.0, 1e-9);
    // 36 more weekday hours: 6 h left on Friday, 24 h on Monday, 6 h on Tuesday.
    close(f.runs_out_at_ms.unwrap(), at(2026, 12, 22, 6, 0), 5.0);
    close(f.early_ms, 30.0 * H, 5.0);
}

#[test]
fn run_out_before_a_saturday_reset() {
    let (reset, now) = (at(2026, 12, 19, 16, 30), at(2026, 12, 17, 12, 0)); // 84 h in
    let f = weekly(90.0, reset, now, 0.0).1.unwrap();
    // 10% left at 90/84 per hour is 9.33 h: Thu 12:00 + 9.33 h.
    close(f.runs_out_at_ms.unwrap(), now + 9.333333 * H, 5000.0);
    close(f.early_ms, (120.0 - 84.0 - 9.333333) * H, 5000.0);
}

#[test]
fn used_100() {
    let (reset, now) = (at(2026, 12, 19, 16, 30), at(2026, 12, 17, 12, 0));
    let f = weekly(100.0, reset, now, 0.0).1.unwrap();
    assert_eq!(f.runs_out_at_ms, Some(now));
    assert_eq!(f.early_ms, active_ms(&KOLKATA, now, reset, true));
}

#[test]
fn used_100_during_a_weekend() {
    let (reset, now) = (at(2026, 12, 23, 12, 0), at(2026, 12, 20, 12, 0));
    let f = weekly(100.0, reset, now, 30.0).1.unwrap();
    assert_eq!(f.runs_out_at_ms, Some(now));
    assert_eq!(f.early_ms, 60.0 * H); // Mon 24 + Tue 24 + Wed 12
}

#[test]
fn no_forecast_in_the_first_tenth() {
    let reset = at(2026, 12, 23, 12, 0);
    assert!(weekly(5.0, reset, at(2026, 12, 17, 0, 0), 0.0).1.is_some()); // 12 h of 120 is exactly a tenth
    let (even, f) = weekly(5.0, reset, at(2026, 12, 16, 23, 0), 0.0);
    assert!(f.is_none());
    close(even.unwrap(), 11.0 / 120.0 * 100.0, 1e-9);
}

#[test]
fn unknown_inputs() {
    assert_eq!(
        pace::pace(&KOLKATA, None, Some(1.0), 1.0, true, 0.0, 0.0),
        (None, None)
    );
    assert_eq!(
        pace::pace(&KOLKATA, Some(10.0), None, 1.0, true, 0.0, 0.0),
        (None, None)
    );
}

#[test]
fn session_uses_plain_clock_time() {
    let reset = at(2026, 12, 19, 16, 30); // a Saturday: weekends do not matter for the session
    let now = reset - 2.0 * H; // 3 h of 5 in
    let (even, f) = pace::pace(
        &KOLKATA,
        Some(80.0),
        Some(reset),
        SESSION_MS,
        false,
        99.0,
        now,
    );
    let f = f.unwrap();
    close(even.unwrap(), 60.0, 1e-9);
    close(f.projected, 80.0 + 80.0 / 3.0 * 2.0, 1e-9);
    assert_eq!(f.active_ms, SESSION_MS);
    assert_eq!(f.ends_at_ms, reset);
    close(f.runs_out_at_ms.unwrap(), now + 0.75 * H, 5.0); // 20% more at 80% per 3 h
    close(f.early_ms, 1.25 * H, 5.0);
}

#[test]
fn ends_at() {
    assert_eq!(
        ends_at_ms(&KOLKATA, at(2026, 12, 19, 16, 30), true),
        at(2026, 12, 19, 0, 0)
    ); // Saturday
    assert_eq!(
        ends_at_ms(&KOLKATA, at(2026, 12, 20, 9, 0), true),
        at(2026, 12, 19, 0, 0)
    ); // Sunday
    assert_eq!(
        ends_at_ms(&KOLKATA, at(2026, 12, 21, 0, 0), true),
        at(2026, 12, 19, 0, 0)
    ); // Monday 00:00
    assert_eq!(
        ends_at_ms(&KOLKATA, at(2026, 12, 21, 8, 0), true),
        at(2026, 12, 21, 8, 0)
    );
    assert_eq!(
        ends_at_ms(&KOLKATA, at(2026, 12, 19, 16, 30), false),
        at(2026, 12, 19, 16, 30)
    );
}

// --- Daylight saving ---------------------------------------------------------------------------------

#[test]
fn short_weekday() {
    let c = |d, h| at_in(&CAIRO, 2026, 4, d, h, 0);
    assert_eq!(active_ms(&CAIRO, c(23, 0), c(25, 0), true), 47.0 * H);
    assert_eq!(add_active_ms(&CAIRO, c(23, 0), 47.0 * H, true), c(25, 0));
    assert_eq!(active_ms(&CAIRO, c(25, 0), c(27, 0), true), 0.0);
}

#[test]
fn window_across_the_change() {
    let c = |d, h| at_in(&CAIRO, 2026, 4, d, h, 0);
    let (reset, now) = (c(29, 12), c(27, 12)); // a Wednesday; the window starts 168 real hours earlier
    let start = reset - WEEK_MS; // Wed 22 Apr 11:00 local: the short Friday moved it an hour
    assert_eq!(start, c(22, 11));
    let (even, f) = pace::pace(&CAIRO, Some(30.0), Some(reset), WEEK_MS, true, 0.0, now);
    assert_eq!(f.unwrap().active_ms, 120.0 * H); // 13 + 24 + 23 before the weekend, 24 + 24 + 12 after
    assert_eq!(active_ms(&CAIRO, start, now, true), 72.0 * H);
    close(even.unwrap(), 60.0, 1e-9);
}

// --- Weekend tracking --------------------------------------------------------------------------------

fn reset() -> f64 {
    at(2026, 12, 23, 12, 0) // a Wednesday: the window is Wed 16 Dec 12:00 to Wed 23 Dec 12:00
}
fn record(used: f64, weekend: f64, when: f64, reset_at: f64) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(
        "weekly".into(),
        json!({"resetsAtMs": reset_at, "atMs": when, "used": used, "weekendUsed": weekend}),
    );
    m
}
fn track(state: &mut Map<String, Value>, used: f64, fetched_at: f64, reset_at: f64) -> (f64, bool) {
    track_weekend(
        &KOLKATA,
        state,
        Some(used),
        Some(reset_at),
        Some(fetched_at),
    )
}
fn field(state: &Map<String, Value>, key: &str) -> f64 {
    state["weekly"][key].as_f64().unwrap()
}

#[test]
fn no_record_starts_at_zero_without_splitting() {
    let mut state = Map::new();
    let now = at(2026, 12, 21, 12, 0); // a Sunday: the past is unknown
    assert_eq!(track(&mut state, 30.0, now, reset()), (0.0, true));
    assert_eq!(field(&state, "atMs"), now);
    assert_eq!(field(&state, "used"), 30.0);
    assert_eq!(field(&state, "weekendUsed"), 0.0);
}

#[test]
fn weekday_interval_adds_nothing() {
    let mut state = record(10.0, 2.0, at(2026, 12, 17, 9, 0), reset());
    assert_eq!(
        track(&mut state, 15.0, at(2026, 12, 17, 15, 0), reset()),
        (2.0, true)
    );
    assert_eq!(field(&state, "used"), 15.0);
}

#[test]
fn weekend_interval_adds_all() {
    let mut state = record(10.0, 2.0, at(2026, 12, 19, 8, 0), reset());
    let (w, changed) = track(&mut state, 15.0, at(2026, 12, 20, 20, 0), reset());
    assert!(changed);
    close(w, 7.0, 1e-9);
}

#[test]
fn mixed_interval_is_split() {
    // Fri 18 Dec 12:00 to Sat 19 Dec 12:00: half of it is weekend.
    let mut state = record(10.0, 0.0, at(2026, 12, 18, 12, 0), reset());
    close(
        track(&mut state, 20.0, at(2026, 12, 19, 12, 0), reset()).0,
        5.0,
        1e-9,
    );
}

#[test]
fn interval_across_a_whole_weekend() {
    // Fri 18:00 to Mon 06:00 is 60 h, 48 of them weekend.
    let mut state = record(10.0, 0.0, at(2026, 12, 18, 18, 0), reset());
    close(
        track(&mut state, 20.0, at(2026, 12, 21, 6, 0), reset()).0,
        8.0,
        1e-9,
    );
}

#[test]
fn no_newer_reading_changes_nothing() {
    let mut state = record(10.0, 2.0, at(2026, 12, 19, 8, 0), reset());
    let saved = state.clone();
    assert_eq!(
        track(&mut state, 10.0, at(2026, 12, 19, 8, 0), reset()),
        (2.0, false)
    );
    assert_eq!(
        track(&mut state, 12.0, at(2026, 12, 19, 7, 0), reset()),
        (2.0, false)
    );
    assert_eq!(state, saved);
}

#[test]
fn a_newer_reading_with_the_same_figure_moves_the_time_only() {
    let mut state = record(10.0, 2.0, at(2026, 12, 17, 8, 0), reset());
    assert_eq!(
        track(&mut state, 10.0, at(2026, 12, 17, 9, 0), reset()),
        (2.0, true)
    );
    assert_eq!(field(&state, "atMs"), at(2026, 12, 17, 9, 0));
}

#[test]
fn figure_goes_down() {
    let mut state = record(40.0, 25.0, at(2026, 12, 19, 8, 0), reset());
    assert_eq!(
        track(&mut state, 20.0, at(2026, 12, 19, 9, 0), reset()),
        (20.0, true)
    );
    assert_eq!(field(&state, "used"), 20.0);
    // ...and later use is measured from the new figure.
    close(
        track(&mut state, 24.0, at(2026, 12, 19, 10, 0), reset()).0,
        24.0,
        1e-9,
    );
}

#[test]
fn figure_goes_down_below_the_weekend_part_only_when_needed() {
    let mut state = record(40.0, 5.0, at(2026, 12, 19, 8, 0), reset());
    assert_eq!(
        track(&mut state, 30.0, at(2026, 12, 19, 9, 0), reset()).0,
        5.0
    );
}

#[test]
fn new_window_counts_from_its_start() {
    // The old window ended Wed 16 Dec 12:00. First reading of the next one: Fri 18 Dec 12:00 with 20 used.
    let (old_reset, new_reset) = (at(2026, 12, 16, 12, 0), at(2026, 12, 23, 12, 0));
    let mut state = record(70.0, 30.0, at(2026, 12, 16, 11, 0), old_reset);
    let (w, changed) = track(&mut state, 20.0, at(2026, 12, 18, 12, 0), new_reset);
    assert!(changed);
    assert_eq!(w, 0.0); // Wed 12:00 to Fri 12:00 has no weekend
    assert_eq!(field(&state, "resetsAtMs"), new_reset);
}

#[test]
fn new_window_split_starts_at_its_start() {
    // A window that starts on Saturday 16:30: its first 31.5 h to Mon 00:00 are weekend, then 9 h of Monday.
    let (old_reset, new_reset) = (at(2026, 12, 12, 16, 30), at(2026, 12, 19, 16, 30));
    let mut state = record(60.0, 20.0, at(2026, 12, 12, 16, 0), old_reset);
    close(
        track(&mut state, 4.0, at(2026, 12, 14, 9, 0), new_reset).0,
        4.0 * 31.5 / 40.5,
        1e-9,
    );
}

#[test]
fn reset_time_wobble_is_the_same_window() {
    let mut state = record(10.0, 2.0, at(2026, 12, 17, 8, 0), reset());
    let wobble = reset() - 5.0 * 60000.0;
    assert_eq!(
        track(&mut state, 12.0, at(2026, 12, 17, 9, 0), wobble).0,
        2.0
    );
    assert_eq!(field(&state, "resetsAtMs"), wobble);
}

#[test]
fn more_than_ten_minutes_is_a_new_window() {
    let mut state = record(50.0, 20.0, at(2026, 12, 17, 8, 0), reset());
    assert_eq!(
        track(
            &mut state,
            3.0,
            at(2026, 12, 17, 9, 0),
            reset() + 11.0 * 60000.0
        )
        .0,
        0.0
    );
}

#[test]
fn broken_records_count_as_none() {
    for bad in [
        json!("x"),
        json!({}),
        json!({"resetsAtMs": null, "atMs": "1", "used": 3}),
        json!([]),
    ] {
        let mut state = Map::new();
        state.insert("weekly".into(), bad);
        assert_eq!(
            track(&mut state, 12.0, at(2026, 12, 17, 9, 0), reset()),
            (0.0, true)
        );
        assert_eq!(field(&state, "used"), 12.0);
    }
}

#[test]
fn missing_weekend_figure_is_zero() {
    let mut state = Map::new();
    state.insert(
        "weekly".into(),
        json!({"resetsAtMs": reset(), "atMs": at(2026, 12, 17, 8, 0), "used": 10}),
    );
    assert_eq!(
        track(&mut state, 12.0, at(2026, 12, 17, 9, 0), reset()).0,
        0.0
    );
}

#[test]
fn missing_reading_fields() {
    let mut state = Map::new();
    assert_eq!(
        track_weekend(&KOLKATA, &mut state, None, Some(reset()), Some(1.0)),
        (0.0, false)
    );
    assert_eq!(
        track_weekend(&KOLKATA, &mut state, Some(5.0), None, Some(1.0)),
        (0.0, false)
    );
    assert_eq!(
        track_weekend(&KOLKATA, &mut state, Some(5.0), Some(reset()), None),
        (0.0, false)
    );
    assert!(state.is_empty());
}
