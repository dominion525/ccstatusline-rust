//! What the machine and its terminal have.

use super::{Widget, raw_or_labeled};
use crate::context::Context;
use crate::memory;
use crate::number_format::{NumberFormat, format_bytes};
use crate::settings::WidgetItem;

pub struct TerminalWidth;

impl Widget for TerminalWidth {
    fn default_color(&self) -> &'static str {
        "brightBlack"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let columns = context.terminal_columns()?;
        Some(raw_or_labeled(item, "Term: ", &columns.to_string()))
    }
}

/// The memory in use, despite the name that the original has for it.
pub struct FreeMemory;

impl Widget for FreeMemory {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let memory = memory::read(context.system)?;
        Some(memory_text(item, context, memory.used, memory.total))
    }

    fn preview(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        const GIB: f64 = 1_073_741_824.0;
        Some(memory_text(item, context, 12.4 * GIB, 16.0 * GIB))
    }
}

fn memory_text(item: &WidgetItem, context: &Context, used: f64, total: f64) -> String {
    let format = NumberFormat::for_memory(item, context.settings);
    let used = format_bytes(used, format);
    let total = format_bytes(total, format);
    raw_or_labeled(item, "Mem: ", &format!("{used}/{total}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn item(options: &str) -> WidgetItem {
        serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap()
    }

    #[test]
    fn renders_the_terminal_width() {
        let mut system = FakeSystem::new([]);
        system.set_env("COLUMNS", "120");
        let render = |options| render_widget(&TerminalWidth, &item(options), "{}", &system);
        assert_eq!(render("").as_deref(), Some("Term: 120"));
        assert_eq!(render(r#","rawValue":true"#).as_deref(), Some("120"));

        // No process has a terminal
        let system = FakeSystem::new([None]);
        let text = render_widget(&TerminalWidth, &item(""), "{}", &system);
        assert_eq!(text, None);
    }

    #[test]
    fn renders_the_memory_in_use() {
        for (options, expected) in [
            ("", "Mem: 9.2G/16.0G"),
            (r#","rawValue":true"#, "9.2G/16.0G"),
            (r#","numberFormat":{"style":"whole"}"#, "Mem: 9G/16G"),
        ] {
            let mut system = FakeSystem::new([
                Some("17179869184\n16384\n1\n"),
                Some(
                    "(page size of 16384 bytes)\nPages active: 400000.\nPages wired down: 200000.",
                ),
            ]);
            system.set_macos("user");
            let text = render_widget(&FreeMemory, &item(options), "{}", &system);
            assert_eq!(text.as_deref(), Some(expected));
        }
    }
}
