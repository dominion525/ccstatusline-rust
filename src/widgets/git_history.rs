//! The widgets that show where HEAD is.

use super::{Widget, is_hidden, render_in_work_tree, slot_symbol};
use crate::context::Context;
use crate::settings::WidgetItem;

pub struct GitSha;

impl Widget for GitSha {
    fn default_color(&self) -> &'static str {
        "brightBlack"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let no_commit = || (!is_hidden(item, "no-git")).then(|| "(no commit)".to_owned());
            context.git.short_sha().or_else(no_commit)
        })
    }
}

/// Shows how many commits HEAD and its upstream don't share.
pub struct GitAheadBehind;

impl Widget for GitAheadBehind {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let Some((ahead, behind)) = context.git.ahead_behind() else {
                return (!is_hidden(item, "no-upstream")).then(|| "(no upstream)".to_owned());
            };
            let is_even = ahead == 0 && behind == 0;
            // Hidden unless the item has a list of states to hide without it
            if is_even && (!item.metadata.contains_key("hide") || is_hidden(item, "zero")) {
                return None;
            }
            if item.raw_value {
                return Some(format!("{ahead},{behind}"));
            }
            let counts = [(ahead, "symbolAhead", "↑"), (behind, "symbolBehind", "↓")];
            let shown = counts.iter().filter(|(count, ..)| is_even || *count > 0);
            let texts = shown
                .map(|(count, slot, symbol)| format!("{}{count}", slot_symbol(item, slot, symbol)));
            Some(texts.collect())
        })
    }
}

/// Ported from GitStatusWidgets.test.ts and GitAheadBehind.test.ts in
/// src/widgets/__tests__, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    /// Renders inside a work tree, for what the widget's command prints.
    fn render(widget: &dyn Widget, options: &str, output: Option<&str>) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap();
        let system = FakeSystem::new([Some("true\n"), output]);
        render_widget(widget, &item, "{}", &system)
    }

    const HIDE_NO_GIT: &str = r#","metadata":{"hide":"no-git"}"#;

    #[test]
    fn renders_the_short_commit() {
        for options in ["", HIDE_NO_GIT, r#","rawValue":true"#] {
            let shown = render(&GitSha, options, Some("abc1234\n"));
            assert_eq!(shown.as_deref(), Some("abc1234"));
        }
        let shown = render(&GitSha, "", None);
        assert_eq!(shown.as_deref(), Some("(no commit)"));
        assert_eq!(render(&GitSha, HIDE_NO_GIT, None), None);
    }

    #[test]
    fn renders_how_far_the_branches_are_apart() {
        const RAW: &str = r#","rawValue":true"#;
        const SYMBOLS: &str = r#","metadata":{"symbolAhead":"A","symbolBehind":""}"#;
        for (output, options, expected) in [
            ("2\t3\n", "", Some("↑2↓3")),
            ("2\t0\n", "", Some("↑2")),
            ("0\t3\n", "", Some("↓3")),
            ("2\t0\n", RAW, Some("2,0")),
            ("2\t3\n", SYMBOLS, Some("A23")),
            ("0\t0\n", "", None),
            ("0\t0\n", RAW, None),
            ("0\t0\n", r#","metadata":{"hide":""}"#, Some("↑0↓0")),
            ("0\t0\n", r#","metadata":{"hide":"no-git, zero"}"#, None),
            (
                "0\t0\n",
                r#","metadata":{"hide":"no-git"},"rawValue":true"#,
                Some("0,0"),
            ),
        ] {
            let shown = render(&GitAheadBehind, options, Some(output));
            assert_eq!(shown.as_deref(), expected, "{output:?} {options}");
        }
    }

    #[test]
    fn renders_or_hides_no_upstream() {
        for output in [None, Some(""), Some("2"), Some("x y")] {
            let shown = render(&GitAheadBehind, "", output);
            assert_eq!(shown.as_deref(), Some("(no upstream)"));
        }
        let hide = r#","metadata":{"hide":"no-upstream"}"#;
        assert_eq!(render(&GitAheadBehind, hide, None), None);
    }

    #[test]
    fn renders_or_hides_no_git() {
        let widgets: [&dyn Widget; 2] = [&GitSha, &GitAheadBehind];
        for widget in widgets {
            for (options, expected) in [("", Some("(no git)")), (HIDE_NO_GIT, None)] {
                let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#));
                let system = FakeSystem::new([Some("false\n")]);
                let shown = render_widget(widget, &item.unwrap(), "{}", &system);
                assert_eq!(shown.as_deref(), expected);
            }
        }
    }
}
