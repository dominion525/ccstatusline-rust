//! The widgets that show how full the context is.

use super::{Widget, is_flag_enabled, raw_or_labeled, usage_bar};
use crate::context::Context;
use crate::context_window;
use crate::number_format::{
    NumberFormat, format_percent, format_tokens, format_tokens_in_whole_k, format_whole_percent,
};
use crate::settings::WidgetItem;

pub struct ContextBar;

impl Widget for ContextBar {
    fn default_color(&self) -> &'static str {
        "blue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let used = context_window::used_tokens(context)?;
        let size = context_window::size(context);
        let percent = (used / size * 100.0).clamp(0.0, 100.0);

        let format = NumberFormat::for_tokens(item, context.settings);
        let percent_format = NumberFormat::for_percents(item, context.settings);
        let text = format!(
            "{}/{} ({})",
            format_tokens_in_whole_k(used, format),
            format_tokens_in_whole_k(size, format),
            format_whole_percent(percent, percent_format)
        );
        let text = usage_bar::beside(usage_bar::display(item), percent, &text, None)
            .or_else(|| usage_bar::beside(Some("progress-short"), percent, &text, None))?;
        Some(raw_or_labeled(item, "Context: ", &text))
    }
}

pub struct ContextLength;

impl Widget for ContextLength {
    fn default_color(&self) -> &'static str {
        "brightBlack"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let tokens = context_window::used_tokens(context)?;
        let format = NumberFormat::for_tokens(item, context.settings);
        Some(raw_or_labeled(
            item,
            "Ctx: ",
            &format_tokens(tokens, format),
        ))
    }
}

/// How many tokens fit in the context.
pub struct ContextWindow;

impl Widget for ContextWindow {
    fn default_color(&self) -> &'static str {
        "brightBlack"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let size = context_window::size(context);
        let format = NumberFormat::for_tokens(item, context.settings);
        (size > 0.0).then(|| raw_or_labeled(item, "Win: ", &format_tokens(size, format)))
    }
}

pub enum ContextPercentage {
    /// Of all that fits.
    Total,
    /// Of what is estimated to fit before Claude Code compacts the context.
    Usable,
}

impl Widget for ContextPercentage {
    fn default_color(&self) -> &'static str {
        match self {
            ContextPercentage::Total => "blue",
            ContextPercentage::Usable => "green",
        }
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let (used, [used_label, left_label]) = match self {
            ContextPercentage::Total => (
                context_window::used_percent(context)?,
                ["Ctx Used: ", "Ctx Left: "],
            ),
            ContextPercentage::Usable => (
                context_window::used_percent_until_compaction(context)?,
                ["Ctx(u) Used: ", "Ctx(u) Left: "],
            ),
        };
        let (label, percent) = if is_flag_enabled(item, "inverse") {
            (left_label, 100.0 - used)
        } else {
            (used_label, used)
        };
        let format = NumberFormat::for_percents(item, context.settings);
        let text = format_percent(percent, format);
        // The bars in brackets are not for this widget
        let display = usage_bar::display(item)
            .filter(|display| matches!(*display, "slider" | "slider-only" | "line"));
        let text = usage_bar::beside(display, percent, &text, None).unwrap_or(text);
        Some(raw_or_labeled(item, label, &text))
    }
}

/// Ported from src/widgets/__tests__/{ContextBar,ContextPercentage}.test.ts,
/// except the TUI's cases. The sources of the numbers are tested in
/// `context_window`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(widget: &dyn Widget, options: &str, window: &str) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap();
        let status = format!(r#"{{"context_window":{window}}}"#);
        render_widget(widget, &item, &status, &FakeSystem::new([]))
    }

    const WINDOW: &str = r#"{"context_window_size":200000,"current_usage":{"input_tokens":20000,"output_tokens":10000,"cache_creation_input_tokens":5000,"cache_read_input_tokens":5000}}"#;

    #[test]
    fn renders_a_bar() {
        let full = r#"{"context_window_size":200000,"current_usage":250000}"#;
        for (options, window, expected) in [
            ("", WINDOW, "Context: [██░░░░░░░░░░░░░░] 30k/200k (15%)"),
            (
                r#","metadata":{"display":"other"}"#,
                WINDOW,
                "Context: [██░░░░░░░░░░░░░░] 30k/200k (15%)",
            ),
            (
                r#","metadata":{"display":"progress"}"#,
                WINDOW,
                "Context: [█████░░░░░░░░░░░░░░░░░░░░░░░░░░░] 30k/200k (15%)",
            ),
            (
                r#","metadata":{"display":"line"}"#,
                WINDOW,
                "Context: ━━────────────── 30k/200k (15%)",
            ),
            (
                r#","metadata":{"display":"slider"}"#,
                WINDOW,
                "Context: ▓▓░░░░░░░░ 30k/200k (15%)",
            ),
            (
                r#","metadata":{"display":"slider-only"}"#,
                WINDOW,
                "Context: ▓▓░░░░░░░░",
            ),
            ("", full, "Context: [████████████████] 250k/200k (100%)"),
            (
                r#","rawValue":true"#,
                r#"{"current_usage":5000}"#,
                "[░░░░░░░░░░░░░░░░] 5k/200k (3%)",
            ),
            (
                "",
                r#"{"context_window_size":1000000,"current_usage":50000}"#,
                "Context: [█░░░░░░░░░░░░░░░] 50k/1.0M (5%)",
            ),
            (
                r#","numberFormat":{"decimals":2}"#,
                WINDOW,
                "Context: [██░░░░░░░░░░░░░░] 30.00k/200.00k (15.00%)",
            ),
        ] {
            let text = render(&ContextBar, options, window);
            assert_eq!(text.as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_the_length() {
        for (options, expected) in [
            ("", "Ctx: 30.0k"),
            (r#","rawValue":true"#, "30.0k"),
            (r#","numberFormat":{"style":"whole"}"#, "Ctx: 30k"),
        ] {
            let text = render(&ContextLength, options, WINDOW);
            assert_eq!(text.as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_the_percentage() {
        for (options, expected) in [
            ("", "Ctx Used: 9.3%"),
            (r#","metadata":{"inverse":"true"}"#, "Ctx Left: 90.7%"),
            (r#","metadata":{"inverse":"false"}"#, "Ctx Used: 9.3%"),
            (r#","rawValue":true"#, "9.3%"),
            (
                r#","metadata":{"display":"slider"}"#,
                "Ctx Used: ▓░░░░░░░░░ 9.3%",
            ),
            (
                r#","metadata":{"display":"slider-only","inverse":"true"}"#,
                "Ctx Left: ▓▓▓▓▓▓▓▓▓░",
            ),
            (
                r#","metadata":{"display":"line"}"#,
                "Ctx Used: ━─────────────── 9.3%",
            ),
            (r#","metadata":{"display":"progress"}"#, "Ctx Used: 9.3%"),
        ] {
            let text = render(
                &ContextPercentage::Total,
                options,
                r#"{"used_percentage":9.3}"#,
            );
            assert_eq!(text.as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_nothing_without_data() {
        let widgets: [&dyn Widget; 3] = [&ContextBar, &ContextLength, &ContextPercentage::Total];
        assert!(widgets.iter().all(|w| render(*w, "", "null").is_none()));
    }
}
