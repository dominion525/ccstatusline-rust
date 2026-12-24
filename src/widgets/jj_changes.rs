//! The widgets that show how many lines the jj change adds and removes.

use super::{Widget, is_hidden, slot_symbol};
use crate::context::Context;
use crate::git::LineChanges;
use crate::settings::WidgetItem;

pub enum JjChanges {
    Both,
    Insertions,
    Deletions,
}

impl Widget for JjChanges {
    fn default_color(&self) -> &'static str {
        match self {
            JjChanges::Both => "yellow",
            JjChanges::Insertions => "green",
            JjChanges::Deletions => "red",
        }
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        if context.jj.root().is_none() {
            return (!is_hidden(item, "no-jj")).then(|| "(no jj)".to_owned());
        }
        let LineChanges {
            insertions,
            deletions,
        } = context.jj.line_changes();
        let inserted = slot_symbol(item, "symbolInsertions", "+");
        let deleted = slot_symbol(item, "symbolDeletions", "-");
        Some(match self {
            JjChanges::Both => format!("({inserted}{insertions},{deleted}{deletions})"),
            JjChanges::Insertions => format!("{inserted}{insertions}"),
            JjChanges::Deletions => format!("{deleted}{deletions}"),
        })
    }
}

/// Ported from the tests of each widget and JjWidgetSharedBehavior.test.ts in
/// src/widgets/__tests__, and from src/utils/__tests__/jj.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    /// What each widget shows for what `jj root` and `jj diff` print.
    fn render(options: &str, outputs: &[Option<&str>]) -> [Option<String>; 3] {
        let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap();
        [JjChanges::Both, JjChanges::Insertions, JjChanges::Deletions].map(|widget| {
            let system = FakeSystem::new(outputs.iter().copied());
            render_widget(&widget, &item, "{}", &system)
        })
    }

    fn texts(texts: [&str; 3]) -> [Option<String>; 3] {
        texts.map(|text| Some(text.to_owned()))
    }

    const ROOT: Option<&str> = Some("/me/repo\n");

    #[test]
    fn shows_the_lines_of_the_summary() {
        for (stat, expected) in [
            (
                "a | 5 +++--\n1 file changed, 3 insertions(+), 2 deletions(-)\n",
                ["(+3,-2)", "+3", "-2"],
            ),
            (
                "9 insertions, 8 deletions | 2 +-\n1 file changed, 1 insertion(+), 1 deletion(-)",
                ["(+1,-1)", "+1", "-1"],
            ),
            ("2 files changed, 5 insertions(+)", ["(+5,-0)", "+5", "-0"]),
            ("1 file changed, 4 deletions(-)", ["(+0,-4)", "+0", "-4"]),
            ("", ["(+0,-0)", "+0", "-0"]),
        ] {
            assert_eq!(render("", &[ROOT, Some(stat)]), texts(expected), "{stat}");
        }
        assert_eq!(
            render(r#","metadata":{"hide":"no-jj"}"#, &[ROOT, None]),
            texts(["(+0,-0)", "+0", "-0"])
        );
    }

    #[test]
    fn replaces_or_drops_the_symbols() {
        let stat = Some("1 file changed, 3 insertions(+), 2 deletions(-)");
        let options = r#","metadata":{"symbolInsertions":"▲","symbolDeletions":""}"#;
        assert_eq!(render(options, &[ROOT, stat]), texts(["(▲3,2)", "▲3", "2"]));
    }

    #[test]
    fn says_or_hides_that_there_is_no_workspace() {
        assert_eq!(render("", &[None]), texts(["(no jj)"; 3]));
        let hide = r#","metadata":{"hide":"no-jj"}"#;
        assert_eq!(render(hide, &[None]), [None, None, None]);
    }
}
