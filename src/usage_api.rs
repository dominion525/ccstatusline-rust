//! Asking Anthropic how much of the plan's usage limits is used.

use std::time::Duration;

use serde_json::{Map, Value};

use crate::http::{self, Request};
use crate::js;
use crate::json;
use crate::system::System;

const HOST: &str = "api.anthropic.com";
pub const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
/// Says whose login it is.
pub const PROFILE_URL: &str = "https://api.anthropic.com/api/oauth/profile";
const TIMEOUT: Duration = Duration::from_secs(5);

/// How long to wait when told to slow down but not for how long, in seconds.
const DEFAULT_RETRY_AFTER: f64 = 300.0;

#[derive(Debug, PartialEq)]
pub enum Reply {
    Body(String),
    /// Not to be asked again for that many seconds.
    RateLimited(f64),
    Failed,
}

pub fn ask(system: &dyn System, url: &str, access_token: &str) -> Reply {
    let proxy = http::proxy_url(system, HOST);
    let extra_certificates = http::extra_certificates(system);
    let response = system.http_get(&Request {
        url,
        headers: &[
            ("Authorization", &format!("Bearer {access_token}")),
            ("anthropic-beta", "oauth-2025-04-20"),
        ],
        proxy: proxy.as_deref(),
        extra_certificates: extra_certificates.as_deref(),
        timeout: TIMEOUT,
    });
    match response {
        Some(response) if response.status == 200 && !response.body.is_empty() => {
            Reply::Body(response.body)
        }
        Some(response) if response.status == 429 => {
            let seconds = response
                .retry_after
                .and_then(|value| retry_after_seconds(&value, system.now_ms()));
            Reply::RateLimited(seconds.unwrap_or(DEFAULT_RETRY_AFTER))
        }
        _ => Reply::Failed,
    }
}

fn retry_after_seconds(value: &str, now_ms: f64) -> Option<f64> {
    let value = js::trim(value);
    let seconds = if !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()) {
        value.parse().ok()?
    } else {
        ((js::parse_date(value)? - now_ms) / 1000.0).ceil()
    };
    (seconds > 0.0).then_some(seconds)
}

/// What the API said, under the names of the original's cache. All of it, as the
/// original's own widgets read the cache too. `None` if any value is of a wrong
/// type.
pub fn parse_answer(body: &str) -> Option<Map<String, Value>> {
    let Value::Object(body) = json::parse(body).ok()? else {
        return None;
    };
    let limits = match json::optional(&body, "limits", Value::as_array)? {
        Some(limits) => limits.iter().map(parse_limit).collect::<Option<_>>()?,
        None => Vec::new(),
    };
    let limit_of_kind = |kind| limits.iter().find(|limit| limit.kind == Some(kind));

    let mut answer = Map::new();
    let mut add = |name: &str, value: Option<&Value>| {
        if let Some(value) = value {
            answer.insert(name.to_owned(), value.clone());
        }
    };
    let zero = Value::from(0);
    for (prefix, key, kind) in [
        ("session", "five_hour", "session"),
        ("weekly", "seven_day", "weekly_all"),
    ] {
        let bucket = parse_bucket(&body, key, &zero)?;
        let limit = limit_of_kind(kind).map_or(Window::default(), Limit::window);
        add(&format!("{prefix}Usage"), bucket.percent.or(limit.percent));
        add(
            &format!("{prefix}ResetAt"),
            bucket.resets_at.or(limit.resets_at),
        );
    }
    for (prefix, key, model) in [
        ("weeklySonnet", Some("seven_day_sonnet"), "sonnet"),
        ("weeklyOpus", Some("seven_day_opus"), "opus"),
        ("fable", None, "fable"),
    ] {
        let bucket = match key {
            Some(key) => parse_bucket(&body, key, &zero)?,
            None => Window::default(),
        };
        let limit = limits.iter().find(|limit| {
            limit.kind == Some("weekly_scoped") && limit.model.to_lowercase().contains(model)
        });
        // Here the limit is the newer source
        let limit = limit.map_or(Window::default(), Limit::window);
        add(&format!("{prefix}Usage"), limit.percent.or(bucket.percent));
        add(
            &format!("{prefix}ResetAt"),
            limit.resets_at.or(bucket.resets_at),
        );
    }
    if let Some(extra) = json::optional(&body, "extra_usage", Value::as_object)? {
        let number = |key| json::optional(extra, key, as_number);
        add(
            "extraUsageEnabled",
            json::optional(extra, "is_enabled", |value| {
                value.is_boolean().then_some(value)
            })?,
        );
        add("extraUsageLimit", number("monthly_limit")?);
        add("extraUsageUsed", number("used_credits")?);
        add("extraUsageUtilization", number("utilization")?);
        add(
            "extraUsageCurrency",
            json::optional(extra, "currency", as_text)?,
        );
    }
    Some(answer)
}

#[derive(Clone, Copy, Default)]
struct Window<'a> {
    percent: Option<&'a Value>,
    resets_at: Option<&'a Value>,
}

/// An entry of the response's `limits`.
struct Limit<'a> {
    kind: Option<&'a str>,
    /// The name of the one model it is for, or empty.
    model: &'a str,
    window: Window<'a>,
}

impl<'a> Limit<'a> {
    fn window(&self) -> Window<'a> {
        let percent = self.window.percent.and_then(Value::as_f64);
        // Unless it is for a model not used yet, such an entry has no window
        let is_placeholder = self.model.is_empty()
            && percent.unwrap_or(0.0) == 0.0
            && self.window.resets_at.is_none();
        if is_placeholder {
            Window::default()
        } else {
            self.window
        }
    }
}

fn parse_limit(limit: &Value) -> Option<Limit<'_>> {
    let limit = limit.as_object()?;
    let model = || {
        let scope = limit.get("scope")?.as_object()?;
        scope
            .get("model")?
            .as_object()?
            .get("display_name")?
            .as_str()
    };
    Some(Limit {
        kind: json::optional(limit, "kind", Value::as_str)?,
        model: model().unwrap_or_default(),
        window: Window {
            percent: json::optional(limit, "percent", as_number)?,
            resets_at: json::optional(limit, "resets_at", as_text)?,
        },
    })
}

/// The window under the key. One that is null hasn't been used.
fn parse_bucket<'a>(
    body: &'a Map<String, Value>,
    key: &str,
    zero: &'a Value,
) -> Option<Window<'a>> {
    match body.get(key) {
        None => Some(Window::default()),
        Some(Value::Null) => Some(Window {
            percent: Some(zero),
            resets_at: None,
        }),
        Some(bucket) => {
            let bucket = bucket.as_object()?;
            Some(Window {
                percent: json::optional(bucket, "utilization", as_number)?,
                resets_at: json::optional(bucket, "resets_at", as_text)?,
            })
        }
    }
}

fn as_number(value: &Value) -> Option<&Value> {
    value.is_number().then_some(value)
}

fn as_text(value: &Value) -> Option<&Value> {
    value.is_string().then_some(value)
}

/// Ported from src/utils/__tests__/usage-fetch.test.ts.
#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::FakeSystem;

    #[test]
    fn asks_with_the_token_through_the_proxy() {
        let mut system = FakeSystem::new([]);
        system.set_env("HTTPS_PROXY", " proxy.local:8080 ");
        system.reply(200, None, "{}");
        assert_eq!(ask(&system, USAGE_URL, "token"), Reply::Body("{}".into()));
        assert_eq!(
            *system.requests(),
            ["https://api.anthropic.com/api/oauth/usage \
              Authorization: Bearer token, anthropic-beta: oauth-2025-04-20 \
              via http://proxy.local:8080"]
        );
    }

    #[test]
    fn takes_only_a_full_200_for_an_answer() {
        for (status, body) in [(200, ""), (204, ""), (302, "{}"), (401, "{}"), (500, "{}")] {
            let system = FakeSystem::new([]);
            system.reply(status, None, body);
            assert_eq!(ask(&system, USAGE_URL, "token"), Reply::Failed, "{status}");
        }
        let system = FakeSystem::new([]);
        system.fail_request();
        assert_eq!(ask(&system, USAGE_URL, "token"), Reply::Failed);
    }

    #[test]
    fn reads_how_long_to_wait() {
        // Wed, 21 Oct 2015 07:28:00 GMT
        const NOW_MS: f64 = 1_445_412_480_000.0;
        for (value, expected) in [
            (Some("3600"), 3600.0),
            (Some(" 7 "), 7.0),
            (Some("99999999999999999999"), 1e20),
            (Some("Wed, 21 Oct 2015 07:43:00 GMT"), 900.0),
            (Some("2015-10-21T07:28:00.001Z"), 1.0),
            (Some("Wed, 21 Oct 2015 07:28:00 GMT"), 300.0),
            (Some("0"), 300.0),
            (Some("-5"), 300.0),
            (Some("not-a-number"), 300.0),
            (Some(""), 300.0),
            (None, 300.0),
        ] {
            let system = FakeSystem::new([]);
            system.set_now(NOW_MS);
            system.reply(429, value, "");
            assert_eq!(
                ask(&system, USAGE_URL, "token"),
                Reply::RateLimited(expected),
                "{value:?}"
            );
        }
    }

    const RESET: &str = "2030-01-01T00:00:00.000Z";
    const OTHER_RESET: &str = "2030-09-01T00:00:00.000Z";

    fn scoped(model: &str, percent: i32, resets_at: Option<&str>) -> Value {
        json!({ "limits": [{
            "kind": "weekly_scoped",
            "percent": percent,
            "resets_at": resets_at,
            "scope": { "model": { "id": null, "display_name": model }, "surface": null },
        }] })
    }

    #[test]
    fn reads_every_limit() {
        let limit =
            |kind, percent| json!({ "kind": kind, "percent": percent, "resets_at": OTHER_RESET });
        for (body, expected) in [
            (
                json!({
                    "five_hour": { "utilization": 42, "resets_at": RESET },
                    "seven_day": { "utilization": 17.5, "resets_at": RESET },
                    "limits": [limit("session", 99), limit("weekly_all", 88), limit("new", 1)],
                }),
                json!({
                    "sessionUsage": 42, "sessionResetAt": RESET,
                    "weeklyUsage": 17.5, "weeklyResetAt": RESET,
                }),
            ),
            (
                json!({ "limits": [limit("session", 15), limit("weekly_all", 36), limit("session", 9)] }),
                json!({
                    "sessionUsage": 15, "sessionResetAt": OTHER_RESET,
                    "weeklyUsage": 36, "weeklyResetAt": OTHER_RESET,
                }),
            ),
            // The percent and the time each from where they are
            (
                json!({
                    "seven_day": { "utilization": null, "resets_at": RESET },
                    "limits": [limit("weekly_all", 71)],
                }),
                json!({ "weeklyUsage": 71, "weeklyResetAt": RESET }),
            ),
            (
                json!({ "five_hour": null, "seven_day": null, "limits": [limit("session", 63)] }),
                json!({ "sessionUsage": 0, "sessionResetAt": OTHER_RESET, "weeklyUsage": 0 }),
            ),
            (
                json!({ "limits": [{ "kind": "session", "percent": 0, "resets_at": null }] }),
                json!({}),
            ),
            (
                json!({ "limits": [{ "kind": "session", "percent": 0, "resets_at": RESET }] }),
                json!({ "sessionUsage": 0, "sessionResetAt": RESET }),
            ),
            (
                json!({ "limits": [{ "kind": "session", "percent": null, "resets_at": RESET }] }),
                json!({ "sessionResetAt": RESET }),
            ),
            (
                json!({ "limits": [{ "kind": null, "percent": 5 }, limit("session", 12)] }),
                json!({ "sessionUsage": 12, "sessionResetAt": OTHER_RESET }),
            ),
            (json!({ "limits": [limit("weekly_scoped", 10)] }), json!({})),
            (json!({ "limits": null, "extra_usage": null }), json!({})),
            (scoped("Fable", 0, None), json!({ "fableUsage": 0 })),
            (
                scoped("claude 3.5 fAbLe", 22, Some(RESET)),
                json!({ "fableUsage": 22, "fableResetAt": RESET }),
            ),
            (
                scoped("Sonnet", 99, Some(RESET)),
                json!({ "weeklySonnetUsage": 99, "weeklySonnetResetAt": RESET }),
            ),
            (
                json!({
                    "seven_day_sonnet": null,
                    "seven_day_opus": { "utilization": 3, "resets_at": RESET },
                }),
                json!({ "weeklySonnetUsage": 0, "weeklyOpusUsage": 3, "weeklyOpusResetAt": RESET }),
            ),
            (
                json!({ "extra_usage": {
                    "is_enabled": true, "monthly_limit": 5000, "used_credits": 12.5,
                    "utilization": null, "currency": "USD", "unknown": [],
                } }),
                json!({
                    "extraUsageEnabled": true, "extraUsageLimit": 5000,
                    "extraUsageUsed": 12.5, "extraUsageCurrency": "USD",
                }),
            ),
        ] {
            let answer = parse_answer(&body.to_string());
            assert_eq!(answer.map(Value::Object), Some(expected), "{body}");
        }
    }

    #[test]
    fn prefers_the_newer_source_for_a_model() {
        let mut body = scoped("Opus", 40, None);
        body["seven_day_opus"] = json!({ "utilization": 3, "resets_at": RESET });
        let expected = json!({ "weeklyOpusUsage": 40, "weeklyOpusResetAt": RESET });
        let answer = parse_answer(&body.to_string());
        assert_eq!(answer.map(Value::Object), Some(expected));
    }

    #[test]
    fn rejects_an_answer_with_a_wrong_type() {
        for body in [
            "{",
            "[]",
            r#"{"five_hour":[]}"#,
            r#"{"five_hour":{"utilization":"1"}}"#,
            r#"{"seven_day_opus":{"resets_at":1}}"#,
            r#"{"limits":{}}"#,
            r#"{"limits":[null]}"#,
            r#"{"limits":[{"kind":1}]}"#,
            r#"{"limits":[{"percent":"1"}]}"#,
            r#"{"extra_usage":{"is_enabled":1}}"#,
            r#"{"extra_usage":{"currency":1}}"#,
        ] {
            assert_eq!(parse_answer(body), None, "{body}");
        }
        // Except where a limit applies
        for scope in [r#"1"#, r#"{"model":1}"#, r#"{"model":{"display_name":1}}"#] {
            let body = format!(r#"{{"limits":[{{"kind":"weekly_scoped","scope":{scope}}}]}}"#);
            assert_eq!(parse_answer(&body), Some(Map::new()), "{body}");
        }
    }
}
