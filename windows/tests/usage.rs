//! Reading the sources end to end against a temporary home. The live check is a fake: nothing here
//! can reach the network.

use chrono::{DateTime, NaiveDate};
use chrono_tz::Tz;
use claude_usage_bar::pace;
use claude_usage_bar::usage::{read, read_json, Live, LiveAnswer, LiveError, Paths, NO_USAGE_YET};
use serde_json::{json, Value};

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
fn iso(ms: f64) -> String {
    DateTime::from_timestamp_millis(ms as i64)
        .unwrap()
        .with_timezone(&TZ)
        .to_rfc3339()
}
fn close(a: f64, b: f64, delta: f64) {
    assert!((a - b).abs() <= delta, "{a} is not within {delta} of {b}");
}

/// Fails the test if asked: for runs where no live check is due.
struct NoLive;
impl Live for NoLive {
    fn check(&mut self, _token: &str) -> LiveAnswer {
        panic!("live check");
    }
}

/// Records the tokens it was given and answers with a fixed reply.
struct FakeLive {
    answer: LiveAnswer,
    tokens: Vec<String>,
}
impl Live for FakeLive {
    fn check(&mut self, token: &str) -> LiveAnswer {
        self.tokens.push(token.to_owned());
        self.answer.clone()
    }
}

struct Home {
    _dir: tempfile::TempDir,
    paths: Paths,
}

fn home() -> Home {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    std::fs::create_dir(root.join(".claude")).unwrap();
    let paths = Paths {
        config: root.join(".claude.json"),
        credentials: root.join(".claude").join(".credentials.json"),
        state: root
            .join("LocalAppData")
            .join("claude-usage-bar")
            .join("state.json"),
    };
    Home { _dir: dir, paths }
}

impl Home {
    fn saved_copy(
        &self,
        fetched_at: f64,
        weekly_used: f64,
        weekly_reset: f64,
        session_reset: Option<f64>,
    ) {
        let body = json!({
            "five_hour": {"utilization": 20, "resets_at": iso(session_reset.unwrap_or(fetched_at + 3.0 * H))},
            "seven_day": {"utilization": weekly_used, "resets_at": iso(weekly_reset)},
        });
        let config =
            json!({"cachedUsageUtilization": {"fetchedAtMs": fetched_at, "utilization": body}});
        std::fs::write(&self.paths.config, config.to_string()).unwrap();
    }
    fn login(&self, expires_at: f64) {
        let creds =
            json!({"claudeAiOauth": {"accessToken": "sk-ant-oat-test", "expiresAt": expires_at}});
        std::fs::write(&self.paths.credentials, creds.to_string()).unwrap();
    }
    fn state(&self) -> Option<Value> {
        read_json(&self.paths.state)
    }
}

#[test]
fn owners_case_end_to_end_without_a_state_file() {
    let h = home();
    let (now, reset) = (at(2026, 12, 16, 15, 14), at(2026, 12, 19, 16, 30));
    h.saved_copy(now - 1000.0, 37.0, reset, None);
    assert!(h.state().is_none());
    let out = read(&h.paths, now, &TZ, &mut NoLive, false).unwrap();
    let weekly = out.weekly.unwrap();
    let f = weekly.forecast.unwrap();
    close(weekly.even_used.unwrap(), 52.69, 0.05);
    close(f.projected, 70.2, 0.05);
    assert_eq!(f.active_ms, 120.0 * H);
    assert_eq!(f.ends_at_ms, at(2026, 12, 19, 0, 0));
    let session = out.session.unwrap();
    close(session.even_used.unwrap(), 40.0, 0.05); // 2 h of 5
    assert_eq!(
        session.forecast.unwrap().ends_at_ms,
        session.resets_at_ms.unwrap()
    );
    assert_eq!(
        h.state().unwrap()["weekly"]["weekendUsed"].as_f64(),
        Some(0.0)
    );
}

#[test]
fn old_format_state_file_is_kept_and_extended() {
    let h = home();
    let (now, reset) = (at(2026, 12, 17, 12, 0), at(2026, 12, 19, 16, 30));
    let old = json!({"fetchedAtMs": now - 10.0 * 60000.0, "usage": {"five_hour": {"utilization": 1, "resets_at": null}}, "liveError": "offline", "nextAttemptMs": 5});
    std::fs::create_dir_all(h.paths.state.parent().unwrap()).unwrap();
    std::fs::write(&h.paths.state, old.to_string()).unwrap();
    h.saved_copy(now - 1000.0, 40.0, reset, None);
    read(&h.paths, now, &TZ, &mut NoLive, false).unwrap();
    let saved = h.state().unwrap();
    for (key, value) in old.as_object().unwrap() {
        assert_eq!(&saved[key], value, "{key}");
    }
    assert_eq!(saved["weekly"]["used"].as_f64(), Some(40.0));
}

#[test]
fn garbage_state_file() {
    let h = home();
    let (now, reset) = (at(2026, 12, 17, 12, 0), at(2026, 12, 19, 16, 30));
    std::fs::create_dir_all(h.paths.state.parent().unwrap()).unwrap();
    for text in ["[1, 2]", "not json", r#"{"weekly": 5}"#] {
        std::fs::write(&h.paths.state, text).unwrap();
        h.saved_copy(now - 1000.0, 40.0, reset, None);
        assert!(read(&h.paths, now, &TZ, &mut NoLive, false).is_ok());
    }
}

#[test]
fn sunday_right_after_the_reset() {
    let h = home();
    let reset = at(2026, 12, 19, 16, 30);
    let now = at(2026, 12, 20, 10, 0);
    h.saved_copy(now - 1000.0, 90.0, reset, Some(reset)); // Claude Code has not rolled the window over yet
    let out = read(&h.paths, now, &TZ, &mut NoLive, false).unwrap();
    assert_eq!(out.weekly.as_ref().unwrap().even_used, None);
    assert_eq!(out.weekly.unwrap().forecast, None);
    assert_eq!(out.session.unwrap().forecast, None);
}

#[test]
fn weekend_use_is_remembered_between_runs() {
    let h = home();
    let reset = at(2026, 12, 23, 12, 0);
    h.saved_copy(at(2026, 12, 18, 12, 0), 10.0, reset, None);
    read(&h.paths, at(2026, 12, 18, 12, 0), &TZ, &mut NoLive, false).unwrap();
    h.saved_copy(at(2026, 12, 20, 12, 0), 25.0, reset, None);
    let out = read(&h.paths, at(2026, 12, 20, 12, 0), &TZ, &mut NoLive, false).unwrap();
    // Fri 12:00 to Sun 12:00 is 48 h, 36 of them weekend: three quarters of the 15 points.
    close(
        h.state().unwrap()["weekly"]["weekendUsed"]
            .as_f64()
            .unwrap(),
        15.0 * 0.75,
        1e-9,
    );
    assert!(out.weekly.unwrap().even_used.unwrap() > 10.0);
}

#[test]
fn scoped_limits_are_read() {
    let h = home();
    let (now, reset) = (at(2026, 12, 17, 12, 0), at(2026, 12, 19, 16, 30));
    h.saved_copy(now - 1000.0, 40.0, reset, None);
    let mut data = read_json(&h.paths.config).unwrap();
    data["cachedUsageUtilization"]["utilization"]["limits"] = json!([
        {"kind": "weekly_scoped", "scope": {"model": {"display_name": "Fable"}}, "percent": 50, "resets_at": null},
        {"kind": "other", "percent": 10}
    ]);
    std::fs::write(&h.paths.config, data.to_string()).unwrap();
    let scoped = read(&h.paths, now, &TZ, &mut NoLive, false).unwrap().scoped;
    assert_eq!(scoped.len(), 1);
    assert_eq!(
        (
            scoped[0].name.as_str(),
            scoped[0].used,
            scoped[0].resets_at_ms
        ),
        ("Fable", 50.0, None)
    );
}

// --- The live check ----------------------------------------------------------------------------------

fn live_body() -> Value {
    json!({"five_hour": {"utilization": 12.0, "resets_at": "2026-12-17T15:00:00+05:30"},
           "seven_day": {"utilization": 33.0, "resets_at": "2026-12-19T16:30:00+05:30"}})
}

#[test]
fn nothing_at_all_and_no_login() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    let mut live = FakeLive {
        answer: LiveAnswer::Offline,
        tokens: vec![],
    };
    assert_eq!(
        read(&h.paths, now, &TZ, &mut live, false),
        Err(NO_USAGE_YET.to_string())
    );
    assert!(live.tokens.is_empty()); // no credentials file: nothing sent
    assert_eq!(h.state().unwrap()["liveError"], "no-login");
}

#[test]
fn old_copy_triggers_one_live_check_and_the_token_is_not_stored() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 6.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    h.login(now + 8.0 * H);
    let mut live = FakeLive {
        answer: LiveAnswer::Body(live_body()),
        tokens: vec![],
    };
    let out = read(&h.paths, now, &TZ, &mut live, false).unwrap();
    assert_eq!(live.tokens, vec!["sk-ant-oat-test".to_string()]);
    assert_eq!(out.fetched_at_ms, now);
    assert_eq!(out.weekly.unwrap().used, 33.0);
    let state_text = std::fs::read_to_string(&h.paths.state).unwrap();
    assert!(
        !state_text.contains("sk-ant"),
        "the token must never be written"
    );
    assert_eq!(
        h.state().unwrap()["nextAttemptMs"].as_f64(),
        Some(now + 5.0 * 60000.0)
    );

    // A minute later nothing is due: the answer is fresh.
    let mut no_live = NoLive;
    read(&h.paths, now + 60000.0, &TZ, &mut no_live, false).unwrap();
}

#[test]
fn fresh_copy_needs_no_live_check() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 4.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    h.login(now + 8.0 * H);
    read(&h.paths, now, &TZ, &mut NoLive, false).unwrap();
}

#[test]
fn at_most_every_five_minutes_whatever_the_outcome() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 60.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    h.login(now + 8.0 * H);
    let mut live = FakeLive {
        answer: LiveAnswer::Offline,
        tokens: vec![],
    };
    let out = read(&h.paths, now, &TZ, &mut live, false).unwrap();
    assert_eq!(out.live_error, Some(LiveError::Offline));
    read(&h.paths, now + 4.0 * 60000.0, &TZ, &mut live, false).unwrap();
    assert_eq!(live.tokens.len(), 1);
    read(&h.paths, now + 5.0 * 60000.0, &TZ, &mut live, false).unwrap();
    assert_eq!(live.tokens.len(), 2);
}

#[test]
fn slow_down_waits_at_least_fifteen_minutes_and_at_most_an_hour() {
    for (retry_after, wait) in [
        (None, 15.0),
        (Some("1800"), 30.0),
        (Some("99999"), 60.0),
        (Some("soon"), 15.0),
    ] {
        let h = home();
        let now = at(2026, 12, 17, 12, 0);
        h.saved_copy(now - 60.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
        h.login(now + 8.0 * H);
        let answer = LiveAnswer::Status {
            code: 429,
            retry_after: retry_after.map(str::to_owned),
        };
        let out = read(
            &h.paths,
            now,
            &TZ,
            &mut FakeLive {
                answer,
                tokens: vec![],
            },
            false,
        )
        .unwrap();
        assert_eq!(out.live_error, Some(LiveError::SlowDown));
        assert_eq!(
            h.state().unwrap()["nextAttemptMs"].as_f64(),
            Some(now + wait * 60000.0)
        );
    }
}

#[test]
fn refused_login_pauses_and_reports_the_expiry() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 60.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    h.login(now + 8.0 * H);
    let answer = LiveAnswer::Status {
        code: 401,
        retry_after: None,
    };
    let out = read(
        &h.paths,
        now,
        &TZ,
        &mut FakeLive {
            answer,
            tokens: vec![],
        },
        false,
    )
    .unwrap();
    assert_eq!(out.live_error, Some(LiveError::LoginExpired));
    assert_eq!(out.login_expires_at_ms, Some(now + 8.0 * H));
    assert_eq!(
        h.state().unwrap()["nextAttemptMs"].as_f64(),
        Some(now + 15.0 * 60000.0)
    );
}

#[test]
fn expired_login_is_not_used_or_renewed() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 60.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    h.login(now + 30000.0); // expires within a minute
    let mut live = FakeLive {
        answer: LiveAnswer::Body(live_body()),
        tokens: vec![],
    };
    let out = read(&h.paths, now, &TZ, &mut live, false).unwrap();
    assert!(live.tokens.is_empty());
    assert_eq!(out.live_error, Some(LiveError::LoginExpired));
    assert_eq!(out.login_expires_at_ms, Some(now + 30000.0));
    let creds = read_json(&h.paths.credentials).unwrap();
    assert_eq!(
        creds["claudeAiOauth"]["expiresAt"].as_f64(),
        Some(now + 30000.0)
    ); // untouched
}

#[test]
fn unexpected_answer_keeps_the_old_numbers() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 60.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    h.login(now + 8.0 * H);
    let answer = LiveAnswer::Body(json!({"something": "else"}));
    let out = read(
        &h.paths,
        now,
        &TZ,
        &mut FakeLive {
            answer,
            tokens: vec![],
        },
        false,
    )
    .unwrap();
    assert_eq!(out.live_error, Some(LiveError::Unexpected));
    assert_eq!(out.weekly.unwrap().used, 20.0);
}

#[test]
fn missing_credentials_file_is_handled() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 60.0 * 60000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    let out = read(&h.paths, now, &TZ, &mut NoLive, false).unwrap();
    assert_eq!(out.live_error, Some(LiveError::NoLogin));
    assert_eq!(out.weekly.unwrap().used, 20.0);
}

#[test]
fn utf8_bom_in_claude_json_is_accepted() {
    let h = home();
    let now = at(2026, 12, 17, 12, 0);
    h.saved_copy(now - 1000.0, 20.0, at(2026, 12, 19, 16, 30), None);
    let text = std::fs::read_to_string(&h.paths.config).unwrap();
    std::fs::write(&h.paths.config, format!("\u{feff}{text}")).unwrap();
    assert!(read(&h.paths, now, &TZ, &mut NoLive, false).is_ok());
}
