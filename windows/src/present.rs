//! What the tray shows: a port of the display logic in the Plasma widget's `main.qml`.
//!
//! Pure functions from a [`Reading`] to text, levels and bar positions; the Windows code only draws them.

use crate::pace::local_date;
use crate::usage::{LiveError, Reading, Scoped, Window};
use chrono::{DateTime, TimeZone, Timelike};

/// Numbers older than this are dimmed: live checks are failing.
pub const STALE_MS: f64 = 15.0 * 60000.0;
/// Windows cuts tray tooltips at 128 UTF-16 units, terminator included.
pub const TOOLTIP_MAX: usize = 127;

/// The forecast colour of one window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// No data.
    None,
    /// Fine: the ordinary colour.
    Fine,
    /// Orange: on course to (nearly) hit the limit, or 15% or less left.
    Warn,
    /// Red: 25% or less left and running out well before the reset, or 5% or less left.
    Danger,
}

/// Anything with a used figure and a reset time: a window or a scoped limit.
pub trait Usage {
    fn used(&self) -> f64;
    fn resets_at_ms(&self) -> Option<f64>;
}
impl Usage for Window {
    fn used(&self) -> f64 {
        self.used
    }
    fn resets_at_ms(&self) -> Option<f64> {
        self.resets_at_ms
    }
}
impl Usage for Scoped {
    fn used(&self) -> f64 {
        self.used
    }
    fn resets_at_ms(&self) -> Option<f64> {
        self.resets_at_ms
    }
}

/// Everything the display needs besides the reading: the clock, the zone and the user's time format.
pub struct Ctx<'a, Tz: TimeZone> {
    pub now: f64,
    pub tz: &'a Tz,
    pub show_used: bool,
    /// Formats a local time of day (hour, minute) the way the user's locale does.
    pub time_fmt: &'a dyn Fn(u32, u32) -> String,
}

impl<'a, Tz: TimeZone> Ctx<'a, Tz> {
    /// A window whose reset time has passed is back to 0% used, even before the next check.
    pub fn has_reset(&self, w: &dyn Usage) -> bool {
        w.resets_at_ms().is_some_and(|r| r <= self.now)
    }
    pub fn used_of(&self, w: Option<&dyn Usage>) -> Option<f64> {
        w.map(|w| if self.has_reset(w) { 0.0 } else { w.used() })
    }
    pub fn left_of(&self, w: Option<&dyn Usage>) -> Option<f64> {
        self.used_of(w).map(|u| (100.0 - u).max(0.0))
    }
    pub fn shown_of(&self, w: Option<&dyn Usage>) -> Option<f64> {
        if self.show_used {
            self.used_of(w)
        } else {
            self.left_of(w)
        }
    }

    /// Where the bar would stand at an even pace until the reset, 0..1 of its length.
    pub fn mark_of(&self, w: Option<&Window>) -> Option<f64> {
        let w = w.filter(|w| !self.has_reset(*w))?;
        let even = w.even_used? / 100.0;
        Some(if self.show_used { even } else { 1.0 - even })
    }

    pub fn forecast_of<'w>(&self, w: Option<&'w Window>) -> Option<&'w crate::pace::Forecast> {
        w.filter(|w| !self.has_reset(*w))?.forecast.as_ref()
    }

    pub fn level_of(&self, w: Option<&Window>) -> Level {
        let Some(left) = self.left_of(w.map(|w| w as &dyn Usage)) else {
            return Level::None;
        };
        let forecast = self.forecast_of(w);
        if left <= 5.0
            || (left <= 25.0 && forecast.is_some_and(|f| f.early_ms > f.active_ms * 0.05))
        {
            return Level::Danger;
        }
        if left <= 15.0 || forecast.is_some_and(|f| f.projected >= 90.0) {
            return Level::Warn;
        }
        Level::Fine
    }

    pub fn is_stale(&self, reading: Option<&Reading>) -> bool {
        reading.is_some_and(|r| r.fetched_at_ms != 0.0 && self.now - r.fetched_at_ms > STALE_MS)
    }

    /// "today 4:30 PM", "tomorrow 9:00 AM" or "Sat 19 Dec, 4:30 PM".
    pub fn when_text(&self, ms: f64) -> String {
        // Reset times arrive a fraction of a second early (10:59:59.69); show the minute they mean.
        let ms = (ms / 60000.0).round() * 60000.0;
        let local = DateTime::from_timestamp_millis(ms as i64)
            .unwrap_or_default()
            .with_timezone(self.tz);
        let time = (self.time_fmt)(local.hour(), local.minute());
        let day = local_date(self.tz, ms);
        if day == local_date(self.tz, self.now) {
            format!("today {time}")
        } else if day == local_date(self.tz, self.now + 86_400_000.0) {
            format!("tomorrow {time}")
        } else {
            format!("{}, {time}", local.naive_local().format("%a %-d %b"))
        }
    }

    /// The forecast sentence for a window, or None when there is nothing to say.
    pub fn pace_text(&self, w: &Window) -> Option<String> {
        let forecast = self.forecast_of(Some(w))?;
        if w.used >= 100.0 {
            return Some("Limit reached".into());
        }
        // A window that resets at the weekend has its last working moment at the end of Friday;
        // after that there is nothing to forecast.
        let ends_friday = w.resets_at_ms.is_some_and(|r| forecast.ends_at_ms < r);
        if ends_friday && self.now >= forecast.ends_at_ms {
            return None;
        }
        let end = if ends_friday {
            "the end of Friday"
        } else {
            "the reset"
        };
        Some(match forecast.runs_out_at_ms {
            Some(runs_out) => format!(
                "At this pace it runs out {}, {} before {end}",
                self.when_text(runs_out),
                duration_text(forecast.ends_at_ms - runs_out)
            ),
            None => format!(
                "At this pace: about {}% used by {end}",
                js_round(forecast.projected)
            ),
        })
    }

    /// "resets today 4:30 PM, in 2 h 10 min", or "reset ..." once it has.
    pub fn reset_text(&self, w: &dyn Usage) -> Option<String> {
        let reset = w.resets_at_ms()?;
        Some(if self.has_reset(w) {
            format!("reset {}", self.when_text(reset))
        } else {
            format!(
                "resets {}, in {}",
                self.when_text(reset),
                duration_text(reset - self.now)
            )
        })
    }

    /// "63% left (37% used)".
    pub fn amount_text(&self, w: &dyn Usage) -> String {
        format!(
            "{} left ({} used)",
            percent_text(self.left_of(Some(w))),
            percent_text(self.used_of(Some(w)))
        )
    }

    /// The tray tooltip: short, because Windows keeps only 127 characters.
    pub fn tooltip(&self, reading: Option<&Reading>, error: &str) -> String {
        let Some(r) = reading else {
            let text = if error.is_empty() {
                "Reading usage…"
            } else {
                error
            };
            return clip(&format!("Claude usage\n{text}"));
        };
        let word = if self.show_used { "used" } else { "left" };
        let mut lines = vec![format!(
            "Claude: S {} {word}, W {} {word}",
            percent_text(self.shown_of(r.session.as_ref().map(|w| w as &dyn Usage))),
            percent_text(self.shown_of(r.weekly.as_ref().map(|w| w as &dyn Usage)))
        )];
        for (letter, w) in [("S", &r.session), ("W", &r.weekly)] {
            if let Some(w) = w {
                if let Some(reset) = w.resets_at_ms.filter(|_| !self.has_reset(w)) {
                    let runs_out = self.forecast_of(Some(w)).and_then(|f| f.runs_out_at_ms);
                    lines.push(if w.used >= 100.0 {
                        format!("{letter} limit reached, resets {}", self.when_text(reset))
                    } else if let Some(runs_out) = runs_out.filter(|_| self.pace_text(w).is_some())
                    {
                        format!(
                            "{letter} runs out {} at this pace",
                            self.when_text(runs_out)
                        )
                    } else {
                        format!("{letter} resets {}", self.when_text(reset))
                    });
                }
            }
        }
        if self.is_stale(reading) {
            lines.push(format!(
                "Updated {} ago",
                duration_text(self.now - r.fetched_at_ms)
            ));
        }
        clip(&lines.join("\n"))
    }

    /// The detail popup, top to bottom (the Plasma tooltip, with a bar per window).
    pub fn popup(&self, reading: Option<&Reading>, error: &str) -> Vec<Line> {
        let mut out = Vec::new();
        let Some(r) = reading else {
            out.push(Line::Heading {
                label: "Claude usage".into(),
                value: String::new(),
                level: Level::None,
            });
            out.push(Line::Text(if error.is_empty() {
                "Reading usage…".into()
            } else {
                error.into()
            }));
            return out;
        };
        let dim = self.is_stale(reading);
        self.window_lines(&mut out, "Session (5 h)", r.session.as_ref(), dim);
        out.push(Line::Gap);
        self.window_lines(&mut out, "Weekly", r.weekly.as_ref(), dim);
        for scoped in &r.scoped {
            // Show the scoped reset only when it differs from the weekly one.
            let same_reset = r.weekly.as_ref().is_some_and(|w| {
                (scoped.resets_at_ms.unwrap_or(0.0) - w.resets_at_ms.unwrap_or(0.0)).abs() < 60000.0
            });
            out.push(Line::Heading {
                label: format!("Weekly, {}", scoped.name),
                value: self.amount_text(scoped),
                level: Level::Fine,
            });
            if !same_reset {
                if let Some(text) = self.reset_text(scoped) {
                    out.push(Line::Text(text));
                }
            }
        }
        out.push(Line::Gap);
        let mut footer = Vec::new();
        if r.fetched_at_ms != 0.0 {
            let age = self.now - r.fetched_at_ms;
            footer.push(if age < 60000.0 {
                "Updated just now".to_string()
            } else {
                format!("Updated {} ago", duration_text(age))
            });
        }
        if let Some(text) = self.live_error_text(r) {
            footer.push(text);
        }
        if !error.is_empty() {
            footer.push(error.to_string());
        }
        footer.push("Mark on each bar: an even pace until the reset".into());
        footer.push("Weekends are left out of the weekly pace".into());
        footer.push(format!(
            "Click the tray icon to show {}",
            if self.show_used {
                "what is left"
            } else {
                "what is used"
            }
        ));
        out.extend(footer.into_iter().map(Line::Note));
        out
    }

    fn window_lines(&self, out: &mut Vec<Line>, title: &str, w: Option<&Window>, dim: bool) {
        let Some(w) = w else {
            out.push(Line::Heading {
                label: title.into(),
                value: "not reported".into(),
                level: Level::None,
            });
            return;
        };
        let level = self.level_of(Some(w));
        out.push(Line::Heading {
            label: title.into(),
            value: self.amount_text(w),
            level,
        });
        out.push(Line::Bar {
            fill: self
                .shown_of(Some(w))
                .map_or(0.0, |v| v.clamp(0.0, 100.0) / 100.0),
            mark: self.mark_of(Some(w)),
            level,
            dim,
        });
        if let Some(text) = self.reset_text(w) {
            out.push(Line::Text(text));
        }
        if !self.has_reset(w) {
            if let Some(text) = self.pace_text(w) {
                out.push(Line::Pace { text, level });
            }
        }
    }

    pub fn live_error_text(&self, r: &Reading) -> Option<String> {
        Some(match r.live_error? {
            LiveError::LoginExpired => format!(
                "Live updates paused: Claude Code's login {}. Open Claude Code to renew it.",
                match r.login_expires_at_ms {
                    Some(t) => format!("expired {}", self.when_text(t)),
                    None => "has expired".into(),
                }
            ),
            LiveError::NoLogin => "Live updates off: Claude Code isn't signed in.".into(),
            LiveError::SlowDown => {
                "Anthropic asked to check less often; trying again later.".into()
            }
            LiveError::Offline => "Couldn't reach Anthropic; trying again in a few minutes.".into(),
            LiveError::Failed => {
                "Anthropic's usage check failed; trying again in a few minutes.".into()
            }
            LiveError::Unexpected => {
                "Anthropic's answer has changed shape; the app needs an update.".into()
            }
        })
    }
}

/// One line of the detail popup.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    /// Bold title on the left, the figures on the right in the level's colour.
    Heading {
        label: String,
        value: String,
        level: Level,
    },
    /// The bar: fill and even-pace mark as 0..1 of its length.
    Bar {
        fill: f64,
        mark: Option<f64>,
        level: Level,
        dim: bool,
    },
    /// Reset time.
    Text(String),
    /// The forecast, in the level's colour.
    Pace {
        text: String,
        level: Level,
    },
    /// Small grey footer text.
    Note(String),
    Gap,
}

/// JavaScript's Math.round for the values shown here: halves round up.
pub fn js_round(v: f64) -> i64 {
    (v + 0.5).floor() as i64
}

pub fn percent_text(v: Option<f64>) -> String {
    match v {
        Some(v) if v.is_finite() => format!("{}%", js_round(v)),
        _ => "–".into(),
    }
}

/// "1 d 6 h", "2 h 10 min" or "5 min" (never less than 1 min).
pub fn duration_text(ms: f64) -> String {
    let mut minutes = js_round(ms / 60000.0).max(1);
    let days = minutes / 1440;
    minutes -= days * 1440;
    let hours = minutes / 60;
    minutes -= hours * 60;
    if days > 0 {
        format!("{days} d {hours} h")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else {
        format!("{minutes} min")
    }
}

/// Keep whole lines within the tooltip limit.
pub fn clip(text: &str) -> String {
    let mut out = String::new();
    for line in text.split('\n') {
        let candidate = if out.is_empty() {
            line.to_string()
        } else {
            format!("{out}\n{line}")
        };
        if candidate.encode_utf16().count() > TOOLTIP_MAX {
            if out.is_empty() {
                return line.chars().take(TOOLTIP_MAX - 1).collect::<String>() + "…";
            }
            break;
        }
        out = candidate;
    }
    out
}

/// A plain 12-hour clock, for tests and as a fallback.
pub fn time_12h(hour: u32, minute: u32) -> String {
    let h = match hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{h}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
}
