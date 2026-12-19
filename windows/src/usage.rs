//! Where the numbers come from: a port of `main()` in the Plasma widget's `usage.py`.
//!
//! Two sources; the newest wins:
//! 1. Claude Code's own saved copy: `cachedUsageUtilization` in `%USERPROFILE%\.claude.json`.
//! 2. A live check of Anthropic's usage endpoint (the one Claude Code's `/usage` calls), only when
//!    source 1 is more than 5 minutes old and at most once every 5 minutes. It reads Claude Code's
//!    login token from `%USERPROFILE%\.claude\.credentials.json` and hands it to [`Live::check`],
//!    which sends it only to api.anthropic.com. The token is never renewed, logged or written down.
//!
//! The last live answer (numbers only) is kept in `%LOCALAPPDATA%\claude-usage-bar\state.json`,
//! with the weekend record from [`crate::pace::track_weekend`]. Every field read here is internal to
//! Claude Code, so each one is treated as optional.

use crate::pace::{self, number, Forecast, SESSION_MS, WEEK_MS};
use chrono::{DateTime, NaiveDateTime, TimeZone};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};

/// Don't ask Anthropic when the newest numbers are younger than this.
pub const MIN_AGE_MS: f64 = 5.0 * 60.0 * 1000.0;
/// Wait between live checks, whatever their outcome.
pub const RETRY_MS: f64 = 5.0 * 60.0 * 1000.0;
/// Minimum wait after Anthropic answers 429, or refuses the login.
pub const SLOW_DOWN_MS: f64 = 15.0 * 60.0 * 1000.0;
pub const MAX_WAIT_MS: f64 = 60.0 * 60.0 * 1000.0;

#[derive(Debug, Clone)]
pub struct Paths {
    /// Claude Code's settings file with `cachedUsageUtilization`.
    pub config: PathBuf,
    /// Claude Code's login (`claudeAiOauth`). Read only.
    pub credentials: PathBuf,
    /// This app's own state file (numbers only, never the token).
    pub state: PathBuf,
}

impl Paths {
    /// The real locations, from the environment. `CLAUDE_CONFIG_DIR` moves both Claude Code files,
    /// as it does for Claude Code itself.
    pub fn from_env() -> Option<Paths> {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)?;
        let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty());
        let (claude_dir, config) = match config_dir {
            Some(dir) => {
                let dir = expand_home(&dir.to_string_lossy(), &home);
                (dir.clone(), dir.join(".claude.json"))
            }
            None => (home.join(".claude"), home.join(".claude.json")),
        };
        let data = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".cache"));
        Some(Paths {
            config,
            credentials: claude_dir.join(".credentials.json"),
            state: data.join("claude-usage-bar").join("state.json"),
        })
    }
}

fn expand_home(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches(['/', '\\'])),
        None => PathBuf::from(path),
    }
}

pub fn read_json(path: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}

pub fn write_state(path: &Path, state: &Map<String, Value>) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(state)?)?;
    std::fs::rename(&tmp, path)
}

/// One usage window (session, weekly, or a scoped weekly limit).
#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub used: f64,
    pub resets_at_ms: Option<f64>,
    /// Percent used at an even pace until the reset; None when unknown or reset.
    pub even_used: Option<f64>,
    pub forecast: Option<Forecast>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Scoped {
    pub name: String,
    pub used: f64,
    pub resets_at_ms: Option<f64>,
}

/// Why the numbers are old, when they are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveError {
    NoLogin,
    LoginExpired,
    SlowDown,
    Offline,
    Failed,
    Unexpected,
}

impl LiveError {
    pub fn key(self) -> &'static str {
        match self {
            LiveError::NoLogin => "no-login",
            LiveError::LoginExpired => "login-expired",
            LiveError::SlowDown => "slow-down",
            LiveError::Offline => "offline",
            LiveError::Failed => "failed",
            LiveError::Unexpected => "unexpected",
        }
    }
    pub fn from_key(key: &str) -> Option<LiveError> {
        [
            LiveError::NoLogin,
            LiveError::LoginExpired,
            LiveError::SlowDown,
            LiveError::Offline,
            LiveError::Failed,
            LiveError::Unexpected,
        ]
        .into_iter()
        .find(|e| e.key() == key)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub fetched_at_ms: f64,
    pub session: Option<Window>,
    pub weekly: Option<Window>,
    pub scoped: Vec<Scoped>,
    pub live_error: Option<LiveError>,
    pub login_expires_at_ms: Option<f64>,
}

pub const NO_USAGE_YET: &str = "No usage yet: open Claude Code once";

/// The answer of one request to Anthropic's usage endpoint.
#[derive(Debug, Clone)]
pub enum LiveAnswer {
    /// HTTP 2xx with a JSON body.
    Body(Value),
    /// HTTP error status, with the Retry-After header if any.
    Status {
        code: u16,
        retry_after: Option<String>,
    },
    /// No answer, or one that is not JSON.
    Offline,
}

/// Something that can ask Anthropic for the usage figures with a bearer token.
pub trait Live {
    fn check(&mut self, token: &str) -> LiveAnswer;
}

fn claude_code_copy(paths: &Paths) -> Option<(f64, Map<String, Value>)> {
    let config = read_json(&paths.config)?;
    let cached = config.get("cachedUsageUtilization")?.as_object()?;
    let utilization = cached.get("utilization")?.as_object()?.clone();
    Some((
        number(cached.get("fetchedAtMs")).unwrap_or(0.0),
        utilization,
    ))
}

/// The access token and its expiry from Claude Code's credentials. The caller must not keep the token.
fn login(paths: &Paths) -> (Option<String>, Option<f64>) {
    let Some(creds) = read_json(&paths.credentials) else {
        return (None, None);
    };
    let oauth = creds.get("claudeAiOauth");
    let token = oauth
        .and_then(|o| o.get("accessToken"))
        .and_then(Value::as_str)
        .filter(|t| !t.is_empty())
        .map(str::to_owned);
    (token, number(oauth.and_then(|o| o.get("expiresAt"))))
}

fn set_error(state: &mut Map<String, Value>, error: Option<LiveError>) {
    state.insert(
        "liveError".into(),
        error.map_or(Value::Null, |e| Value::from(e.key())),
    );
}

/// Ask Anthropic once and record the outcome in state. Returns the login expiry for the tooltip.
fn check_live(
    paths: &Paths,
    state: &mut Map<String, Value>,
    now: f64,
    live: &mut dyn Live,
) -> Option<f64> {
    let (token, expires_at) = login(paths);
    let Some(token) = token else {
        set_error(state, Some(LiveError::NoLogin));
        return expires_at;
    };
    if expires_at.is_some_and(|e| e != 0.0 && e <= now + 60_000.0) {
        // Claude Code renews this the next time it runs; until then there is nothing to ask with.
        set_error(state, Some(LiveError::LoginExpired));
        return expires_at;
    }

    state.insert("nextAttemptMs".into(), Value::from(now + RETRY_MS));
    let answer = live.check(&token);
    drop(token);
    match answer {
        LiveAnswer::Status {
            code: 429,
            retry_after,
        } => {
            let retry_ms = retry_after
                .and_then(|r| r.trim().parse::<i64>().ok())
                .map_or(0.0, |s| s as f64 * 1000.0);
            let wait = MAX_WAIT_MS.min(SLOW_DOWN_MS.max(retry_ms));
            state.insert("nextAttemptMs".into(), Value::from(now + wait));
            set_error(state, Some(LiveError::SlowDown));
        }
        LiveAnswer::Status {
            code: 401 | 403, ..
        } => {
            state.insert("nextAttemptMs".into(), Value::from(now + SLOW_DOWN_MS));
            set_error(state, Some(LiveError::LoginExpired));
        }
        LiveAnswer::Status { .. } => set_error(state, Some(LiveError::Failed)),
        LiveAnswer::Offline => set_error(state, Some(LiveError::Offline)),
        LiveAnswer::Body(body) => {
            let ok = body
                .as_object()
                .is_some_and(|b| b.contains_key("five_hour") || b.contains_key("seven_day"));
            if !ok {
                set_error(state, Some(LiveError::Unexpected));
            } else {
                state.insert("fetchedAtMs".into(), Value::from(now));
                state.insert("usage".into(), body);
                set_error(state, None);
            }
        }
    }
    expires_at
}

/// An ISO 8601 time as epoch ms; a time without an offset is local, as in Python.
pub fn epoch_ms<Tz: TimeZone>(tz: &Tz, iso: Option<&Value>) -> Option<f64> {
    let iso = iso?.as_str()?.trim();
    if iso.is_empty() {
        return None;
    }
    if let Ok(t) = DateTime::parse_from_rfc3339(iso) {
        return Some(t.timestamp_millis() as f64);
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(iso, format) {
            return Some(pace::local_ms(tz, naive));
        }
    }
    None
}

fn percent(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn window<Tz: TimeZone>(tz: &Tz, raw: Option<&Value>) -> Option<Window> {
    let raw = raw?.as_object()?;
    Some(Window {
        used: percent(raw.get("utilization"))?,
        resets_at_ms: epoch_ms(tz, raw.get("resets_at")),
        even_used: None,
        forecast: None,
    })
}

/// Extra weekly limits for one model or surface, e.g. "Fable".
fn scoped_limits<Tz: TimeZone>(tz: &Tz, limits: Option<&Value>) -> Vec<Scoped> {
    let Some(limits) = limits.and_then(Value::as_array) else {
        return Vec::new();
    };
    limits
        .iter()
        .filter_map(|limit| {
            let limit = limit.as_object()?;
            if limit.get("kind")?.as_str()? != "weekly_scoped" {
                return None;
            }
            let scope = limit.get("scope");
            let name = ["model", "surface"].iter().find_map(|k| {
                scope?
                    .get(k)?
                    .get("display_name")?
                    .as_str()
                    .filter(|s| !s.is_empty())
            })?;
            Some(Scoped {
                name: name.to_owned(),
                used: percent(limit.get("percent"))?,
                resets_at_ms: epoch_ms(tz, limit.get("resets_at")),
            })
        })
        .collect()
}

/// Read the newest usage, asking Anthropic when due. `check_now` asks straight away (testing only).
pub fn read<Tz: TimeZone>(
    paths: &Paths,
    now: f64,
    tz: &Tz,
    live: &mut dyn Live,
    check_now: bool,
) -> Result<Reading, String> {
    let mut state = read_json(&paths.state)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();

    let saved = state
        .get("usage")
        .and_then(Value::as_object)
        .map(|u| (number(state.get("fetchedAtMs")).unwrap_or(0.0), u.clone()));
    // Like Python's max(): on a tie the first source (Claude Code's copy) wins.
    let mut newest: Option<(f64, Map<String, Value>)> = None;
    for source in [claude_code_copy(paths), saved].into_iter().flatten() {
        if source.0 != 0.0 && newest.as_ref().is_none_or(|n| source.0 > n.0) {
            newest = Some(source);
        }
    }

    let mut login_expires_at = None;
    let next_attempt = number(state.get("nextAttemptMs")).unwrap_or(0.0);
    let due = newest.as_ref().is_none_or(|n| now - n.0 > MIN_AGE_MS) && now >= next_attempt;
    if due || check_now {
        login_expires_at = check_live(paths, &mut state, now, live);
        let _ = write_state(&paths.state, &state);
        if number(state.get("fetchedAtMs")) == Some(now) {
            if let Some(usage) = state.get("usage").and_then(Value::as_object) {
                newest = Some((now, usage.clone()));
            }
        }
    }

    let Some((fetched_at, usage)) = newest else {
        return Err(NO_USAGE_YET.into());
    };
    let mut session = window(tz, usage.get("five_hour"));
    let mut weekly = window(tz, usage.get("seven_day"));
    let mut weekend_used = 0.0;
    if let Some(w) = &weekly {
        let (weekend, changed) = pace::track_weekend(
            tz,
            &mut state,
            Some(w.used),
            w.resets_at_ms,
            Some(fetched_at),
        );
        weekend_used = weekend;
        if changed {
            let _ = write_state(&paths.state, &state);
        }
    }
    for (win, length, weekdays) in [
        (&mut session, SESSION_MS, false),
        (&mut weekly, WEEK_MS, true),
    ] {
        if let Some(win) = win {
            let w = if weekdays { weekend_used } else { 0.0 };
            let (even, forecast) = pace::pace(
                tz,
                Some(win.used),
                win.resets_at_ms,
                length,
                weekdays,
                w,
                now,
            );
            win.even_used = even;
            win.forecast = forecast;
        }
    }
    let live_error = if now - fetched_at > MIN_AGE_MS {
        state
            .get("liveError")
            .and_then(Value::as_str)
            .and_then(LiveError::from_key)
    } else {
        None
    };
    if live_error == Some(LiveError::LoginExpired) && login_expires_at.is_none() {
        login_expires_at = login(paths).1;
    }
    Ok(Reading {
        fetched_at_ms: fetched_at,
        session,
        weekly,
        scoped: scoped_limits(tz, usage.get("limits")),
        live_error,
        login_expires_at_ms: if live_error == Some(LiveError::LoginExpired) {
            login_expires_at
        } else {
            None
        },
    })
}
