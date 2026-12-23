//! What the usage API last answered, in the files the original keeps it in.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::Error;
use crate::credentials::{Credentials, Store};
use crate::js;
use crate::json;
use crate::node;
use crate::system::System;
use crate::usage::{Limit, UsageError};

// In seconds, as the original counts in its files

/// How long an answer is used without asking again.
const MAX_AGE: f64 = 180.0;
/// How long a failure holds off the next attempt.
const BACKOFF: f64 = 30.0;
/// A lock further ahead was written by a wrong clock.
const MAX_LOCK_HORIZON: f64 = 24.0 * 60.0 * 60.0;

/// What a caller has to know. At least one is set.
#[derive(Debug, Clone, Copy)]
pub struct Needs {
    pub used_percent: bool,
    pub reset_time: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Answer {
    pub weekly: Limit,
    /// Why something needed is missing.
    pub error: Option<UsageError>,
    /// When the API sent the limits, in milliseconds since the Unix epoch.
    pub fetched_at_ms: Option<f64>,
}

/// The cached answer, or why there is none. Fails when the original would ask
/// the API now, which this port can't yet. It leaves no lock then, so as not to
/// hold off the original.
pub fn read(system: &dyn System, needs: Needs) -> Result<Answer, Error> {
    let now = (system.now_ms() / 1000.0).floor();
    let store = Store::locate(system)?;
    let files = Files::new(system, &store).ok_or(Error::UnsupportedConfigDir)?;
    let credentials = find_credentials(system, &store, &files, now);

    let cached = files.read_answer(credentials.as_ref());
    if let Some(cached) = &cached
        && (now - (cached.fetched_at_ms / 1000.0).floor()).abs() < MAX_AGE
        && needs.are_met(&cached.weekly)
    {
        return Ok(cached.answer(None));
    }

    let error = if credentials.is_none() {
        UsageError::NoCredentials
    } else if let Some(error) = files.active_lock(now) {
        error
    } else {
        return Err(Error::UnsupportedUsageApi);
    };
    Ok(
        match cached.map(|cached| cached.without_ended_windows(now)) {
            Some(stale) if needs.are_met(&stale.weekly) => stale.answer(None),
            Some(stale) if needs.are_partly_met(&stale.weekly) => stale.answer(Some(error)),
            _ => Answer {
                error: Some(error),
                ..Answer::default()
            },
        },
    )
}

impl Needs {
    fn has_reset_time(limit: &Limit) -> bool {
        // An API that sent a percent without a reset time has none to send
        limit.resets_at_ms.is_some() || limit.used_percent.is_some()
    }

    fn are_met(self, limit: &Limit) -> bool {
        (!self.used_percent || limit.used_percent.is_some())
            && (!self.reset_time || Self::has_reset_time(limit))
    }

    fn are_partly_met(self, limit: &Limit) -> bool {
        (self.used_percent && limit.used_percent.is_some())
            || (self.reset_time && Self::has_reset_time(limit))
    }
}

/// The files for one config directory.
struct Files {
    directory: PathBuf,
    name: String,
}

struct CachedAnswer {
    weekly: Limit,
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

    /// The last answer, if it was for these credentials. Without any, there is
    /// nothing to compare, and the answer stands.
    fn read_answer(&self, credentials: Option<&Credentials>) -> Option<CachedAnswer> {
        let path = self.path("json");
        let fetched_at_ms = node::mtime_ms(&path)?;
        let cache = read_object(&path)?;
        if let Some(credentials) = credentials {
            let hash = cache.get("tokenHash")?.as_str()?;
            // By the refresh token, which outlives access tokens. Older
            // versions wrote the access token's.
            let tokens = [
                credentials.refresh_token.as_ref(),
                Some(&credentials.access_token),
            ];
            let mut tokens = tokens.into_iter().flatten();
            if !tokens.any(|token| node::sha256_hex(token, 16) == hash) {
                return None;
            }
        }
        let weekly = weekly_limit(&cache)?;
        Some(CachedAnswer {
            weekly,
            fetched_at_ms,
        })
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
            weekly: self.weekly,
            error,
            fetched_at_ms: Some(self.fetched_at_ms),
        }
    }

    /// Once a window has ended, its usage says nothing about the next one.
    fn without_ended_windows(mut self, now: f64) -> Self {
        if self
            .weekly
            .resets_at_ms
            .is_some_and(|ms| ms <= now * 1000.0)
        {
            self.weekly = Limit::default();
        }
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

/// The weekly limit in a cached answer. As in the original, one value of a
/// wrong type spoils the whole answer, and so does an error in place of one.
fn weekly_limit(cache: &Map<String, Value>) -> Option<Limit> {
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
    let resets_at = cache.get("weeklyResetAt").and_then(Value::as_str);
    Some(Limit {
        used_percent: cache.get("weeklyUsage").and_then(Value::as_f64),
        resets_at_ms: resets_at.map(|text| js::parse_date(text).unwrap_or(f64::NAN)),
    })
}

/// The cases of src/utils/__tests__/usage-fetch.test.ts that don't reach the
/// usage API, asking for the weekly limit where those ask for the session's.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::test_support::{FakeSystem, set_mtime};

    /// 2026-10-28T14:00:00.500Z
    const NOW_MS: f64 = 1_793_196_000_500.0;
    const NOW: i64 = 1_793_196_000;

    const PERCENT: Needs = Needs {
        used_percent: true,
        reset_time: false,
    };
    const BOTH: Needs = Needs {
        used_percent: true,
        reset_time: true,
    };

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

    fn percent(answer: Result<Answer, Error>) -> Option<f64> {
        answer.unwrap().weekly.used_percent
    }

    fn failure(error: UsageError) -> Result<Answer, Error> {
        Ok(Answer {
            error: Some(error),
            ..Answer::default()
        })
    }

    #[test]
    fn needs_the_api_without_a_cache_and_leaves_no_lock() {
        let system = logged_in();
        assert_eq!(read(&system, PERCENT), Err(Error::UnsupportedUsageApi));
        assert!(!system.cache_dir().unwrap().exists());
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
            let answer = read(&system, PERCENT);
            if is_same {
                let fetched_at_ms = Some((NOW - 10) as f64 * 1000.0);
                assert_eq!(answer.as_ref().unwrap().fetched_at_ms, fetched_at_ms);
                assert_eq!(percent(answer), Some(5.0), "{token}");
            } else {
                assert_eq!(answer, Err(Error::UnsupportedUsageApi), "{token}");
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
            assert_eq!(read(&system, PERCENT).is_ok(), is_fresh, "{age}");
        }
    }

    #[test]
    fn needs_the_api_for_what_a_fresh_cache_lacks() {
        let system = logged_in();
        cache(&system, r#""sessionUsage":5"#, "refresh", 1);
        assert_eq!(read(&system, PERCENT), Err(Error::UnsupportedUsageApi));
        // A percent without a reset time is all the API had
        cache(&system, r#""weeklyUsage":5"#, "refresh", 1);
        assert_eq!(percent(read(&system, BOTH)), Some(5.0));
    }

    #[test]
    fn serves_an_old_cache_while_a_lock_holds() {
        let system = logged_in();
        cache(&system, r#""weeklyUsage":5"#, "refresh", 9999);
        lock(&system, NOW + 3600, "rate-limited");
        let answer = read(&system, BOTH).unwrap();
        assert_eq!(answer.weekly.used_percent, Some(5.0));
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
            assert_eq!(answer.weekly.used_percent, expected, "{resets_at}");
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
        assert!(answer.weekly.resets_at_ms.is_some());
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
            let expected = match expected {
                Some(error) => failure(error),
                None => Err(Error::UnsupportedUsageApi),
            };
            assert_eq!(read(&system, PERCENT), expected, "{content}");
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
        assert_eq!(read(&system, PERCENT), Err(Error::UnsupportedUsageApi));

        // Written before the clock was set back, or for another profile
        for content in [
            expected.replace(&(NOW + 30).to_string(), &(NOW + 31).to_string()),
            expected.replace(".claude", "other"),
        ] {
            fs::write(&path, content).unwrap();
            system.set_now(NOW_MS);
            assert_eq!(read(&system, PERCENT), Err(Error::UnsupportedUsageApi));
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
            let found = weekly_limit(&object).map(|limit| limit.used_percent);
            assert_eq!(found, expected, "{cache}");
        }
    }
}
