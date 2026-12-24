use super::{Widget, is_hidden, raw_or_labeled, usage_time};
use crate::context::Context;
use crate::js;
use crate::number_format::{NumberFormat, format_tokens};
use crate::settings::WidgetItem;
use crate::status::{MissCause, PromptCache};

/// The session's prompt cache misses, as Claude Code itself counts them.
pub enum CacheMisses {
    /// Out of the requests.
    Count,
    /// When the last one was, and its likely cause.
    Last,
    /// What they wrote to the cache again.
    Tokens,
}

impl Widget for CacheMisses {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let cache = context.status.prompt_cache.as_ref()?;
        let (label, text) = match self {
            CacheMisses::Count => ("Misses: ", count(cache)?),
            CacheMisses::Last => ("Last miss: ", last_miss(cache, context.system.now_ms())?),
            CacheMisses::Tokens => {
                let format = NumberFormat::for_tokens(item, context.settings);
                let tokens = format_tokens(cache.miss_recache_tokens?, format);
                ("Miss recache: ", tokens)
            }
        };
        let can_hide = !matches!(self, CacheMisses::Last);
        if can_hide && cache.misses == Some(0.0) && is_hidden(item, "zero") {
            return None;
        }
        Some(raw_or_labeled(item, label, &text))
    }
}

fn count(cache: &PromptCache) -> Option<String> {
    let misses = js::number_to_string(cache.misses?);
    Some(match cache.requests {
        Some(requests) => format!("{misses}/{}", js::number_to_string(requests)),
        None => misses,
    })
}

fn last_miss(cache: &PromptCache, now_ms: f64) -> Option<String> {
    let age_ms = now_ms - cache.last_miss_at? * 1000.0;
    let age = if age_ms < 60_000.0 {
        "just now".to_owned()
    } else {
        format!("{} ago", usage_time::format_duration(age_ms, true, true))
    };
    let causes = match &cache.last_miss_cause {
        Some(cause) if !cause.causes.is_empty() => {
            let causes = cause.causes.iter().map(|name| describe(name, cause));
            causes.collect::<Vec<_>>().join(", ")
        }
        _ => "cause unknown".to_owned(),
    };
    Some(format!("{age}, {causes}"))
}

fn describe(name: &str, details: &MissCause) -> String {
    let signed = |sign: &str, count: f64| format!("{sign}{}", js::number_to_string(count));
    let known = |count: Option<f64>| count.filter(|&count| count != 0.0);
    match name {
        "tools_changed" => {
            let added = known(details.tools_added).map(|count| signed("+", count));
            let removed = known(details.tools_removed).map(|count| signed("−", count));
            let counts: Vec<_> = added.into_iter().chain(removed).collect();
            if counts.is_empty() {
                "tools changed".to_owned()
            } else {
                format!("tools changed ({})", counts.join(", "))
            }
        }
        "system_prompt_changed" => match known(details.system_char_delta) {
            Some(delta) => {
                let sign = if delta < 0.0 { "−" } else { "+" };
                let delta = signed(sign, delta.abs());
                format!("system prompt changed ({delta} chars)")
            }
            None => "system prompt changed".to_owned(),
        },
        _ => {
            let ttl = name
                .strip_prefix("ttl_expired_")
                .filter(|ttl| !ttl.is_empty() && !ttl.contains(js::is_line_terminator));
            match ttl {
                Some(ttl) => format!("{ttl} TTL expired"),
                None => name.replace('_', " "),
            }
        }
    }
}

/// Ported from src/widgets/__tests__/PromptCacheWidgets.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    /// What each widget renders three minutes after 1738425230.
    fn render(options: &str, cache: &str) -> [Option<String>; 3] {
        let item = serde_json::from_str(&format!(r#"{{"type":"cache"{options}}}"#)).unwrap();
        let status = format!(r#"{{"prompt_cache":{cache}}}"#);
        let system = FakeSystem::new([]);
        system.set_now(1_738_425_410_000.0);
        [CacheMisses::Count, CacheMisses::Last, CacheMisses::Tokens]
            .map(|widget| render_widget(&widget, &item, &status, &system))
    }

    fn texts(texts: [&str; 3]) -> [Option<String>; 3] {
        texts.map(|text| Some(text.to_owned()))
    }

    const HIDE_ZERO: &str = r#","metadata":{"hide":"zero"}"#;
    const EXAMPLE: &str = r#"{"requests":14,"misses":2,"miss_recache_tokens":310200,"last_miss_at":1738425230,"last_miss_cause":{"causes":["tools_changed"],"tools_added":2,"tools_removed":0}}"#;

    #[test]
    fn renders_what_claude_code_reports() {
        let last = "3m ago, tools changed (+2)";
        let labeled = texts([
            "Misses: 2/14",
            &format!("Last miss: {last}"),
            "Miss recache: 310.2k",
        ]);
        for options in ["", HIDE_ZERO] {
            assert_eq!(render(options, EXAMPLE), labeled);
        }
        let raw = render(r#","rawValue":true"#, EXAMPLE);
        assert_eq!(raw, texts(["2/14", last, "310.2k"]));
        let whole = render(r#","numberFormat":{"style":"whole"}"#, EXAMPLE);
        assert_eq!(whole[2].as_deref(), Some("Miss recache: 310k"));
    }

    #[test]
    fn renders_a_session_without_misses_unless_hidden() {
        let cache = r#"{"requests":6,"misses":0,"miss_recache_tokens":0,"last_miss_at":null}"#;
        let expected = [
            Some("Misses: 0/6".into()),
            None,
            Some("Miss recache: 0".into()),
        ];
        assert_eq!(render("", cache), expected);
        assert_eq!(render(HIDE_ZERO, cache), [None, None, None]);
    }

    #[test]
    fn renders_only_what_is_reported() {
        for cache in ["null", "{}", "[]", "5", r#"{"requests":14}"#] {
            assert_eq!(render("", cache), [None, None, None], "{cache}");
        }
        let count = Some("Misses: 2".to_owned());
        // One malformed value doesn't take the others with it
        for cache in [r#"{"misses":2}"#, r#"{"misses":2,"requests":"many"}"#] {
            assert_eq!(render("", cache), [count.clone(), None, None], "{cache}");
        }
    }

    #[test]
    fn describes_the_causes() {
        for (cause, expected) in [
            ("null", "cause unknown"),
            ("[]", "cause unknown"),
            ("{}", "cause unknown"),
            (r#"{"causes":["tools_changed",5]}"#, "cause unknown"),
            (
                r#"{"causes":["system_prompt_changed","ttl_expired_5m"],"system_char_delta":120}"#,
                "system prompt changed (+120 chars), 5m TTL expired",
            ),
            (
                r#"{"causes":["system_prompt_changed"],"system_char_delta":-7}"#,
                "system prompt changed (−7 chars)",
            ),
            (
                r#"{"causes":["system_prompt_changed"],"system_char_delta":0}"#,
                "system prompt changed",
            ),
            (
                r#"{"causes":["tools_changed"],"tools_added":1,"tools_removed":3}"#,
                "tools changed (+1, −3)",
            ),
            (
                r#"{"causes":["tools_changed"],"tools_added":"x"}"#,
                "tools changed",
            ),
            (r#"{"causes":["likely_server_side"]}"#, "likely server side"),
            (r#"{"causes":["ttl_expired_"]}"#, "ttl expired "),
        ] {
            let cache = format!(r#"{{"last_miss_at":1738425400,"last_miss_cause":{cause}}}"#);
            let expected = format!("Last miss: just now, {expected}");
            assert_eq!(render("", &cache)[1], Some(expected), "{cause}");
        }
    }
}
