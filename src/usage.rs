//! How much of the plan's usage limits is used.

use std::path::Path;

use crate::Error;
use crate::settings::{Settings, WidgetItem};
use crate::status::{RateLimit, StatusJson};
use crate::system::System;
use crate::transcript;
use crate::usage_cache;

/// How long a session's limit lasts, which the original calls a block.
pub const SESSION_MS: f64 = 5.0 * 60.0 * 60.0 * 1000.0;
pub const WEEK_MS: f64 = 7.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// How long the status's percents are taken for current.
const STATUS_TRUSTED_MS: f64 = 3.0 * 60.0 * 1000.0;

/// How far apart the status and the API may put the end of one window.
const SAME_WINDOW_MS: f64 = 60.0 * 1000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub session: Limit,
    pub weekly: Limit,
    pub fable: Limit,
    /// Why something needed is missing.
    pub error: Option<UsageError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsageError {
    NoCredentials,
    Timeout,
    RateLimited,
    ApiError,
    ParseError,
}

impl UsageError {
    pub fn message(self) -> &'static str {
        match self {
            UsageError::NoCredentials => "[No credentials]",
            UsageError::Timeout => "[Timeout]",
            UsageError::RateLimited => "[Rate limited]",
            UsageError::ApiError => "[API Error]",
            UsageError::ParseError => "[Parse Error]",
        }
    }

    /// Whether the original's cache can name an error so.
    pub fn is_name(name: &str) -> bool {
        matches!(
            name,
            "no-credentials" | "timeout" | "rate-limited" | "api-error" | "parse-error"
        )
    }
}

/// One usage limit.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Limit {
    pub used_percent: Option<f64>,
    /// When its window ends, in milliseconds since the Unix epoch. NaN when the
    /// API sent something else than a date.
    pub resets_at_ms: Option<f64>,
}

impl Limit {
    /// The elapsed share of the limit's week, in percent.
    pub fn elapsed_percent_of_week(&self, now_ms: f64) -> Option<f64> {
        let start_ms = self.resets_at_ms.filter(|ms| !ms.is_nan())? - WEEK_MS;
        Some((now_ms - start_ms).clamp(0.0, WEEK_MS) / WEEK_MS * 100.0)
    }
}

/// A value that widgets show, by the limit it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    SessionReset,
    WeeklyPercent,
    WeeklyReset,
    FablePercent,
    FableReset,
}

/// A value an item needs.
struct Need {
    field: Field,
    /// Whether the line shows why it is missing.
    is_essential: bool,
}

fn needs(item: &WidgetItem, reported: &Usage) -> Vec<Need> {
    let need = |field, is_essential| Need {
        field,
        is_essential,
    };
    let mut needs = Vec::new();
    match item.kind.as_str() {
        "weekly-usage" => {
            needs.push(need(Field::WeeklyPercent, true));
            if shows_cursor(item) {
                needs.push(need(Field::WeeklyReset, true));
            }
        }
        "fable-weekly-usage" => {
            needs.push(need(Field::FablePercent, true));
            // The weekly limit's stands in for it
            if shows_cursor(item) && reported.weekly.resets_at_ms.is_none() {
                needs.push(need(Field::FableReset, true));
            }
        }
        "weekly-reset-timer" => needs.push(need(Field::WeeklyReset, false)),
        "block-timer" => needs.push(need(Field::SessionReset, false)),
        _ => {}
    }
    needs
}

fn is_usage_widget(item: &WidgetItem) -> bool {
    matches!(
        item.kind.as_str(),
        "weekly-usage" | "fable-weekly-usage" | "weekly-reset-timer" | "block-timer"
    )
}

/// The usage the lines' widgets show, or `None` when none shows any.
///
/// What the status lacks comes from the usage API. So does a newer percent when
/// the session has been idle, as other sessions use up the limits meanwhile.
pub fn load(
    settings: &Settings,
    status: &StatusJson,
    system: &dyn System,
) -> Result<Option<Usage>, Error> {
    let items = || settings.lines.iter().flatten();
    if !items().any(is_usage_widget) {
        return Ok(None);
    }

    let now_ms = system.now_ms();
    let reported = reported_usage(status)?;
    let needs: Vec<_> = items().flat_map(|item| needs(item, &reported)).collect();
    let shows_percent = needs.iter().any(|need| need.field == Field::WeeklyPercent);
    let idle_since_ms = if shows_percent && reported.weekly.used_percent.is_some() {
        idle_since_ms(status, now_ms)
    } else {
        None
    };
    let missing: Vec<_> = needs
        .iter()
        .filter(|need| match need.field {
            Field::SessionReset => reported.session.resets_at_ms.is_none(),
            Field::WeeklyPercent => reported.weekly.used_percent.is_none(),
            Field::WeeklyReset => reported.weekly.resets_at_ms.is_none(),
            Field::FablePercent | Field::FableReset => true,
        })
        .collect();
    let mut fields: Vec<_> = missing.iter().map(|need| need.field).collect();
    if idle_since_ms.is_some() {
        fields.push(Field::WeeklyPercent);
    }
    if fields.is_empty() {
        return Ok(Some(reported));
    }

    let answer = usage_cache::read(system, &fields)?;
    let answered = answer.limits;
    let is_answer_newer = answer.error.is_none()
        && idle_since_ms
            .is_some_and(|idle_since_ms| answer.fetched_at_ms.is_some_and(|ms| ms > idle_since_ms));
    let merge = |reported: Limit, answered: Limit| {
        if is_answer_newer && says_more(&reported, &answered, now_ms) {
            return answered;
        }
        Limit {
            used_percent: reported.used_percent.or(answered.used_percent),
            resets_at_ms: reported.resets_at_ms.or(answered.resets_at_ms),
        }
    };
    Ok(Some(Usage {
        session: merge(reported.session, answered.session),
        weekly: merge(reported.weekly, answered.weekly),
        fable: answered.fable,
        // Without a newer percent, the status's still stands
        error: answer
            .error
            .filter(|_| missing.iter().any(|need| need.is_essential)),
    }))
}

/// Whether the API's limit says more than what the status reported before the
/// session went idle.
fn says_more(reported: &Limit, answered: &Limit, now_ms: f64) -> bool {
    let (Some(reported_percent), Some(answered_percent)) =
        (reported.used_percent, answered.used_percent)
    else {
        return false;
    };
    let reported_reset = reported.resets_at_ms.unwrap_or(f64::NAN);
    let answered_reset = answered.resets_at_ms.unwrap_or(f64::NAN);
    if (reported_reset - answered_reset).abs() <= SAME_WINDOW_MS {
        // Usage only grows within a window, so less is another login's
        return answered_percent >= reported_percent;
    }
    // The API sends no reset time for a window nothing has used yet
    let is_current = answered_reset.is_nan() || answered_reset > now_ms;
    reported_reset <= now_ms && is_current
}

/// Whether the item marks the elapsed time, which needs the reset time.
pub fn shows_cursor(item: &WidgetItem) -> bool {
    item.metadata
        .get("cursor")
        .is_some_and(|value| value == "true")
}

fn reported_usage(status: &StatusJson) -> Result<Usage, Error> {
    Ok(Usage {
        session: reported_limit(status.session_limit())?,
        weekly: reported_limit(status.weekly_limit())?,
        ..Usage::default()
    })
}

fn reported_limit(limit: Option<&RateLimit>) -> Result<Limit, Error> {
    let Some(limit) = limit else {
        return Ok(Limit::default());
    };
    let resets_at_ms = match limit.resets_at() {
        // The range of a JavaScript Date, outside which the original fails
        Some(seconds) if (seconds * 1000.0).abs() > 8.64e15 => {
            let reason = "a resets_at in rate_limits is out of range";
            return Err(Error::InvalidStatus(reason.into()));
        }
        seconds => seconds.map(|seconds| (seconds * 1000.0).trunc()),
    };
    Ok(Limit {
        used_percent: limit.used_percentage(),
        resets_at_ms,
    })
}

/// When the session's last response came, and the status's percents with it, if
/// that is long ago. Without a response to date them by, they stand.
fn idle_since_ms(status: &StatusJson, now_ms: f64) -> Option<f64> {
    let path = status.transcript_path.as_deref()?;
    transcript::last_response_at_ms(Path::new(path))
        .filter(|responded_at_ms| now_ms - responded_at_ms > STATUS_TRUSTED_MS)
}

/// The cases of src/utils/__tests__/usage-prefetch.test.ts for the weekly limit,
/// with the usage API's cache in place of a mocked fetch, and
/// those of usage.test.ts for its window.
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::Duration;

    use crate::node;
    use crate::test_support::{FakeSystem, set_mtime};

    const NOW_MS: f64 = 1_793_196_000_000.0;
    const RESET_SECONDS: u64 = 1_793_455_200;

    /// A machine with a login and nothing cached.
    fn logged_in() -> FakeSystem {
        let system = FakeSystem::new([]);
        system.set_now(NOW_MS);
        let directory = system.home_dir().unwrap().join(".claude");
        fs::create_dir(&directory).unwrap();
        let login = r#"{"claudeAiOauth":{"accessToken":"token"}}"#;
        fs::write(directory.join(".credentials.json"), login).unwrap();
        system
    }

    fn load_at_now(item: &str, status: &str) -> Result<Option<Usage>, Error> {
        load_with(&logged_in(), item, status)
    }

    /// Whether loading asks the API, which then fails.
    fn asks(item: &str, status: &str) -> bool {
        let system = logged_in();
        system.fail_request();
        load_with(&system, item, status).unwrap();
        !system.requests().is_empty()
    }

    fn from_status(weekly: Limit) -> Result<Option<Usage>, Error> {
        Ok(Some(Usage {
            weekly,
            ..Usage::default()
        }))
    }

    fn load_with(system: &FakeSystem, item: &str, status: &str) -> Result<Option<Usage>, Error> {
        let settings = format!(r#"{{"version":4,"lines":[[{item}]]}}"#);
        load(
            &Settings::parse(&settings).unwrap(),
            &StatusJson::parse(status).unwrap(),
            system,
        )
    }

    const WEEKLY: &str = r#"{"type":"weekly-usage"}"#;
    const WITH_CURSOR: &str = r#"{"type":"weekly-usage","metadata":{"cursor":"true"}}"#;

    #[test]
    fn needs_nothing_without_a_usage_widget() {
        assert_eq!(load_at_now(r#"{"type":"model"}"#, "{}"), Ok(None));
    }

    #[test]
    fn reads_the_weekly_limit_from_the_status() {
        let status = format!(
            r#"{{"rate_limits":{{"seven_day":{{"used_percentage":50,"resets_at":{RESET_SECONDS}.0009}}}}}}"#
        );
        let weekly = Limit {
            used_percent: Some(50.0),
            resets_at_ms: Some(1_793_455_200_000.0),
        };
        for item in [WEEKLY, WITH_CURSOR] {
            assert_eq!(load_at_now(item, &status), from_status(weekly));
        }
    }

    #[test]
    fn needs_the_reset_time_only_for_a_cursor() {
        let status = r#"{"rate_limits":{"seven_day":{"used_percentage":0}}}"#;
        let weekly = Limit {
            used_percent: Some(0.0),
            resets_at_ms: None,
        };
        assert_eq!(load_at_now(WEEKLY, status), from_status(weekly));
        assert!(asks(WITH_CURSOR, status));
    }

    #[test]
    fn needs_the_api_without_a_percent() {
        for status in [
            "{}",
            r#"{"rate_limits":null}"#,
            r#"{"rate_limits":{}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":1}}}"#,
            r#"{"rate_limits":{"seven_day":{}}}"#,
            r#"{"rate_limits":{"seven_day":{"used_percentage":null,"resets_at":1}}}"#,
        ] {
            assert!(asks(WEEKLY, status), "{status}");
        }
    }

    #[test]
    fn rejects_a_reset_time_no_date_can_hold() {
        for limit in ["five_hour", "seven_day"] {
            let status = format!(r#"{{"rate_limits":{{"{limit}":{{"resets_at":1e20}}}}}}"#);
            let usage = load_at_now(WEEKLY, &status);
            assert!(matches!(usage, Err(Error::InvalidStatus(_))));
        }
    }

    #[test]
    fn needs_the_api_once_the_last_response_is_over_three_minutes_old() {
        // NOW_MS is 2026-10-28T14:00:00Z
        for (response, is_current) in [
            (
                r#"{"type":"assistant","timestamp":"2026-10-28T13:58:00Z"}"#,
                true,
            ),
            (
                r#"{"type":"assistant","timestamp":"2026-10-28T13:57:00Z"}"#,
                true,
            ),
            (
                r#"{"type":"assistant","timestamp":"2026-10-28T13:56:59.999Z"}"#,
                false,
            ),
            ("", true),
        ] {
            let system = logged_in();
            system.fail_request();
            let path = system.home_dir().unwrap().join("session.jsonl");
            let status = serde_json::json!({
                "transcript_path": path,
                "rate_limits": { "seven_day": { "used_percentage": 50 } },
            })
            .to_string();
            let user = r#"{"type":"user","timestamp":"2026-10-28T12:30:00Z"}"#;
            std::fs::write(&path, format!("{user}\n{response}\n")).unwrap();
            load_with(&system, WEEKLY, &status).unwrap();
            assert_eq!(system.requests().is_empty(), is_current, "{response}");
        }
    }

    #[test]
    fn asks_for_what_the_other_widgets_need() {
        const FABLE: &str = r#"{"type":"fable-weekly-usage"}"#;
        const FABLE_CURSOR: &str = r#"{"type":"fable-weekly-usage","metadata":{"cursor":"true"}}"#;
        const TIMER: &str = r#"{"type":"weekly-reset-timer"}"#;
        let limit = |limit: &str| format!(r#"{{"rate_limits":{{"seven_day":{{{limit}}}}}}}"#);
        let full = limit(&format!(
            r#""used_percentage":5,"resets_at":{RESET_SECONDS}"#
        ));
        let without_reset = limit(r#""used_percentage":5"#);
        for item in [FABLE, FABLE_CURSOR] {
            assert!(asks(item, &full));
        }
        assert!(!asks(TIMER, &full));
        assert!(asks(TIMER, &without_reset));

        // The timer alone doesn't make the failure an error
        let error = |items: &str| {
            let system = logged_in();
            system.fail_request();
            let usage = load_with(&system, items, &without_reset);
            usage.unwrap().unwrap().error
        };
        assert_eq!(error(TIMER), None);
        assert_eq!(
            error(&format!("{TIMER},{FABLE}")),
            Some(UsageError::ApiError)
        );
    }

    #[test]
    fn asks_for_the_sessions_reset_time_without_an_error() {
        const TIMER: &str = r#"{"type":"block-timer"}"#;
        let status = r#"{"rate_limits":{"five_hour":{"used_percentage":5,"resets_at":9}}}"#;
        let usage = load_at_now(TIMER, status).unwrap().unwrap();
        assert_eq!(usage.session.resets_at_ms, Some(9000.0));
        assert!(asks(TIMER, "{}"));
        let system = logged_in();
        system.fail_request();
        let usage = load_with(&system, TIMER, "{}");
        assert_eq!(usage, Ok(Some(Usage::default())));
    }

    /// Loads for a session idle for 20 minutes, with 50% reported and an API
    /// answer that is `age` seconds old. The times are in seconds from now.
    fn load_idle(reported_reset: i64, answer: (f64, Option<i64>), age: u64) -> Limit {
        let system = logged_in();
        let home = system.home_dir().unwrap();
        let transcript = home.join("session.jsonl");
        // NOW_MS is 2026-10-28T14:00:00Z
        let response = r#"{"type":"assistant","timestamp":"2026-10-28T13:40:00Z"}"#;
        fs::write(&transcript, response).unwrap();

        let now = NOW_MS as i64 / 1000;
        let (percent, reset) = answer;
        let reset = reset.map(|reset| {
            let time = (14 * 3600 + reset) % 86_400;
            let day = 28 + (14 * 3600 + reset) / 86_400;
            let (hour, minute, second) = (time / 3600, time / 60 % 60, time % 60);
            format!("2026-10-{day}T{hour:02}:{minute:02}:{second:02}Z")
        });
        let cache = serde_json::json!({
            "weeklyUsage": percent,
            "weeklyResetAt": reset,
            "tokenHash": node::sha256_hex("token", 16),
        });
        let name = node::sha256_hex(home.join(".claude").to_str().unwrap(), 16);
        let directory = system.cache_dir().unwrap();
        fs::create_dir(&directory).unwrap();
        let path = directory.join(format!("usage-{name}.json"));
        fs::write(&path, cache.to_string()).unwrap();
        set_mtime(&path, Duration::from_secs(now as u64 - age));
        // Keeps an old answer in use
        let lock = format!(r#"{{"blockedUntil":{}}}"#, now + 10);
        fs::write(directory.join(format!("usage-{name}.lock")), lock).unwrap();

        let status = serde_json::json!({
            "transcript_path": transcript,
            "rate_limits": {
                "seven_day": { "used_percentage": 50, "resets_at": now + reported_reset },
            },
        });
        let usage = load_with(&system, WEEKLY, &status.to_string());
        let usage = usage.unwrap().unwrap();
        assert_eq!(usage.error, None);
        usage.weekly
    }

    #[test]
    fn takes_a_newer_percent_for_an_idle_session() {
        const HOUR: i64 = 3600;
        for (reported_reset, answer, age, expected) in [
            (HOUR, (55.0, Some(HOUR)), 60, 55.0),
            (HOUR, (55.0, Some(HOUR + 60)), 60, 55.0),
            (HOUR, (50.0, Some(HOUR)), 60, 50.0),
            // Older than the session's last response
            (HOUR, (55.0, Some(HOUR)), 30 * 60, 50.0),
            // Another login's
            (HOUR, (10.0, Some(HOUR)), 60, 50.0),
            // A window that the reported one hasn't reached
            (HOUR, (55.0, Some(HOUR + 61)), 60, 50.0),
            (HOUR, (55.0, None), 60, 50.0),
            // The reported window is over
            (-600, (3.0, Some(2 * HOUR)), 60, 3.0),
            (-600, (0.0, None), 60, 0.0),
        ] {
            let limit = load_idle(reported_reset, answer, age);
            assert_eq!(limit.used_percent, Some(expected), "{answer:?} {age}");
        }
        // The window comes with the percent
        assert_eq!(load_idle(-600, (0.0, None), 60).resets_at_ms, None);
    }

    #[test]
    fn keeps_the_reported_percent_when_the_api_has_no_answer() {
        let system = FakeSystem::new([]);
        system.set_now(NOW_MS);
        let path = system.home_dir().unwrap().join("session.jsonl");
        let response = r#"{"type":"assistant","timestamp":"2026-10-28T13:40:00Z"}"#;
        fs::write(&path, response).unwrap();
        let status = serde_json::json!({
            "transcript_path": path,
            "rate_limits": { "seven_day": { "used_percentage": 50 } },
        })
        .to_string();
        let weekly = Limit {
            used_percent: Some(50.0),
            resets_at_ms: None,
        };
        assert_eq!(load_with(&system, WEEKLY, &status), from_status(weekly));
        // The cursor's reset time is missing for real
        let usage = load_with(&system, WITH_CURSOR, &status).unwrap().unwrap();
        assert_eq!(usage.weekly, weekly);
        assert_eq!(usage.error, Some(UsageError::NoCredentials));
    }

    #[test]
    fn measures_the_elapsed_share_of_the_week() {
        for (resets_in_ms, expected) in [(WEEK_MS / 4.0, 75.0), (-1.0, 100.0), (WEEK_MS * 2.0, 0.0)]
        {
            let limit = Limit {
                used_percent: None,
                resets_at_ms: Some(NOW_MS + resets_in_ms),
            };
            assert_eq!(limit.elapsed_percent_of_week(NOW_MS), Some(expected));
        }
        assert_eq!(Limit::default().elapsed_percent_of_week(NOW_MS), None);
    }
}
