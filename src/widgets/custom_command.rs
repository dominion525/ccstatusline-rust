//! What a command of the user's prints.

use super::{Widget, apply_max_width};
use crate::context::Context;
use crate::custom_command::{Outcome, Request};
use crate::settings::WidgetItem;
use crate::{terminal, width};

pub struct CustomCommand;

const DEFAULT_TIMEOUT_MS: f64 = 1000.0;
const PREVIEW_CHARACTERS: usize = 20;

impl Widget for CustomCommand {
    fn default_color(&self) -> &'static str {
        "white"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let command = item
            .command_path
            .as_deref()
            .filter(|path| !path.is_empty())?;
        let terminal_columns = context.terminal_columns();
        let output = match context.run_command(&Request {
            command,
            input: context.status.with_terminal_width(terminal_columns),
            timeout_ms: item.timeout.unwrap_or(DEFAULT_TIMEOUT_MS),
            session_id: context.status.session_id.as_deref(),
            terminal_columns,
        }) {
            Outcome::Ok { stdout } => stdout,
            Outcome::Failed { marker } => return Some(marker),
        };
        let visible = width::visible_text(&output);
        if visible.is_empty() {
            return None;
        }
        let output = if item.preserve_colors {
            output
        } else {
            visible
        };
        let shown = apply_max_width(item, &output);
        // The cut can take the end of a color away
        let end = if shown != output && terminal::has_colors(&shown) {
            "\x1b[0m"
        } else {
            ""
        };
        Some(shown + end)
    }

    /// Its name, as the command isn't to run each time the screen is drawn.
    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        let command = item.command_path.as_deref().unwrap_or_default();
        if command.is_empty() {
            return Some("[No command]".into());
        }
        let start: String = command.chars().take(PREVIEW_CHARACTERS).collect();
        let dots = if start == command { "" } else { "..." };
        Some(format!("[cmd: {start}{dots}]"))
    }

    fn has_own_colors(&self, item: &WidgetItem) -> bool {
        item.preserve_colors
    }
}

/// Ported from src/widgets/__tests__/CustomCommand.test.ts, except the TUI.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(command: &str, options: &str, status: &str) -> Option<String> {
        let command = serde_json::to_string(command).unwrap();
        let item = format!(
            r#"{{"type":"custom-command","timeout":5000,"commandPath":{command}{options}}}"#
        );
        let mut system = FakeSystem::new([]);
        system.set_env("COLUMNS", "142");
        render_widget(
            &CustomCommand,
            &serde_json::from_str(&item).unwrap(),
            status,
            &system,
        )
    }

    #[test]
    fn passes_the_status_on_with_the_terminal_width() {
        assert_eq!(
            render(
                "cat",
                "",
                r#" { "version" : "0", "cost":{"total_cost_usd":1.50}, "a":[1.0], "version":"1" } "#
            )
            .as_deref(),
            Some(r#"{"version":"1","cost":{"total_cost_usd":1.5},"a":[1],"terminal_width":142}"#)
        );
    }

    #[test]
    fn keeps_colors_only_when_asked() {
        let command = r"printf '\033[32mOK\033(B\033[m done'";
        assert_eq!(render(command, "", "{}").as_deref(), Some("OK done"));
        assert_eq!(
            render(command, r#","preserveColors":true"#, "{}").as_deref(),
            Some("\x1b[32mOK\x1b(B\x1b[m done")
        );
        for command in [
            r"printf '\033[32m\033[0m'",
            r"printf '\033]8;;https://example.com\033\\\033]8;;\033\\'",
            "",
        ] {
            assert_eq!(render(command, r#","preserveColors":true"#, "{}"), None);
        }
    }

    #[test]
    fn ends_the_color_that_a_cut_leaves_on() {
        let options = r#","preserveColors":true,"maxWidth":10"#;
        for (command, expected) in [
            (
                r"printf '\033[31mfeature/login\033[0m'",
                "\x1b[31mfeature...\x1b[0m",
            ),
            (
                r"printf '\302\23331mfeature/login\302\2330m'",
                "\u{9b}31mfeature...\x1b[0m",
            ),
            (
                r"printf '\033[38:5:208mfeature/login\033[0m'",
                "\x1b[38:5:208mfeature...\x1b[0m",
            ),
            (r"printf '\033[31mmain\033[0m'", "\x1b[31mmain\x1b[0m"),
            ("echo feature/login", "feature..."),
        ] {
            assert_eq!(render(command, options, "{}").as_deref(), Some(expected));
        }
    }

    #[test]
    fn shows_a_failure_whole() {
        let options = r#","maxWidth":5"#;
        assert_eq!(
            render("exit 12", options, "{}").as_deref(),
            Some("[Exit: 12]")
        );
    }
}
