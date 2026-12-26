use super::{Widget, is_flag_enabled, is_hidden, raw_or_labeled};
use crate::context::Context;
use crate::number_format::{NumberFormat, format_percent, format_tokens};
use crate::settings::WidgetItem;
use crate::status::PromptTokens;

/// How much of the prompt came from the cache, in the last response or, with
/// `cacheScopeSession`, in all of the session's.
pub enum CacheTokens {
    /// The share read from the cache of what it holds.
    HitRate,
    Read,
    Write,
}

impl Widget for CacheTokens {
    fn default_color(&self) -> &'static str {
        match self {
            CacheTokens::HitRate | CacheTokens::Read => "green",
            CacheTokens::Write => "yellow",
        }
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let tokens = if is_flag_enabled(item, "cacheScopeSession") {
            context.token_metrics().map(|metrics| PromptTokens {
                input: metrics.totals.input,
                cache_read: metrics.totals.cache_read,
                cache_creation: metrics.totals.cache_creation,
            })
        } else {
            context.status.prompt_tokens()
        };
        let count = tokens.as_ref().map_or(0.0, |tokens| match self {
            CacheTokens::HitRate | CacheTokens::Read => tokens.cache_read,
            CacheTokens::Write => tokens.cache_creation,
        });
        if count == 0.0 && is_hidden(item, "empty") {
            return None;
        }

        let text = tokens.map_or_else(|| "n/a".to_owned(), |t| self.text(item, context, &t, count));
        let label = match self {
            CacheTokens::HitRate => "Cache Hit: ",
            CacheTokens::Read => "Cache Read: ",
            CacheTokens::Write => "Cache Write: ",
        };
        Some(raw_or_labeled(item, label, &text))
    }
}

impl CacheTokens {
    fn text(
        &self,
        item: &WidgetItem,
        context: &Context,
        tokens: &PromptTokens,
        count: f64,
    ) -> String {
        let percent_format = NumberFormat::for_percents(item, context.settings);
        let share_of = |total: f64| (total > 0.0).then_some(count / total * 100.0);
        if let CacheTokens::HitRate = self {
            let rate = share_of(tokens.cache_read + tokens.cache_creation);
            return format_percent(rate.unwrap_or(0.0), percent_format);
        }
        let format = NumberFormat::for_tokens(item, context.settings);
        let text = format_tokens(count, format);
        match share_of(tokens.input + tokens.cache_read + tokens.cache_creation) {
            Some(share) => format!("{text} ({})", format_percent(share, percent_format)),
            None => text,
        }
    }
}

/// Ported from src/widgets/__tests__/CacheWidgets.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir, render_widget};

    /// What each widget renders for the item's options.
    fn render(options: &str, status: &str) -> [Option<String>; 3] {
        let item = serde_json::from_str(&format!(r#"{{"type":"cache"{options}}}"#)).unwrap();
        [CacheTokens::HitRate, CacheTokens::Read, CacheTokens::Write]
            .map(|widget| render_widget(&widget, &item, status, &FakeSystem::new([])))
    }

    fn usage(input: u32, creation: u32, read: u32) -> String {
        format!(
            r#"{{"input_tokens":{input},"output_tokens":100,"cache_creation_input_tokens":{creation},"cache_read_input_tokens":{read}}}"#
        )
    }

    fn turn(input: u32, creation: u32, read: u32) -> String {
        let usage = usage(input, creation, read);
        format!(r#"{{"context_window":{{"current_usage":{usage}}}}}"#)
    }

    fn texts(texts: [&str; 3]) -> [Option<String>; 3] {
        texts.map(|text| Some(text.to_owned()))
    }

    const HIDE: &str = r#","metadata":{"hide":"empty"}"#;

    #[test]
    fn renders_the_last_response() {
        let status = turn(500, 2000, 8000);
        assert_eq!(
            render("", &status),
            texts([
                "Cache Hit: 80.0%",
                "Cache Read: 8.0k (76.2%)",
                "Cache Write: 2.0k (19.0%)"
            ])
        );
        assert_eq!(
            render(r#","rawValue":true"#, &status),
            texts(["80.0%", "8.0k (76.2%)", "2.0k (19.0%)"])
        );
    }

    #[test]
    fn renders_the_whole_session() {
        const SESSION: &str = r#","metadata":{"cacheScopeSession":"true"}"#;
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        let record = format!(r#"{{"message":{{"usage":{}}}}}"#, usage(1000, 4000, 6000));
        std::fs::write(&path, record).unwrap();
        let mut status: serde_json::Value = serde_json::from_str(&turn(500, 2000, 8000)).unwrap();
        status["transcript_path"] = path.to_str().unwrap().into();
        assert_eq!(
            render(SESSION, &status.to_string()),
            texts([
                "Cache Hit: 60.0%",
                "Cache Read: 6.0k (54.5%)",
                "Cache Write: 4.0k (36.4%)"
            ])
        );
        let unknown = texts(["Cache Hit: n/a", "Cache Read: n/a", "Cache Write: n/a"]);
        assert_eq!(render(SESSION, &turn(500, 2000, 8000)), unknown);
    }

    #[test]
    fn renders_unknown_and_zero_counts_unless_hidden() {
        let unknown = texts(["Cache Hit: n/a", "Cache Read: n/a", "Cache Write: n/a"]);
        let total = r#"{"context_window":{"current_usage":5000}}"#;
        for status in ["{}", total] {
            assert_eq!(render("", status), unknown);
            assert_eq!(render(HIDE, status), [None, None, None]);
        }
        let zero = turn(0, 0, 0);
        assert_eq!(
            render("", &zero),
            texts(["Cache Hit: 0.0%", "Cache Read: 0", "Cache Write: 0"])
        );
        assert_eq!(render(HIDE, &zero), [None, None, None]);
        let written = Some("Cache Write: 2.0k (80.0%)".to_owned());
        assert_eq!(render(HIDE, &turn(500, 2000, 0)), [None, None, written]);
    }
}
