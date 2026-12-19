//! What is shown: colours (levels), texts, the tooltip limit and the icon pixels.

use chrono::NaiveDate;
use chrono_tz::Tz;
use claude_usage_bar::icon::{self, IconRow};
use claude_usage_bar::pace::{self, Forecast, WEEK_MS};
use claude_usage_bar::present::{self, duration_text, percent_text, Ctx, Level, Line};
use claude_usage_bar::usage::{LiveError, Reading, Window};

const H: f64 = 3600.0 * 1000.0;
const TZ: Tz = chrono_tz::Asia::Kolkata;

fn at(y: i32, m: u32, d: u32, hour: u32, minute: u32) -> f64 {
    pace::local_ms(
        &TZ,
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(hour, minute, 0)
            .unwrap(),
    )
}

fn ctx(now: f64, show_used: bool) -> Ctx<'static, Tz> {
    Ctx {
        now,
        tz: &TZ,
        show_used,
        time_fmt: &present::time_12h,
    }
}

fn weekly(used: f64, reset: f64, now: f64) -> Window {
    let (even_used, forecast) = pace::pace(&TZ, Some(used), Some(reset), WEEK_MS, true, 0.0, now);
    Window {
        used,
        resets_at_ms: Some(reset),
        even_used,
        forecast,
    }
}

fn forecast(projected: f64, early_ms: f64) -> Option<Forecast> {
    Some(Forecast {
        projected,
        runs_out_at_ms: None,
        early_ms,
        active_ms: 100.0 * H,
        ends_at_ms: 0.0,
    })
}

fn win(used: f64, f: Option<Forecast>) -> Window {
    Window {
        used,
        resets_at_ms: Some(f64::MAX),
        even_used: None,
        forecast: f,
    }
}

#[test]
fn levels_follow_the_forecast() {
    let c = ctx(0.0, false);
    assert_eq!(c.level_of(None), Level::None);
    assert_eq!(
        c.level_of(Some(&win(30.0, forecast(70.0, 0.0)))),
        Level::Fine
    );
    assert_eq!(
        c.level_of(Some(&win(30.0, forecast(90.0, 0.0)))),
        Level::Warn
    ); // on course to nearly hit it
    assert_eq!(c.level_of(Some(&win(85.0, None))), Level::Warn); // 15% left
    assert_eq!(
        c.level_of(Some(&win(75.0, forecast(120.0, 6.0 * H)))),
        Level::Danger
    ); // 25% left, out early
    assert_eq!(
        c.level_of(Some(&win(75.0, forecast(120.0, 4.0 * H)))),
        Level::Warn
    ); // out only a little early
    assert_eq!(c.level_of(Some(&win(95.0, None))), Level::Danger); // 5% left
}

#[test]
fn a_reset_window_is_back_to_zero() {
    let w = Window {
        used: 90.0,
        resets_at_ms: Some(1000.0),
        even_used: Some(50.0),
        forecast: forecast(150.0, H),
    };
    let c = ctx(2000.0, false);
    assert_eq!(c.left_of(Some(&w)), Some(100.0));
    assert_eq!(c.level_of(Some(&w)), Level::Fine);
    assert_eq!(c.mark_of(Some(&w)), None);
}

#[test]
fn mark_flips_with_the_view() {
    let w = Window {
        used: 30.0,
        resets_at_ms: Some(f64::MAX),
        even_used: Some(40.0),
        forecast: None,
    };
    assert_eq!(ctx(0.0, true).mark_of(Some(&w)), Some(0.4));
    assert_eq!(ctx(0.0, false).mark_of(Some(&w)), Some(0.6));
    assert_eq!(ctx(0.0, true).shown_of(Some(&w)), Some(30.0));
    assert_eq!(ctx(0.0, false).shown_of(Some(&w)), Some(70.0));
}

#[test]
fn numbers_and_durations() {
    assert_eq!(percent_text(Some(62.5)), "63%");
    assert_eq!(percent_text(None), "–");
    assert_eq!(duration_text(10_000.0), "1 min");
    assert_eq!(duration_text(2.0 * H + 10.0 * 60000.0), "2 h 10 min");
    assert_eq!(duration_text(30.0 * H), "1 d 6 h");
}

#[test]
fn when_text_today_tomorrow_and_later() {
    let now = at(2026, 12, 16, 15, 14); // a Wednesday
    let c = ctx(now, false);
    assert_eq!(c.when_text(at(2026, 12, 16, 16, 30)), "today 4:30 PM");
    assert_eq!(c.when_text(at(2026, 12, 17, 9, 0)), "tomorrow 9:00 AM");
    assert_eq!(
        c.when_text(at(2026, 12, 19, 16, 30) - 310.0),
        "Sat 19 Dec, 4:30 PM"
    ); // rounds to the minute
}

#[test]
fn pace_text_owners_case() {
    let (now, reset) = (at(2026, 12, 16, 15, 14), at(2026, 12, 19, 16, 30));
    let w = weekly(37.0, reset, now);
    assert_eq!(
        ctx(now, false).pace_text(&w).unwrap(),
        "At this pace: about 70% used by the end of Friday"
    );
}

#[test]
fn pace_text_runs_out() {
    let (now, reset) = (at(2026, 12, 17, 12, 0), at(2026, 12, 19, 16, 30));
    let w = weekly(90.0, reset, now);
    let text = ctx(now, false).pace_text(&w).unwrap();
    assert!(
        text.starts_with("At this pace it runs out today 9:20 PM, "),
        "{text}"
    );
    assert!(text.ends_with(" before the end of Friday"), "{text}");
}

#[test]
fn nothing_to_forecast_after_friday() {
    let (now, reset) = (at(2026, 12, 19, 12, 0), at(2026, 12, 19, 16, 30));
    assert_eq!(ctx(now, false).pace_text(&weekly(80.0, reset, now)), None);
}

fn reading(now: f64) -> Reading {
    let reset = at(2026, 12, 19, 16, 30);
    let session_reset = now + 2.0 * H;
    let (even, f) = pace::pace(
        &TZ,
        Some(80.0),
        Some(session_reset),
        pace::SESSION_MS,
        false,
        0.0,
        now,
    );
    Reading {
        fetched_at_ms: now - 20.0 * 60000.0,
        session: Some(Window {
            used: 80.0,
            resets_at_ms: Some(session_reset),
            even_used: even,
            forecast: f,
        }),
        weekly: Some(weekly(37.0, reset, now)),
        scoped: vec![],
        live_error: Some(LiveError::Offline),
        login_expires_at_ms: None,
    }
}

#[test]
fn tooltip_fits_windows_limit() {
    let now = at(2026, 12, 16, 15, 14);
    let r = reading(now);
    for show_used in [false, true] {
        let tip = ctx(now, show_used).tooltip(Some(&r), "");
        assert!(tip.encode_utf16().count() <= present::TOOLTIP_MAX, "{tip}");
        assert!(
            tip.starts_with(if show_used {
                "Claude: S 80% used, W 37% used"
            } else {
                "Claude: S 20% left, W 63% left"
            }),
            "{tip}"
        );
        assert!(tip.contains("Updated 20 min ago"), "{tip}"); // stale
    }
    let long = "x".repeat(400);
    assert!(ctx(now, false).tooltip(None, &long).encode_utf16().count() <= present::TOOLTIP_MAX);
}

#[test]
fn popup_has_both_windows_bars_and_the_footer() {
    let now = at(2026, 12, 16, 15, 14);
    let lines = ctx(now, false).popup(Some(&reading(now)), "");
    let headings: Vec<_> = lines
        .iter()
        .filter_map(|l| match l {
            Line::Heading {
                label,
                value,
                level,
            } => Some((label.as_str(), value.as_str(), *level)),
            _ => None,
        })
        .collect();
    assert_eq!(
        headings[0],
        ("Session (5 h)", "20% left (80% used)", Level::Danger)
    );
    assert_eq!(headings[1], ("Weekly", "63% left (37% used)", Level::Fine));
    assert_eq!(
        lines
            .iter()
            .filter(|l| matches!(l, Line::Bar { dim: true, .. }))
            .count(),
        2
    );
    assert!(lines.contains(&Line::Note(
        "Couldn't reach Anthropic; trying again in a few minutes.".into()
    )));
    assert!(lines.contains(&Line::Note(
        "Weekends are left out of the weekly pace".into()
    )));
}

#[test]
fn icon_has_the_right_size_and_colours() {
    for size in [16u32, 20, 24, 32] {
        let rows = [
            IconRow {
                fill: Some(1.0),
                mark: Some(0.5),
                level: Level::Warn,
            },
            IconRow {
                fill: Some(0.0),
                mark: None,
                level: Level::Fine,
            },
        ];
        let px = icon::render(size, rows, true, false);
        assert_eq!(px.len(), (size * size * 4) as usize);
        assert!(px
            .chunks(4)
            .any(|p| p[..3] == icon::fill_colour(Level::Warn) && p[3] == 255));
        assert!(px.chunks(4).any(|p| p[..3] == [0x1A, 0x1A, 0x1A])); // the mark on a light taskbar
        let dim = icon::render(size, rows, false, true);
        assert!(dim.chunks(4).all(|p| p[3] <= 128));
    }
}
