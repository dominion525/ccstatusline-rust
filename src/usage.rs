//! How much of the plan's usage limits is used.

use std::path::Path;

use crate::Error;
use crate::daily_spend;
use crate::number_format::Currency;
use crate::session_forecast::{self, Forecast};
use crate::settings::{Settings, WidgetItem};
use crate::status::{RateLimit, StatusJson};
use crate::system::System;
use crate::transcript;
use crate::usage_cache::{self, Answer, KnownLogin};
use crate::widgets::{is_flag_enabled, is_hidden};

/// How long a session's limit lasts, which the original calls a block.
pub const SESSION_MS: f64 = 5.0 * 60.0 * 60.0 * 1000.0;
pub const WEEK_MS: f64 = 7.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// How long the status's percents are taken for current.
const STATUS_TRUSTED_MS: f64 = 3.0 * 60.0 * 1000.0;

/// How far apart the status and the API may put the end of one window.
const SAME_WINDOW_MS: f64 = 60.0 * 1000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub limits: Limits,
    /// The session's used share by the API alone, unless its answer is old. The
    /// status's is from the session's last response, so it can stop short of a
    /// limit that other sessions reached.
    pub api_session_percent: Option<f64>,
    /// Where the session's usage is heading, if a widget shows it.
    pub forecast: Option<Forecast>,
    /// The extra usage since the day began, if a widget shows it and it is known.
    pub spent_today_cents: Option<f64>,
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

    /// How the original's files name it.
    pub fn name(self) -> &'static str {
        match self {
            UsageError::NoCredentials => "no-credentials",
            UsageError::Timeout => "timeout",
            UsageError::RateLimited => "rate-limited",
            UsageError::ApiError => "api-error",
            UsageError::ParseError => "parse-error",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let all = [
            UsageError::NoCredentials,
            UsageError::Timeout,
            UsageError::RateLimited,
            UsageError::ApiError,
            UsageError::ParseError,
        ];
        all.into_iter().find(|error| error.name() == name)
    }
}

/// The windows of time that the plan limits usage in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Session,
    Weekly,
    // The week's usage of one model
    Sonnet,
    Opus,
    Fable,
}

impl Window {
    const ALL: [Window; 5] = [
        Window::Session,
        Window::Weekly,
        Window::Sonnet,
        Window::Opus,
        Window::Fable,
    ];

    fn is_for_one_model(self) -> bool {
        matches!(self, Window::Sonnet | Window::Opus | Window::Fable)
    }
}

/// The limit of each window, and that of the spending beyond them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Limits {
    pub session: Limit,
    pub weekly: Limit,
    pub sonnet: Limit,
    pub opus: Limit,
    pub fable: Limit,
    pub extra: ExtraUsage,
}

/// The spending beyond the plan's limits, by month.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ExtraUsage {
    pub is_enabled: Option<bool>,
    pub limit_cents: Option<f64>,
    pub used_cents: Option<f64>,
    /// The used share of the limit, in percent.
    pub utilization: Option<f64>,
    pub currency: Option<Currency>,
}

impl Limits {
    /// Without extra usage.
    pub fn from_fn(mut limit: impl FnMut(Window) -> Limit) -> Self {
        Limits {
            session: limit(Window::Session),
            weekly: limit(Window::Weekly),
            sonnet: limit(Window::Sonnet),
            opus: limit(Window::Opus),
            fable: limit(Window::Fable),
            extra: ExtraUsage::default(),
        }
    }

    pub fn get(&self, window: Window) -> Limit {
        match window {
            Window::Session => self.session,
            Window::Weekly => self.weekly,
            Window::Sonnet => self.sonnet,
            Window::Opus => self.opus,
            Window::Fable => self.fable,
        }
    }

    /// When the window ends. One model's ends with the week of all models when
    /// it has no time of its own.
    pub fn resets_at_ms(&self, window: Window) -> Option<f64> {
        let own = self.get(window).resets_at_ms;
        if window.is_for_one_model() {
            own.or(self.weekly.resets_at_ms)
        } else {
            own
        }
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

/// A value that widgets show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Percent(Window),
    Reset(Window),
    ExtraEnabled,
    ExtraLimit,
    ExtraUsed,
    ExtraUtilization,
}

/// A value an item needs.
struct Need {
    field: Field,
    /// Whether the line shows why it is missing.
    is_essential: bool,
}

/// The window whose used share the widget shows.
fn percent_window(kind: &str) -> Option<Window> {
    Some(match kind {
        "session-usage" => Window::Session,
        "weekly-usage" => Window::Weekly,
        "weekly-sonnet-usage" => Window::Sonnet,
        "weekly-opus-usage" => Window::Opus,
        "fable-weekly-usage" => Window::Fable,
        _ => return None,
    })
}

fn needs(item: &WidgetItem, reported: &Limits) -> Vec<Need> {
    let need = |field, is_essential| Need {
        field,
        is_essential,
    };
    if let Some(window) = percent_window(&item.kind) {
        let mut needs = vec![need(Field::Percent(window), true)];
        if shows_cursor(item) && reported.resets_at_ms(window).is_none() {
            needs.push(need(Field::Reset(window), true));
        }
        return needs;
    }
    match item.kind.as_str() {
        "weekly-limit-timer" => vec![
            need(Field::Percent(Window::Weekly), false),
            need(Field::Reset(Window::Weekly), false),
        ],
        "fable-weekly-limit-timer" => {
            let mut needs = vec![need(Field::Percent(Window::Fable), false)];
            if reported.resets_at_ms(Window::Fable).is_none() {
                needs.push(need(Field::Reset(Window::Fable), false));
            }
            needs
        }
        "weekly-reset-timer" => vec![need(Field::Reset(Window::Weekly), false)],
        "block-forecast" | "block-limit-timer" => vec![
            need(Field::Percent(Window::Session), false),
            need(Field::Reset(Window::Session), false),
        ],
        "block-timer" | "reset-timer" => vec![need(Field::Reset(Window::Session), false)],
        "extra-usage-utilization" => vec![
            need(Field::ExtraEnabled, true),
            need(Field::ExtraUtilization, true),
        ],
        "extra-usage-used" | "extra-usage-today" => vec![
            need(Field::ExtraEnabled, true),
            need(Field::ExtraUsed, true),
        ],
        "extra-usage-limit" => vec![
            need(Field::ExtraEnabled, true),
            need(Field::ExtraLimit, true),
        ],
        "extra-usage-remaining" | "extra-usage-daily-budget" => vec![
            need(Field::ExtraEnabled, true),
            need(Field::ExtraLimit, true),
            need(Field::ExtraUsed, true),
        ],
        _ => Vec::new(),
    }
}

fn is_usage_widget(item: &WidgetItem) -> bool {
    // Those of the spend limit show only what the status has
    matches!(
        item.kind.as_str(),
        "spend-limit-usage" | "spend-limit-amount"
    ) || !needs(item, &Limits::default()).is_empty()
}

/// Whether the item shows or hides by whether the session's limit is reached.
fn follows_session_limit(item: &WidgetItem) -> bool {
    match item.kind.as_str() {
        "session-usage" => is_hidden(item, "at-limit"),
        "reset-timer" => is_hidden(item, "under-limit"),
        _ => false,
    }
}

/// The usage the lines' widgets show, or `None` when none shows any.
///
/// What the status lacks comes from the usage API. So does a newer percent when
/// the session has been idle, as other sessions use up the limits meanwhile.
pub fn load(
    settings: &Settings,
    status: &StatusJson,
    system: &dyn System,
    login: &KnownLogin,
) -> Result<Option<Usage>, Error> {
    let items = || settings.lines.iter().flatten();
    if !items().any(is_usage_widget) {
        return Ok(None);
    }

    let now_ms = system.now_ms();
    let reported = reported_limits(status)?;
    let needs: Vec<_> = items().flat_map(|item| needs(item, &reported)).collect();
    let follows_session_limit = items().any(follows_session_limit);
    let is_needed = |field| {
        needs.iter().any(|need| need.field == field)
            || follows_session_limit && field == Field::Percent(Window::Session)
    };
    // The percents the status supplies, which are out of date once it is idle
    let supplied: Vec<_> = Window::ALL
        .into_iter()
        .filter(|&window| reported.get(window).used_percent.is_some())
        .map(Field::Percent)
        .filter(|&field| is_needed(field))
        .collect();
    let idle_since_ms = if supplied.is_empty() {
        None
    } else {
        idle_since_ms(status, now_ms)
    };
    let missing: Vec<_> = needs
        .iter()
        .filter(|need| match need.field {
            Field::Percent(window) => reported.get(window).used_percent.is_none(),
            Field::Reset(window) => reported.get(window).resets_at_ms.is_none(),
            // Only the API knows them
            Field::ExtraEnabled
            | Field::ExtraLimit
            | Field::ExtraUsed
            | Field::ExtraUtilization => true,
        })
        .collect();
    let mut fields: Vec<_> = missing.iter().map(|need| need.field).collect();
    if idle_since_ms.is_some() {
        fields.extend(supplied);
    }
    let shows_forecast =
        items().any(|item| matches!(item.kind.as_str(), "block-forecast" | "block-limit-timer"));
    if follows_session_limit {
        fields.push(Field::Percent(Window::Session));
    }

    let answer = if fields.is_empty() {
        Answer::default()
    } else {
        usage_cache::read(system, &fields, login)?
    };
    let is_answer_newer = answer.error.is_none()
        && idle_since_ms
            .is_some_and(|idle_since_ms| answer.fetched_at_ms.is_some_and(|ms| ms > idle_since_ms));
    let is_newer = |window| {
        is_answer_newer && says_more(&reported.get(window), &answer.limits.get(window), now_ms)
    };
    let mut limits = Limits::from_fn(|window| {
        let (reported, answered) = (reported.get(window), answer.limits.get(window));
        if is_newer(window) {
            return answered;
        }
        Limit {
            used_percent: reported.used_percent.or(answered.used_percent),
            resets_at_ms: reported.resets_at_ms.or(answered.resets_at_ms),
        }
    });
    limits.extra = answer.limits.extra;
    // Without a newer percent, the status's still stands
    let is_error_shown = missing.iter().any(|need| need.is_essential);
    let session = answer.limits.session;
    // The API sends no reset time for a window nothing has used yet
    let is_session_current = session
        .resets_at_ms
        .is_none_or(|ms| ms.is_nan() || ms > now_ms);
    let is_usable = is_session_current
        && !answer.has_outlived_refresh
        && (answer.error.is_none() || is_error_shown);
    let mut usage = Usage {
        limits,
        api_session_percent: session
            .used_percent
            .filter(|_| follows_session_limit && is_usable),
        forecast: None,
        spent_today_cents: None,
        error: answer.error.filter(|_| is_error_shown),
    };
    if items().any(|item| item.kind == "extra-usage-today")
        && let Some(used_cents) = limits.extra.used_cents
        && let Some(login) = usage_cache::login_once(system, login)?
        && let Some(fetched_at_ms) = answer.fetched_at_ms
    {
        usage.spent_today_cents = daily_spend::observe(system, login, used_cents, fetched_at_ms);
    }
    if shows_forecast {
        let is_percent_answered =
            reported.session.used_percent.is_none() || is_newer(Window::Session);
        let answered_at_ms = is_percent_answered.then_some(answer.fetched_at_ms);
        usage.forecast = forecast(status, system, &usage, answered_at_ms, login)?;
    }
    Ok(Some(usage))
}

/// Forecasts the session's usage. `answered_at_ms` is of the API's answer, if the
/// session's percent is from it.
fn forecast(
    status: &StatusJson,
    system: &dyn System,
    usage: &Usage,
    answered_at_ms: Option<Option<f64>>,
    login: &KnownLogin,
) -> Result<Option<Forecast>, Error> {
    let session = usage.limits.session;
    let (Some(percent), Some(resets_at_ms)) = (session.used_percent, session.resets_at_ms) else {
        return Ok(None);
    };
    if resets_at_ms.is_nan() || resets_at_ms <= system.now_ms() {
        return Ok(None);
    }
    let login = usage_cache::login_once(system, login)?;
    let seen_at_ms = || match answered_at_ms {
        Some(answered_at_ms) => answered_at_ms,
        None => transcript::last_response_at_ms(Path::new(status.transcript_path.as_deref()?)),
    };
    let forecast = session_forecast::record_and_forecast(
        system,
        login.map(|login| login.hash.as_str()),
        percent,
        resets_at_ms,
        seen_at_ms,
    );
    // The API can know that the limit is reached before this session does
    let is_at_limit = usage
        .api_session_percent
        .is_some_and(|percent| percent >= 100.0);
    Ok(forecast.filter(|_| !is_at_limit))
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
    is_flag_enabled(item, "cursor")
}

fn reported_limits(status: &StatusJson) -> Result<Limits, Error> {
    Ok(Limits {
        session: reported_limit(status.session_limit())?,
        weekly: reported_limit(status.weekly_limit())?,
        sonnet: reported_limit(status.sonnet_limit())?,
        opus: reported_limit(status.opus_limit())?,
        // Only the API knows it
        fable: Limit::default(),
        extra: ExtraUsage::default(),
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
        let limits = Limits {
            weekly,
            ..Limits::default()
        };
        Ok(Some(Usage {
            limits,
            ..Usage::default()
        }))
    }

    fn load_with(system: &FakeSystem, item: &str, status: &str) -> Result<Option<Usage>, Error> {
        let settings = format!(r#"{{"version":4,"lines":[[{item}]]}}"#);
        load(
            &Settings::parse(&settings).unwrap(),
            &StatusJson::parse(status).unwrap(),
            system,
            &KnownLogin::new(),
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
        assert_eq!(usage.limits.session.resets_at_ms, Some(9000.0));
        assert!(asks(TIMER, "{}"));
        let system = logged_in();
        system.fail_request();
        let usage = load_with(&system, TIMER, "{}");
        assert_eq!(usage, Ok(Some(Usage::default())));
    }

    #[test]
    fn reads_the_limits_of_one_model() {
        const SONNET: &str = r#"{"type":"weekly-sonnet-usage"}"#;
        const SONNET_CURSOR: &str =
            r#"{"type":"weekly-sonnet-usage","metadata":{"cursor":"true"}}"#;
        const OPUS: &str = r#"{"type":"weekly-opus-usage"}"#;
        let status = r#"{"rate_limits":{
            "seven_day_sonnet":{"used_percentage":8,"resets_at":9},
            "seven_day_opus":{"used_percentage":2,"resets_at":10}
        }}"#;
        let usage = load_at_now(&format!("{SONNET_CURSOR},{OPUS}"), status);
        let limits = usage.unwrap().unwrap().limits;
        let limit = |percent, resets_at_ms| Limit {
            used_percent: Some(percent),
            resets_at_ms: Some(resets_at_ms),
        };
        assert_eq!(limits.sonnet, limit(8.0, 9000.0));
        assert_eq!(limits.opus, limit(2.0, 10_000.0));

        // A null limit may be out of date, so the API decides
        for limit in ["null", "{}"] {
            let status = format!(r#"{{"rate_limits":{{"seven_day_sonnet":{limit}}}}}"#);
            assert!(asks(SONNET, &status), "{limit}");
        }
        // The week's reset time stands in for the model's
        let with_week = |week: &str| {
            format!(
                r#"{{"rate_limits":{{"seven_day":{week},"seven_day_sonnet":{{"used_percentage":8}}}}}}"#
            )
        };
        assert!(!asks(SONNET_CURSOR, &with_week(r#"{"resets_at":9}"#)));
        assert!(asks(SONNET_CURSOR, &with_week("{}")));
        assert!(!asks(SONNET, &with_week("{}")));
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
        usage.limits.weekly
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
        assert_eq!(usage.limits.weekly, weekly);
        assert_eq!(usage.error, Some(UsageError::NoCredentials));
    }

    /// Loads with 97% reported for the session and the API's percent cached.
    fn load_at_limit(items: &str, age: u64, percent: f64, resets_in: i64) -> Usage {
        let system = logged_in();
        let home = system.home_dir().unwrap();
        let now_seconds = NOW_MS as u64 / 1000;
        let reset_ms = NOW_MS as i64 + resets_in * 1000;
        let cache = serde_json::json!({
            "sessionUsage": percent,
            "sessionResetAt": crate::js::to_iso_string(reset_ms as f64),
            "tokenHash": node::sha256_hex("token", 16),
        });
        let name = node::sha256_hex(home.join(".claude").to_str().unwrap(), 16);
        let directory = system.cache_dir().unwrap();
        fs::create_dir(&directory).unwrap();
        let path = directory.join(format!("usage-{name}.json"));
        fs::write(&path, cache.to_string()).unwrap();
        set_mtime(&path, Duration::from_secs(now_seconds - age));
        let lock = format!(r#"{{"blockedUntil":{}}}"#, now_seconds + 10);
        fs::write(directory.join(format!("usage-{name}.lock")), lock).unwrap();
        let status = r#"{"rate_limits":{"five_hour":{"used_percentage":97,"resets_at":9}}}"#;
        load_with(&system, items, status).unwrap().unwrap()
    }

    #[test]
    fn asks_the_api_whether_the_session_limit_is_reached() {
        const HIDDEN: &str = r#"{"type":"session-usage","metadata":{"hide":"at-limit"}}"#;
        const SHOWN: &str = r#"{"type":"reset-timer","metadata":{"hide":"under-limit"}}"#;
        for item in [HIDDEN, SHOWN] {
            let usage = load_at_limit(item, 60, 100.0, 600);
            assert_eq!(usage.api_session_percent, Some(100.0));
            assert_eq!(usage.limits.session.used_percent, Some(97.0));
            // Another render may be refreshing it
            let usage = load_at_limit(item, 200, 100.0, 600);
            assert_eq!(usage.api_session_percent, Some(100.0));
            // Out of date, or from an earlier session
            for (age, resets_in) in [(210, 600), (60, 0), (60, -600)] {
                let usage = load_at_limit(item, age, 100.0, resets_in);
                assert_eq!(usage.api_session_percent, None, "{age} {resets_in}");
                assert_eq!(usage.error, None);
            }
        }
        for item in [
            r#"{"type":"session-usage"}"#,
            r#"{"type":"session-usage","metadata":{"hide":"under-limit"}}"#,
        ] {
            let usage = load_at_limit(item, 60, 100.0, 600);
            assert_eq!(usage.api_session_percent, None);
        }
    }
}
