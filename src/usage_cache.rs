//! What the usage API last answered, in the files the original keeps it in.

use std::cell::OnceCell;
use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::Error;
use crate::cache_file;
use crate::credentials::{Credentials, Store};
use crate::js;
use crate::json;
use crate::node;
use crate::number_format::Currency;
use crate::system::System;
use crate::usage::{ExtraUsage, Field, Limit, Limits, UsageError, Window};
use crate::usage_api::{self, Reply};

// In seconds, as the original counts in its files

/// How long an answer is used without asking again.
const MAX_AGE: f64 = 180.0;
/// How long a failure holds off the next attempt.
pub const BACKOFF: f64 = 30.0;
/// A lock further ahead was written by a wrong clock.
pub const MAX_LOCK_HORIZON: f64 = 24.0 * 60.0 * 60.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Answer {
    pub limits: Limits,
    /// Why something needed is missing.
    pub error: Option<UsageError>,
    /// When the API sent the limits, in milliseconds since the Unix epoch.
    pub fetched_at_ms: Option<f64>,
    /// Whether it is so old that a refresh must have failed.
    pub has_outlived_refresh: bool,
}

/// The login that the usage is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Login {
    /// Tells it from others. Claude Code's refreshes of the access token alone
    /// don't change it.
    pub hash: String,
    pub access_token: String,
}

/// The login once it was looked for, so that all who need it share one lookup.
/// That can take several programs.
pub type KnownLogin = OnceCell<Option<Login>>;

impl Login {
    fn new(credentials: &Credentials) -> Self {
        Login {
            hash: login_hash(credentials),
            access_token: credentials.access_token.clone(),
        }
    }

    /// Whether the hash is of this login. Older versions wrote the access
    /// token's.
    fn has_hash(&self, hash: &str) -> bool {
        self.hash == hash || node::sha256_hex(&self.access_token, 16) == hash
    }
}

fn login(system: &dyn System) -> Result<Option<Login>, Error> {
    let now = (system.now_ms() / 1000.0).floor();
    let store = Store::locate(system)?;
    let files = Files::new(system, &store).ok_or(Error::UnsupportedConfigDir)?;
    let credentials = find_credentials(system, &store, &files, now);
    Ok(credentials.as_ref().map(Login::new))
}

/// The login, looked for unless it is known.
pub fn login_once<'a>(
    system: &dyn System,
    known: &'a KnownLogin,
) -> Result<Option<&'a Login>, Error> {
    let login = match known.get() {
        Some(login) => login,
        None => {
            let login = login(system)?;
            known.get_or_init(|| login)
        }
    };
    Ok(login.as_ref())
}

fn login_hash(credentials: &Credentials) -> String {
    let refresh_token = credentials.refresh_token.as_ref();
    let token = refresh_token.unwrap_or(&credentials.access_token);
    node::sha256_hex(token, 16)
}

/// The cached answer or a new one, or why there is none.
pub fn read(system: &dyn System, needs: &[Field], login: &KnownLogin) -> Result<Answer, Error> {
    let now = (system.now_ms() / 1000.0).floor();
    let store = Store::locate(system)?;
    let files = Files::new(system, &store).ok_or(Error::UnsupportedConfigDir)?;
    let login = login_once(system, login)?;
    Ok(find_answer(system, &files, login, needs, now))
}

fn find_answer(
    system: &dyn System,
    files: &Files,
    login: Option<&Login>,
    needs: &[Field],
    now: f64,
) -> Answer {
    let cached = files.read_answer(login);
    if let Some(cached) = &cached
        && (now - (cached.fetched_at_ms / 1000.0).floor()).abs() < MAX_AGE
        && settles_all(&cached.limits, needs)
    {
        return cached.answer(None);
    }

    let error = match login {
        None => UsageError::NoCredentials,
        Some(login) => match files.active_lock(now) {
            Some(error) => error,
            None => match files.refresh(system, login, needs, now) {
                Ok(answer) => return answer,
                Err(error) => error,
            },
        },
    };
    // Another render may have written one meanwhile. One that is refreshing it
    // holds the lock for a while.
    let cached = files.read_answer(login);
    let mut answer = match cached.map(|cached| cached.without_ended_windows(now)) {
        Some(stale) if settles_all(&stale.limits, needs) => stale.answer(None),
        Some(stale) if needs.iter().any(|&field| settles(&stale.limits, field)) => {
            stale.answer(Some(error))
        }
        _ => Answer {
            error: Some(error),
            ..Answer::default()
        },
    };
    answer.has_outlived_refresh = answer
        .fetched_at_ms
        .is_some_and(|ms| (now - (ms / 1000.0).floor()).abs() >= MAX_AGE + BACKOFF);
    answer
}

/// Whether the limits say all the API has to say about the field.
fn settles(limits: &Limits, field: Field) -> bool {
    // Not every plan has a limit for Fable, and the API leaves it out then
    let is_without_fable =
        || (limits.session.used_percent.or(limits.weekly.used_percent)).is_some();
    match field {
        Field::Percent(Window::Fable) | Field::Reset(Window::Fable) if is_without_fable() => true,
        Field::Percent(window) => limits.get(window).used_percent.is_some(),
        // An API that sent a percent without a reset time has none to send
        Field::Reset(window) => {
            let limit = limits.get(window);
            limit.resets_at_ms.or(limit.used_percent).is_some()
        }
        Field::ExtraEnabled => limits.extra.is_enabled.is_some(),
        // Nor does every account have a limit to its extra usage
        _ if limits.extra.is_enabled.is_some() => true,
        Field::ExtraLimit => limits.extra.limit_cents.is_some(),
        Field::ExtraUsed => limits.extra.used_cents.is_some(),
        Field::ExtraUtilization => limits.extra.utilization.is_some(),
    }
}

fn settles_all(limits: &Limits, fields: &[Field]) -> bool {
    fields.iter().all(|&field| settles(limits, field))
}

/// The files for one config directory.
struct Files {
    directory: PathBuf,
    name: String,
}

struct CachedAnswer {
    limits: Limits,
    fetched_at_ms: f64,
}

/// Notes that no login was found, as looking for one can take several programs.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NoCredentialsLock<'a> {
    blocked_until: i64,
    source: &'a str,
}

/// The credentials, unless there were none moments ago.
fn find_credentials(
    system: &dyn System,
    store: &Store,
    files: &Files,
    now: f64,
) -> Option<Credentials> {
    let path = files.path("credentials.lock");
    let source =
        serde_json::to_string(&(&store.profile_service, &store.config_dir)).unwrap_or_default();
    if let Some(lock) = read_object(&path)
        && lock.get("source").and_then(Value::as_str) == Some(&source)
        && let Some(until) = lock.get("blockedUntil").and_then(Value::as_f64)
        && until > now
        && until <= now + BACKOFF
    {
        return None;
    }

    let credentials = store.credentials(system);
    if credentials.is_none() {
        let lock = NoCredentialsLock {
            blocked_until: (now + BACKOFF) as i64,
            source: &source,
        };
        // Failing to only costs another lookup
        let _ = fs::create_dir_all(&files.directory)
            .and_then(|()| fs::write(&path, serde_json::to_string(&lock)?));
    }
    credentials
}

impl Files {
    fn new(system: &dyn System, store: &Store) -> Option<Self> {
        let hash = node::sha256_hex(&store.config_dir, 16);
        Some(Files {
            directory: system.cache_dir()?,
            name: format!("usage-{hash}"),
        })
    }

    fn path(&self, extension: &str) -> PathBuf {
        self.directory.join(format!("{}.{extension}", self.name))
    }

    /// The last answer, if it was for this login. Without any, there is
    /// nothing to compare, and the answer stands.
    fn read_answer(&self, login: Option<&Login>) -> Option<CachedAnswer> {
        let path = self.path("json");
        let fetched_at_ms = node::mtime_ms(&path)?;
        let cache = read_object(&path)?;
        if let Some(login) = login {
            let hash = cache.get("tokenHash")?.as_str()?;
            if !login.has_hash(hash) {
                return None;
            }
        }
        let limits = parse_limits(&cache)?;
        Some(CachedAnswer {
            limits,
            fetched_at_ms,
        })
    }

    /// Asks the API, and keeps what it said or how long not to ask again.
    fn refresh(
        &self,
        system: &dyn System,
        login: &Login,
        needs: &[Field],
        now: f64,
    ) -> Result<Answer, UsageError> {
        // Holds off other renders meanwhile, and after a failure
        let own_lock = self.write_lock(now + BACKOFF, "timeout");
        let body = match usage_api::ask(system, usage_api::USAGE_URL, &login.access_token) {
            Reply::Body(body) => body,
            Reply::RateLimited(seconds) => {
                // One further off would count as an error of the clock
                self.write_lock(now + seconds.min(MAX_LOCK_HORIZON), "rate-limited");
                return Err(UsageError::RateLimited);
            }
            Reply::Failed => return Err(UsageError::ApiError),
        };
        let answer = usage_api::parse_answer(&body).filter(|answer| {
            answer.contains_key("sessionUsage") || answer.contains_key("weeklyUsage")
        });
        let Some((mut answer, limits)) = answer.and_then(|answer| {
            let limits = parse_limits(&answer)?;
            Some((answer, limits))
        }) else {
            self.write_lock(now + BACKOFF, "parse-error");
            return Err(UsageError::ParseError);
        };

        answer.insert("tokenHash".into(), login.hash.as_str().into());
        let content = Value::Object(answer).to_string();
        cache_file::replace(&self.path("json"), &content, system.now_ms());
        // Another render may have been told to wait meanwhile
        let lock = self.path("lock");
        if settles_all(&limits, needs) && node::read_text(&lock).as_ref() == Some(&own_lock) {
            let _ = fs::remove_file(lock);
        }
        Ok(Answer {
            limits,
            error: None,
            fetched_at_ms: Some(system.now_ms()),
            ..Answer::default()
        })
    }

    /// Writes the lock if it can, and returns its content.
    fn write_lock(&self, until: f64, error: &str) -> String {
        let until = js::number_to_string(until);
        let lock = format!(r#"{{"blockedUntil":{until},"error":"{error}"}}"#);
        let _ =
            fs::create_dir_all(&self.directory).and_then(|()| fs::write(self.path("lock"), &lock));
        lock
    }

    /// Why the API is not to be asked now, if it isn't.
    fn active_lock(&self, now: f64) -> Option<UsageError> {
        let path = self.path("lock");
        match read_object(&path).as_ref().and_then(parse_lock) {
            Some((until, error)) => {
                (until > now && until <= now + MAX_LOCK_HORIZON).then_some(error)
            }
            // Older versions left an empty file
            None => {
                let written_at = (node::mtime_ms(&path)? / 1000.0).floor();
                (written_at + BACKOFF > now).then_some(UsageError::Timeout)
            }
        }
    }
}

impl CachedAnswer {
    fn answer(&self, error: Option<UsageError>) -> Answer {
        Answer {
            limits: self.limits,
            error,
            fetched_at_ms: Some(self.fetched_at_ms),
            ..Answer::default()
        }
    }

    /// Once a window has ended, its usage says nothing about the next one.
    fn without_ended_windows(mut self, now: f64) -> Self {
        let extra = self.limits.extra;
        self.limits = Limits::from_fn(|window| {
            let limit = self.limits.get(window);
            let has_ended = limit.resets_at_ms.is_some_and(|ms| ms <= now * 1000.0);
            if has_ended { Limit::default() } else { limit }
        });
        self.limits.extra = extra;
        self
    }
}

fn read_object(path: &Path) -> Option<Map<String, Value>> {
    match json::parse(&node::read_text(path)?).ok()? {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

/// When the lock ends and why it was set, if it is well-formed.
fn parse_lock(lock: &Map<String, Value>) -> Option<(f64, UsageError)> {
    let error = match lock.get("error") {
        None => UsageError::Timeout,
        Some(error) => match error.as_str()? {
            "timeout" => UsageError::Timeout,
            "rate-limited" => UsageError::RateLimited,
            "parse-error" => UsageError::ParseError,
            _ => return None,
        },
    };
    Some((lock.get("blockedUntil")?.as_f64()?, error))
}

/// The limits in a cached answer. As in the original, one value of a
/// wrong type spoils the whole answer, and so does an error in place of one.
fn parse_limits(cache: &Map<String, Value>) -> Option<Limits> {
    const NUMBERS: [&str; 8] = [
        "sessionUsage",
        "weeklyUsage",
        "weeklySonnetUsage",
        "weeklyOpusUsage",
        "fableUsage",
        "extraUsageLimit",
        "extraUsageUsed",
        "extraUsageUtilization",
    ];
    const STRINGS: [&str; 7] = [
        "sessionResetAt",
        "weeklyResetAt",
        "weeklySonnetResetAt",
        "weeklyOpusResetAt",
        "fableResetAt",
        "extraUsageCurrency",
        "error",
    ];
    let all = |keys: &[&str], is_valid: fn(&Value) -> bool| {
        let mut values = keys.iter().filter_map(|key| cache.get(*key));
        values.all(|value| value.is_null() || is_valid(value))
    };
    if !all(&NUMBERS, Value::is_number)
        || !all(&STRINGS, Value::is_string)
        || !all(&["extraUsageEnabled"], Value::is_boolean)
    {
        return None;
    }
    let error = cache.get("error").and_then(Value::as_str);
    if error.is_some_and(UsageError::is_name) {
        return None;
    }
    let limit = |percent: &str, resets_at: &str| {
        let resets_at = cache.get(resets_at).and_then(Value::as_str);
        Limit {
            used_percent: cache.get(percent).and_then(Value::as_f64),
            resets_at_ms: resets_at.map(|text| js::parse_date(text).unwrap_or(f64::NAN)),
        }
    };
    let number = |key: &str| cache.get(key).and_then(Value::as_f64);
    let currency = cache.get("extraUsageCurrency").and_then(Value::as_str);
    Some(Limits {
        session: limit("sessionUsage", "sessionResetAt"),
        weekly: limit("weeklyUsage", "weeklyResetAt"),
        sonnet: limit("weeklySonnetUsage", "weeklySonnetResetAt"),
        opus: limit("weeklyOpusUsage", "weeklyOpusResetAt"),
        fable: limit("fableUsage", "fableResetAt"),
        extra: ExtraUsage {
            is_enabled: cache.get("extraUsageEnabled").and_then(Value::as_bool),
            limit_cents: number("extraUsageLimit"),
            used_cents: number("extraUsageUsed"),
            utilization: number("extraUsageUtilization"),
            currency: currency.and_then(Currency::parse),
        },
    })
}

/// The cases of src/utils/__tests__/usage-fetch.test.ts, asking for the weekly limit where those ask for the session's.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::test_support::{FakeSystem, set_mtime};

    /// 2026-10-28T14:00:00.500Z
    const NOW_MS: f64 = 1_793_196_000_500.0;
    const NOW: i64 = 1_793_196_000;

    const PERCENT: &[Field] = &[Field::Percent(Window::Weekly)];
    const BOTH: &[Field] = &[Field::Percent(Window::Weekly), Field::Reset(Window::Weekly)];

    /// A machine logged in with the tokens `access` and `refresh`.
    fn logged_in() -> FakeSystem {
        let system = FakeSystem::new([]);
        system.set_now(NOW_MS);
        log_in(&system);
        system
    }

    fn log_in(system: &FakeSystem) {
        let directory = system.home_dir().unwrap().join(".claude");
        fs::create_dir_all(&directory).unwrap();
        let login = r#"{"claudeAiOauth":{"accessToken":"access","refreshToken":"refresh"}}"#;
        fs::write(directory.join(".credentials.json"), login).unwrap();
    }

    fn files(system: &FakeSystem) -> Files {
        Files::new(system, &Store::locate(system).unwrap()).unwrap()
    }

    fn read(system: &FakeSystem, needs: &[Field]) -> Result<Answer, Error> {
        super::read(system, needs, &KnownLogin::new())
    }

    /// Writes a file that is that many seconds old.
    fn write(system: &FakeSystem, extension: &str, content: &str, age: i64) {
        let files = files(system);
        fs::create_dir_all(&files.directory).unwrap();
        let path = files.path(extension);
        fs::write(&path, content).unwrap();
        set_mtime(&path, Duration::from_secs((NOW - age) as u64));
    }

    /// An answer with that weekly usage for the token.
    fn cache(system: &FakeSystem, weekly: &str, token: &str, age: i64) {
        let hash = node::sha256_hex(token, 16);
        write(
            system,
            "json",
            &format!(r#"{{{weekly},"tokenHash":"{hash}"}}"#),
            age,
        );
    }

    fn lock(system: &FakeSystem, until: i64, error: &str) {
        let content = format!(r#"{{"blockedUntil":{until},"error":"{error}"}}"#);
        write(system, "lock", &content, 0);
    }

    /// Whether reading asks the API, which then fails.
    fn asks(system: &FakeSystem) -> bool {
        let count = system.requests().len();
        system.fail_request();
        let _ = read(system, PERCENT);
        let _ = fs::remove_file(files(system).path("lock"));
        system.requests().len() > count
    }

    const BODY: &str = r#"{"seven_day":{"utilization":17,"resets_at":"2030-01-07T00:00:00.000Z"}}"#;

    fn read_file(system: &FakeSystem, extension: &str) -> Option<String> {
        fs::read_to_string(files(system).path(extension)).ok()
    }

    fn lock_text(until: i64, error: &str) -> Option<String> {
        Some(format!(r#"{{"blockedUntil":{until},"error":"{error}"}}"#))
    }

    #[test]
    fn keeps_a_new_answer() {
        let system = logged_in();
        system.reply(200, None, BODY);
        let answer = read(&system, BOTH).unwrap();
        assert_eq!(answer.limits.weekly.used_percent, Some(17.0));
        assert_eq!(answer.fetched_at_ms, Some(NOW_MS));
        assert_eq!(read_file(&system, "lock"), None);
        let cache: Value = serde_json::from_str(&read_file(&system, "json").unwrap()).unwrap();
        let expected = serde_json::json!({
            "weeklyUsage": 17,
            "weeklyResetAt": "2030-01-07T00:00:00.000Z",
            "tokenHash": node::sha256_hex("refresh", 16),
        });
        assert_eq!(cache, expected);
    }

    #[test]
    fn keeps_the_lock_after_an_answer_without_what_is_needed() {
        let system = logged_in();
        system.reply(200, None, r#"{"five_hour":null}"#);
        assert_eq!(read(&system, PERCENT).unwrap().error, None);
        assert_eq!(read_file(&system, "lock"), lock_text(NOW + 30, "timeout"));
        assert!(read_file(&system, "json").is_some());
    }

    #[test]
    fn holds_off_for_a_day_at_most() {
        let system = logged_in();
        system.reply(429, Some("172800"), "");
        let limited = failure(UsageError::RateLimited);
        assert_eq!(read(&system, PERCENT), limited);
        assert_eq!(
            read_file(&system, "lock"),
            lock_text(NOW + 86_400, "rate-limited")
        );
        assert_eq!(read(&system, PERCENT), limited);
        assert_eq!(system.requests().len(), 1);
    }

    #[test]
    fn holds_off_after_a_failure() {
        for (status, body, error, until, locked_for) in [
            (429, "", UsageError::RateLimited, NOW + 60, "rate-limited"),
            (500, "", UsageError::ApiError, NOW + 30, "timeout"),
            (200, "{", UsageError::ParseError, NOW + 30, "parse-error"),
            (200, "{}", UsageError::ParseError, NOW + 30, "parse-error"),
        ] {
            let system = logged_in();
            system.reply(status, Some("60"), body);
            assert_eq!(read(&system, PERCENT), failure(error));
            assert_eq!(read_file(&system, "lock"), lock_text(until, locked_for));

            // An old answer does meanwhile
            let system = logged_in();
            cache(&system, r#""weeklyUsage":5"#, "refresh", 9999);
            system.reply(status, None, body);
            let answer = read(&system, PERCENT).unwrap();
            assert_eq!(
                (answer.limits.weekly.used_percent, answer.error),
                (Some(5.0), None)
            );
        }
    }

    fn percent(answer: Result<Answer, Error>) -> Option<f64> {
        answer.unwrap().limits.weekly.used_percent
    }

    fn failure(error: UsageError) -> Result<Answer, Error> {
        Ok(Answer {
            error: Some(error),
            ..Answer::default()
        })
    }

    #[test]
    fn asks_the_api_without_a_cache() {
        assert!(asks(&logged_in()));
    }

    #[test]
    fn uses_a_fresh_cache_of_the_same_login() {
        for (token, is_same) in [
            ("refresh", true),
            ("access", true),
            ("other", false),
            ("", false),
        ] {
            let system = logged_in();
            cache(&system, r#""weeklyUsage":5"#, token, 10);
            if is_same {
                let answer = read(&system, PERCENT);
                let fetched_at_ms = Some((NOW - 10) as f64 * 1000.0);
                assert_eq!(answer.as_ref().unwrap().fetched_at_ms, fetched_at_ms);
                assert_eq!(percent(answer), Some(5.0), "{token}");
            } else {
                assert!(asks(&system), "{token}");
                // Nor is it a fallback
                lock(&system, NOW + 10, "rate-limited");
                assert_eq!(read(&system, PERCENT), failure(UsageError::RateLimited));
            }
        }
    }

    #[test]
    fn uses_a_cache_for_three_minutes_even_if_dated_ahead() {
        for (age, is_fresh) in [
            (179, true),
            (180, false),
            (-2, true),
            (-179, true),
            (-86_400, false),
        ] {
            let system = logged_in();
            cache(&system, r#""weeklyUsage":5"#, "refresh", age);
            assert_eq!(!asks(&system), is_fresh, "{age}");
        }
    }

    #[test]
    fn needs_the_api_for_what_a_fresh_cache_lacks() {
        let system = logged_in();
        cache(&system, r#""sessionUsage":5"#, "refresh", 1);
        assert!(asks(&system));
        // A percent without a reset time is all the API had
        cache(&system, r#""weeklyUsage":5"#, "refresh", 1);
        assert_eq!(percent(read(&system, BOTH)), Some(5.0));
    }

    #[test]
    fn takes_an_answer_without_fable_for_a_plan_without_its_limit() {
        for (answer, is_settled) in [
            (r#""weeklyUsage":5"#, true),
            (r#""sessionUsage":5"#, true),
            (r#""fableUsage":5"#, true),
            (r#""extraUsageEnabled":true"#, false),
        ] {
            let system = logged_in();
            cache(&system, answer, "refresh", 1);
            system.fail_request();
            read(
                &system,
                &[Field::Percent(Window::Fable), Field::Reset(Window::Fable)],
            )
            .unwrap();
            assert_eq!(system.requests().is_empty(), is_settled, "{answer}");
        }
    }

    #[test]
    fn serves_an_old_cache_while_a_lock_holds() {
        let system = logged_in();
        cache(&system, r#""weeklyUsage":5"#, "refresh", 9999);
        lock(&system, NOW + 3600, "rate-limited");
        let answer = read(&system, BOTH).unwrap();
        assert_eq!(answer.limits.weekly.used_percent, Some(5.0));
        assert_eq!(answer.error, None);
    }

    #[test]
    fn leaves_out_ended_windows_of_an_old_cache() {
        for (resets_at, expected) in [
            ("2026-10-28T14:00:00Z", None),
            ("2026-10-28T14:00:01Z", Some(5.0)),
            ("never", Some(5.0)),
        ] {
            let weekly = format!(r#""weeklyUsage":5,"weeklyResetAt":"{resets_at}""#);
            let system = logged_in();
            cache(&system, &weekly, "refresh", 9999);
            lock(&system, NOW + 10, "timeout");
            let answer = read(&system, PERCENT).unwrap();
            assert_eq!(answer.limits.weekly.used_percent, expected, "{resets_at}");
            assert_eq!(answer.error.is_none(), expected.is_some(), "{resets_at}");
            // A fresh one is shown as it is
            cache(&system, &weekly, "refresh", 1);
            assert_eq!(percent(read(&system, PERCENT)), Some(5.0));
        }
    }

    #[test]
    fn reports_the_error_with_what_an_old_cache_has() {
        let system = logged_in();
        let weekly = r#""weeklyResetAt":"2026-10-29T00:00:00Z""#;
        cache(&system, weekly, "refresh", 9999);
        lock(&system, NOW + 10, "parse-error");
        let answer = read(&system, BOTH).unwrap();
        assert!(answer.limits.weekly.resets_at_ms.is_some());
        assert_eq!(answer.error, Some(UsageError::ParseError));
    }

    #[test]
    fn heeds_locks_within_a_day() {
        for (content, age, expected) in [
            (r#"{"blockedUntil":UNTIL}"#, 0, Some(UsageError::Timeout)),
            (
                r#"{"blockedUntil":UNTIL,"error":"rate-limited"}"#,
                0,
                Some(UsageError::RateLimited),
            ),
            (r#"{"blockedUntil":0}"#, 0, None),
            (r#"{"blockedUntil":9999999999}"#, 0, None),
            // By its date when malformed
            ("", 29, Some(UsageError::Timeout)),
            ("", 30, None),
            (
                r#"{"blockedUntil":0,"error":"api-error"}"#,
                0,
                Some(UsageError::Timeout),
            ),
            (
                r#"{"blockedUntil":0,"error":null}"#,
                0,
                Some(UsageError::Timeout),
            ),
            (r#"{"blockedUntil":"0"}"#, 0, Some(UsageError::Timeout)),
        ] {
            let system = logged_in();
            let content = content.replace("UNTIL", &(NOW + 86_400).to_string());
            write(&system, "lock", &content, age);
            let Some(error) = expected else {
                assert!(asks(&system), "{content}");
                continue;
            };
            assert_eq!(read(&system, PERCENT), failure(error), "{content}");
            let kept = fs::read_to_string(files(&system).path("lock"));
            assert_eq!(kept.unwrap(), content);
        }
    }

    #[test]
    fn holds_off_looking_for_credentials_after_finding_none() {
        let system = FakeSystem::new([]);
        system.set_now(NOW_MS);
        assert_eq!(read(&system, PERCENT), failure(UsageError::NoCredentials));
        let home = system.home_dir().unwrap();
        let expected = format!(
            r#"{{"blockedUntil":{},"source":"[null,\"{}/.claude\"]"}}"#,
            NOW + 30,
            home.display()
        );
        let path = files(&system).path("credentials.lock");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);

        log_in(&system);
        system.set_now(NOW_MS + 29_000.0);
        assert_eq!(read(&system, PERCENT), failure(UsageError::NoCredentials));
        system.set_now(NOW_MS + 30_000.0);
        assert!(asks(&system));

        // Written before the clock was set back, or for another profile
        for content in [
            expected.replace(&(NOW + 30).to_string(), &(NOW + 31).to_string()),
            expected.replace(".claude", "other"),
        ] {
            fs::write(&path, content).unwrap();
            system.set_now(NOW_MS);
            assert!(asks(&system));
        }
    }

    #[test]
    fn uses_any_cache_without_credentials() {
        let system = FakeSystem::new([]);
        system.set_now(NOW_MS);
        for age in [1, 9999] {
            cache(&system, r#""weeklyUsage":5"#, "other", age);
            assert_eq!(percent(read(&system, PERCENT)), Some(5.0));
        }
    }

    #[test]
    fn reads_only_well_formed_answers() {
        for (cache, expected) in [
            (r#"{"weeklyUsage":5}"#, Some(Some(5.0))),
            (r#"{"weeklyUsage":null,"error":null}"#, Some(None)),
            (r#"{"weeklyUsage":5,"error":"unknown"}"#, Some(Some(5.0))),
            (r#"{"weeklyUsage":5,"error":"timeout"}"#, None),
            (r#"{"weeklyUsage":"5"}"#, None),
            (r#"{"weeklyUsage":5,"weeklyResetAt":1}"#, None),
            (r#"{"weeklyUsage":5,"sessionUsage":"1"}"#, None),
            (r#"{"weeklyUsage":5,"extraUsageEnabled":1}"#, None),
        ] {
            let object = serde_json::from_str(cache).unwrap();
            let found = parse_limits(&object).map(|limits| limits.weekly.used_percent);
            assert_eq!(found, expected, "{cache}");
        }
    }
}
