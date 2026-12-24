use std::path::Path;

use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled, slot_symbol};
use crate::context::Context;
use crate::js;
use crate::number_format::{NumberFormat, format_tokens};
use crate::settings::WidgetItem;
use crate::status::PromptCache;
use crate::transcript::{CacheUse, last_cache_use};

/// The tokens the next request writes to the cache if it has expired by then.
pub struct CacheIfCold;

impl Widget for CacheIfCold {
    fn default_color(&self) -> &'static str {
        "brightCyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let tokens = context
            .status
            .prompt_cache
            .as_ref()?
            .recache_tokens_if_cold?;
        let format = NumberFormat::for_tokens(item, context.settings);
        let tokens = format_tokens(tokens, format);
        Some(raw_or_labeled(item, "If cold: ", &tokens))
    }
}

/// How long the prompt cache still lasts.
pub struct CacheTimer;

/// How much earlier than it expires the cache counts as cold.
const SAFETY_MARGIN: f64 = 5.0;

impl Widget for CacheTimer {
    fn default_color(&self) -> &'static str {
        "brightCyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let text = match time_left(item, context) {
            Some(TimeLeft::Refreshing) => with_symbol(item, "symbolHot", "🔥", "HOT"),
            Some(TimeLeft::Seconds(seconds, ttl)) => countdown(item, seconds, ttl),
            None if is_hidden(item, "empty") => return None,
            None => "n/a".to_owned(),
        };
        Some(raw_or_labeled(item, "Cache: ", &text))
    }
}

enum TimeLeft {
    /// A request is refreshing the cache right now.
    Refreshing,
    /// The seconds left, and those the cache lasts in all.
    Seconds(f64, f64),
}

/// What Claude Code reports, or else what the transcript tells.
fn time_left(item: &WidgetItem, context: &Context) -> Option<TimeLeft> {
    let now = context.system.now_ms() / 1000.0;
    let configured_ttl = item
        .metadata
        .get("ttlSeconds")
        .and_then(|ttl| js::parse_int(ttl))
        .map(|ttl| ttl as f64)
        .filter(|&ttl| ttl > SAFETY_MARGIN)
        .unwrap_or(300.0);
    if let Some(cache) = &context.status.prompt_cache
        && let Some(seconds) = reported_seconds(cache, now)
    {
        let ttl = match cache.ttl.as_deref() {
            Some("5m") => 300.0,
            Some("1h") => 3600.0,
            _ => configured_ttl,
        };
        return Some(TimeLeft::Seconds(seconds, ttl));
    }

    let path = context.status.transcript_path.as_deref()?;
    Some(match last_cache_use(Path::new(path))? {
        CacheUse::InFlight => TimeLeft::Refreshing,
        CacheUse::LastAt(at_ms) => {
            let elapsed = now - at_ms / 1000.0;
            TimeLeft::Seconds(configured_ttl - SAFETY_MARGIN - elapsed, configured_ttl)
        }
    })
}

fn reported_seconds(cache: &PromptCache, now: f64) -> Option<f64> {
    if cache.caching_observed == Some(false) {
        return None;
    }
    if cache.warm == Some(false) {
        return Some(0.0);
    }
    Some(cache.expires_at? - now)
}

fn countdown(item: &WidgetItem, seconds: f64, ttl: f64) -> String {
    if seconds <= 0.0 {
        return with_symbol(item, "symbolCold", "❄️", "COLD");
    }
    let share = seconds / (ttl - SAFETY_MARGIN);
    let (slot, symbol) = if share > 0.5 {
        ("symbolFresh", "🟢")
    } else if share > 0.2 {
        ("symbolDraining", "🟡")
    } else {
        ("symbolUrgent", "🔴")
    };
    let text = format_countdown(seconds as u64, is_flag_enabled(item, "compact"));
    with_symbol(item, slot, symbol, &text)
}

/// Always has the seconds, so that the width stays the same.
fn format_countdown(seconds: u64, is_compact: bool) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    let (hour_unit, separator) = if is_compact { ("h", "") } else { ("hr", " ") };
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(format!("{hours}{hour_unit}"));
    }
    if hours > 0 || minutes > 0 {
        parts.push(format!("{minutes}m"));
    }
    parts.push(format!("{seconds}s"));
    parts.join(separator)
}

fn with_symbol(item: &WidgetItem, slot: &str, symbol: &str, text: &str) -> String {
    match slot_symbol(item, slot, symbol) {
        "" => text.to_owned(),
        symbol => format!("{symbol} {text}"),
    }
}

/// Ported from src/widgets/__tests__/CacheTimer.test.ts and
/// PromptCacheWidgets.test.ts, except the TUI. What the transcript tells is
/// tested in src/transcript/cache.rs.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir, render_widget};

    const NOW: f64 = 1_800_000_000.0;

    fn render(widget: &dyn Widget, options: &str, status: &str) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"cache"{options}}}"#)).unwrap();
        let system = FakeSystem::new([]);
        system.set_now(NOW * 1000.0);
        render_widget(widget, &item, status, &system)
    }

    /// The timer of a cache reported to last that many seconds.
    fn reported(options: &str, seconds: f64, fields: &str) -> Option<String> {
        let expires_at = NOW + seconds;
        let status = format!(r#"{{"prompt_cache":{{"expires_at":{expires_at}{fields}}}}}"#);
        render(&CacheTimer, options, &status)
    }

    /// The timer after a response written that many seconds ago.
    fn after_response(options: &str, seconds: f64) -> Option<String> {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        let at = js::to_iso_string((NOW - seconds) * 1000.0);
        let record = format!(r#"{{"type":"assistant","timestamp":"{at}"}}"#);
        std::fs::write(&path, record).unwrap();
        let status = serde_json::json!({ "transcript_path": path }).to_string();
        render(&CacheTimer, options, &status)
    }

    fn metadata(key: &str, value: &str) -> String {
        format!(r#","metadata":{{"{key}":"{value}"}}"#)
    }

    #[test]
    fn counts_down_to_the_reported_expiry() {
        for (ttl, configured, seconds, expected) in [
            ("1h", "300", 2100.0, "Cache: 🟢 35m 0s"),
            ("1h", "300", 1500.0, "Cache: 🟡 25m 0s"),
            ("1h", "300", 600.0, "Cache: 🔴 10m 0s"),
            ("5m", "3600", 240.0, "Cache: 🟢 4m 0s"),
            ("unknown", "300", 240.0, "Cache: 🟢 4m 0s"),
            ("unknown", "3600", 240.0, "Cache: 🔴 4m 0s"),
        ] {
            let ttl = format!(r#","ttl":"{ttl}""#);
            let shown = reported(&metadata("ttlSeconds", configured), seconds, &ttl);
            assert_eq!(shown.as_deref(), Some(expected));
        }
        let raw = reported(r#","rawValue":true"#, 240.0, "");
        assert_eq!(raw.as_deref(), Some("🟢 4m 0s"));
    }

    #[test]
    fn formats_the_time_in_both_modes() {
        for (seconds, expected, compact) in [
            (240.0, "4m 0s", "4m0s"),
            (3600.0, "1hr 0m 0s", "1h0m0s"),
            (7195.0, "1hr 59m 55s", "1h59m55s"),
            (45.0, "45s", "45s"),
            (0.5, "0s", "0s"),
        ] {
            let show = |fields: &str| {
                let options = format!(
                    r#","rawValue":true,"metadata":{{"symbolFresh":"","symbolUrgent":""{fields}}}"#
                );
                reported(&options, seconds, "").unwrap()
            };
            assert_eq!(show(""), expected);
            assert_eq!(show(r#","compact":"true""#), compact);
        }
    }

    #[test]
    fn renders_a_cache_reported_as_cold() {
        let cold = Some("Cache: ❄️ COLD");
        assert_eq!(reported("", 300.0, r#","warm":false"#).as_deref(), cold);
        assert_eq!(reported("", -1.0, r#","warm":true"#).as_deref(), cold);
        let status = r#"{"prompt_cache":{"warm":false}}"#;
        assert_eq!(render(&CacheTimer, "", status).as_deref(), cold);
    }

    #[test]
    fn renders_an_unknown_expiry_unless_hidden() {
        for status in [
            "{}",
            r#"{"prompt_cache":null}"#,
            r#"{"prompt_cache":{}}"#,
            r#"{"prompt_cache":{"caching_observed":false,"warm":false,"expires_at":0}}"#,
            r#"{"prompt_cache":{"expires_at":null}}"#,
            r#"{"transcript_path":"/nonexistent"}"#,
        ] {
            let shown = render(&CacheTimer, "", status);
            assert_eq!(shown.as_deref(), Some("Cache: n/a"), "{status}");
            let hidden = render(&CacheTimer, &metadata("hide", "empty"), status);
            assert_eq!(hidden, None, "{status}");
        }
    }

    #[test]
    fn counts_down_from_the_last_response() {
        for (options, elapsed, expected) in [
            (String::new(), 10.0, "Cache: 🟢 4m 45s"),
            (String::new(), 180.0, "Cache: 🟡 1m 55s"),
            (String::new(), 260.0, "Cache: 🔴 35s"),
            (String::new(), 295.0, "Cache: ❄️ COLD"),
            (metadata("ttlSeconds", "3600"), 600.0, "Cache: 🟢 49m 55s"),
            (metadata("ttlSeconds", "abc"), 600.0, "Cache: ❄️ COLD"),
            (metadata("ttlSeconds", "5"), 10.0, "Cache: 🟢 4m 45s"),
            (metadata("symbolCold", "X"), 400.0, "Cache: X COLD"),
            (metadata("symbolFresh", ""), 10.0, "Cache: 4m 45s"),
        ] {
            let shown = after_response(&options, elapsed);
            assert_eq!(shown.as_deref(), Some(expected), "{options}");
        }
    }

    #[test]
    fn renders_what_an_expired_cache_costs() {
        let status = r#"{"prompt_cache":{"recache_tokens_if_cold":45000}}"#;
        for (options, expected) in [
            ("", "If cold: 45.0k"),
            (r#","rawValue":true"#, "45.0k"),
            (r#","numberFormat":{"style":"whole"}"#, "If cold: 45k"),
        ] {
            let shown = render(&CacheIfCold, options, status);
            assert_eq!(shown.as_deref(), Some(expected));
        }
        for status in ["{}", r#"{"prompt_cache":{"recache_tokens_if_cold":null}}"#] {
            assert_eq!(render(&CacheIfCold, "", status), None);
        }
    }
}
