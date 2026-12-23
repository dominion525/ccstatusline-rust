//! How much of the plan's usage limits is used.

use std::path::Path;

use crate::Error;
use crate::settings::{Settings, WidgetItem};
use crate::status::StatusJson;
use crate::transcript;

const WEEK_MS: f64 = 7.0 * 24.0 * 60.0 * 60.0 * 1000.0;

/// How long the status's percents are taken for current.
const STATUS_TRUSTED_MS: f64 = 3.0 * 60.0 * 1000.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Usage {
    pub weekly: Limit,
}

/// One usage limit.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Limit {
    pub used_percent: Option<f64>,
    /// When its window ends, in milliseconds since the Unix epoch.
    pub resets_at_ms: Option<f64>,
}

impl Limit {
    /// The elapsed share of the limit's week, in percent.
    pub fn elapsed_percent_of_week(&self, now_ms: f64) -> Option<f64> {
        let start_ms = self.resets_at_ms? - WEEK_MS;
        Some((now_ms - start_ms).clamp(0.0, WEEK_MS) / WEEK_MS * 100.0)
    }
}

/// The usage the lines' widgets show, or `None` when none shows any.
///
/// The original asks the usage API for what the status lacks, and when the
/// session has been idle, as other sessions use up the limits meanwhile. This
/// port can't yet, and fails then.
pub fn load(settings: &Settings, status: &StatusJson, now_ms: f64) -> Result<Option<Usage>, Error> {
    let items = || {
        let items = settings.lines.iter().flatten();
        items.filter(|item| item.kind == "weekly-usage")
    };
    if items().next().is_none() {
        return Ok(None);
    }

    let weekly = weekly_limit(status)?;
    let lacks_reset = weekly.resets_at_ms.is_none() && items().any(shows_cursor);
    if weekly.used_percent.is_none() || lacks_reset || is_idle(status, now_ms) {
        return Err(Error::UnsupportedUsageApi);
    }
    Ok(Some(Usage { weekly }))
}

/// Whether the item marks the elapsed time, which needs the reset time.
pub fn shows_cursor(item: &WidgetItem) -> bool {
    item.metadata
        .get("cursor")
        .is_some_and(|value| value == "true")
}

fn weekly_limit(status: &StatusJson) -> Result<Limit, Error> {
    let Some(limit) = status.weekly_limit() else {
        return Ok(Limit::default());
    };
    let resets_at_ms = match limit.resets_at() {
        // The range of a JavaScript Date, outside which the original fails
        Some(seconds) if (seconds * 1000.0).abs() > 8.64e15 => {
            let reason = "rate_limits.seven_day.resets_at is out of range";
            return Err(Error::InvalidStatus(reason.into()));
        }
        seconds => seconds.map(|seconds| (seconds * 1000.0).trunc()),
    };
    Ok(Limit {
        used_percent: limit.used_percentage(),
        resets_at_ms,
    })
}

/// Whether the session's last response, which the status's percents came with,
/// is old. Without one to date them by, they stand.
fn is_idle(status: &StatusJson, now_ms: f64) -> bool {
    status
        .transcript_path
        .as_deref()
        .and_then(|path| transcript::last_response_at_ms(Path::new(path)))
        .is_some_and(|responded_at_ms| now_ms - responded_at_ms > STATUS_TRUSTED_MS)
}

/// The cases of src/utils/__tests__/usage-prefetch.test.ts for the weekly limit
/// that don't reach the usage API, and those of usage.test.ts for its window.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const NOW_MS: f64 = 1_793_196_000_000.0;
    const RESET_SECONDS: u64 = 1_793_455_200;

    fn load_at_now(item: &str, status: &str) -> Result<Option<Usage>, Error> {
        let settings = format!(r#"{{"version":4,"lines":[[{item}]]}}"#);
        load(
            &Settings::parse(&settings).unwrap(),
            &StatusJson::parse(status).unwrap(),
            NOW_MS,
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
            assert_eq!(load_at_now(item, &status), Ok(Some(Usage { weekly })));
        }
    }

    #[test]
    fn needs_the_reset_time_only_for_a_cursor() {
        let status = r#"{"rate_limits":{"seven_day":{"used_percentage":0}}}"#;
        let weekly = Limit {
            used_percent: Some(0.0),
            resets_at_ms: None,
        };
        assert_eq!(load_at_now(WEEKLY, status), Ok(Some(Usage { weekly })));
        assert_eq!(
            load_at_now(WITH_CURSOR, status),
            Err(Error::UnsupportedUsageApi)
        );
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
            assert_eq!(
                load_at_now(WEEKLY, status),
                Err(Error::UnsupportedUsageApi),
                "{status}"
            );
        }
    }

    #[test]
    fn rejects_a_reset_time_no_date_can_hold() {
        let status = r#"{"rate_limits":{"seven_day":{"used_percentage":1,"resets_at":1e20}}}"#;
        assert!(matches!(
            load_at_now(WEEKLY, status),
            Err(Error::InvalidStatus(_))
        ));
    }

    #[test]
    fn needs_the_api_once_the_last_response_is_over_three_minutes_old() {
        let directory = TempDir::new();
        let path = directory.join("session.jsonl");
        let status = serde_json::json!({
            "transcript_path": path,
            "rate_limits": { "seven_day": { "used_percentage": 50 } },
        })
        .to_string();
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
            let user = r#"{"type":"user","timestamp":"2026-10-28T12:30:00Z"}"#;
            std::fs::write(&path, format!("{user}\n{response}\n")).unwrap();
            assert_eq!(
                load_at_now(WEEKLY, &status).is_ok(),
                is_current,
                "{response}"
            );
        }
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
