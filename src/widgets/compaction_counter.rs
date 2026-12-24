//! How often Claude Code compacted the context.

use super::{Widget, display_format, is_flag_enabled, is_hidden, slot_symbol};
use crate::context::Context;
use crate::number_format::{NumberFormat, format_tokens};
use crate::settings::WidgetItem;
use crate::transcript::Compactions;

pub struct CompactionCounter;

impl Widget for CompactionCounter {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let format = NumberFormat::for_tokens(item, context.settings);
        render(item, context.compactions(), format)
    }
}

fn render(item: &WidgetItem, compactions: Compactions, format: NumberFormat) -> Option<String> {
    let hides_zero = is_hidden(item, "zero");
    let show = |count: u32| (count > 0 || !hides_zero).then(|| count.to_string());
    match item.metadata.get("metric").map(String::as_str) {
        Some("auto") => return show(compactions.auto),
        Some("manual") => return show(compactions.manual),
        Some("unknown") => return show(compactions.unknown),
        Some("reclaimed") => {
            let tokens = compactions.reclaimed_tokens;
            return (tokens > 0.0 || !hides_zero).then(|| format_tokens(tokens, format));
        }
        _ => {}
    }

    let count = show(compactions.count())?;
    let mut text = match display_format(item, &["icon-space-number", "text-and-number", "number"]) {
        "text-and-number" => format!("Compactions: {count}"),
        "number" => count,
        _ if is_flag_enabled(item, "nerdFont") => format!("\u{f021} {count}"),
        _ => format!("↻ {count}"),
    };
    if is_flag_enabled(item, "showTriggers") {
        let triggers = [
            (compactions.auto, "auto"),
            (compactions.manual, "manual"),
            (compactions.unknown, "unknown"),
        ];
        let triggers = triggers.iter().filter(|(count, _)| *count > 0);
        let triggers: Vec<_> = triggers
            .map(|(count, trigger)| format!("{count} {trigger}"))
            .collect();
        if !triggers.is_empty() {
            text += &format!(" ({})", triggers.join(", "));
        }
    }
    if is_flag_enabled(item, "showReclaimed") && compactions.reclaimed_tokens > 0.0 {
        let symbol = slot_symbol(item, "symbolReclaimed", "↓");
        let tokens = format_tokens(compactions.reclaimed_tokens, format);
        text += &format!(" {symbol}{tokens}");
    }
    Some(text)
}

/// Ported from src/widgets/__tests__/CompactionCounter.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    const NONE: [u32; 3] = [0, 0, 0];

    /// Renders for the compactions by trigger (auto, manual and unknown).
    fn text([auto, manual, unknown]: [u32; 3], tokens: f64, metadata: &str) -> Option<String> {
        let settings = Settings::parse(r#"{"version":4,"lines":[]}"#).unwrap();
        let item = format!(r#"{{"type":"compaction-counter","metadata":{{{metadata}}}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        let compactions = Compactions {
            auto,
            manual,
            unknown,
            reclaimed_tokens: tokens,
        };
        let format = NumberFormat::for_tokens(&item, &settings);
        render(&item, compactions, format)
    }

    #[test]
    fn renders_the_count() {
        for (metadata, expected) in [
            ("", "↻ 3"),
            (r#""format":"icon-number""#, "↻ 3"),
            (r#""nerdFont":"true""#, "\u{f021} 3"),
            (
                r#""format":"text-and-number","nerdFont":"true""#,
                "Compactions: 3",
            ),
            (r#""format":"number""#, "3"),
            (r#""hide":"zero""#, "↻ 3"),
            (r#""showTriggers":"true""#, "↻ 3 (2 auto, 1 unknown)"),
            (r#""showReclaimed":"true""#, "↻ 3 ↓887.0k"),
            (
                r#""showReclaimed":"true","symbolReclaimed":"X""#,
                "↻ 3 X887.0k",
            ),
            (
                r#""showReclaimed":"true","symbolReclaimed":"","showTriggers":"true""#,
                "↻ 3 (2 auto, 1 unknown) 887.0k",
            ),
        ] {
            let text = text([2, 0, 1], 887_000.0, metadata);
            assert_eq!(text.as_deref(), Some(expected), "{metadata}");
        }
        let all = r#""showTriggers":"true","showReclaimed":"true""#;
        assert_eq!(text(NONE, 0.0, all).as_deref(), Some("↻ 0"));
        assert_eq!(text(NONE, 0.0, r#""hide":"zero""#), None);
    }

    #[test]
    fn renders_a_single_value() {
        for (metric, expected) in [
            ("auto", "3"),
            ("manual", "2"),
            ("unknown", "1"),
            ("reclaimed", "887.0k"),
            ("count", "↻ 6"),
        ] {
            let metadata = format!(r#""metric":"{metric}","hide":"zero""#);
            let value = text([3, 2, 1], 887_000.0, &metadata);
            assert_eq!(value.as_deref(), Some(expected));
            assert_eq!(text(NONE, 0.0, &metadata), None);
        }
        let zero = text(NONE, 0.0, r#""metric":"auto","format":"text-and-number""#);
        assert_eq!(zero.as_deref(), Some("0"));
    }
}
