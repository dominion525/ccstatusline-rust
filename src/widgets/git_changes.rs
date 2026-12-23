//! The widgets that show how many lines changed, staged or not.

use super::{Widget, git_error, is_hidden, render_in_work_tree, slot_symbol};
use crate::context::Context;
use crate::git::LineChanges;
use crate::settings::WidgetItem;

pub enum GitChanges {
    Both,
    Insertions,
    Deletions,
}

impl Widget for GitChanges {
    fn default_color(&self) -> &'static str {
        match self {
            GitChanges::Both => "yellow",
            GitChanges::Insertions => "green",
            GitChanges::Deletions => "red",
        }
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let Some(LineChanges {
                insertions,
                deletions,
            }) = context.git.line_changes()
            else {
                return git_error();
            };
            let inserted = slot_symbol(item, "symbolInsertions", "+");
            let deleted = slot_symbol(item, "symbolDeletions", "-");
            let (total, text) = match self {
                GitChanges::Both => (
                    insertions + deletions,
                    format!("({inserted}{insertions},{deleted}{deletions})"),
                ),
                GitChanges::Insertions => (insertions, format!("{inserted}{insertions}")),
                GitChanges::Deletions => (deletions, format!("{deleted}{deletions}")),
            };
            (total > 0 || !is_hidden(item, "zero")).then_some(text)
        })
    }
}

/// Ported from GitCountWidgets.test.ts and the tests of each widget in
/// src/widgets/__tests__, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    const WIDGETS: [GitChanges; 3] = [
        GitChanges::Both,
        GitChanges::Insertions,
        GitChanges::Deletions,
    ];

    /// What each widget shows for what `git diff` prints without and with
    /// `--cached`.
    fn render(options: &str, unstaged: &str, staged: &str) -> [Option<String>; 3] {
        let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap();
        WIDGETS.map(|widget| {
            let system = FakeSystem::new([Some("true\n"), Some(unstaged), Some(staged)]);
            render_widget(&widget, &item, "{}", &system)
        })
    }

    fn texts(texts: [&str; 3]) -> [Option<String>; 3] {
        texts.map(|text| Some(text.to_owned()))
    }

    const UNSTAGED: &str = " 2 files changed, 4 insertions(+), 9 deletions(-)\n";
    const STAGED: &str = " 2 files changed, 7 insertions(+)\n";

    #[test]
    fn adds_staged_and_unstaged_lines() {
        for options in ["", r#","rawValue":true"#, r#","character":"x""#] {
            assert_eq!(
                render(options, UNSTAGED, STAGED),
                texts(["(+11,-9)", "+11", "-9"]),
                "{options}"
            );
        }
        assert_eq!(render("", "", ""), texts(["(+0,-0)", "+0", "-0"]));
    }

    #[test]
    fn hides_zero_when_asked() {
        let hide = r#","metadata":{"hide":"zero"}"#;
        assert_eq!(render(hide, "", ""), [None, None, None]);
        assert_eq!(
            render(hide, "", STAGED),
            [Some("(+7,-0)".into()), Some("+7".into()), None]
        );
        let deletions = " 1 file changed, 3 deletions(-)";
        assert_eq!(
            render(hide, deletions, ""),
            [Some("(+0,-3)".into()), None, Some("-3".into())]
        );
    }

    #[test]
    fn replaces_or_drops_the_symbols() {
        let options = r#","metadata":{"symbolInsertions":"▲","symbolDeletions":""}"#;
        assert_eq!(
            render(options, UNSTAGED, STAGED),
            texts(["(▲11,9)", "▲11", "9"])
        );
    }

    #[test]
    fn shows_or_hides_no_git() {
        let hide = r#"{"type":"x","metadata":{"hide":"no-git"}}"#;
        for widget in WIDGETS {
            for (item, expected) in [(r#"{"type":"x"}"#, Some("(no git)")), (hide, None)] {
                let item = serde_json::from_str(item).unwrap();
                let system = FakeSystem::new([Some("false\n")]);
                let shown = render_widget(&widget, &item, "{}", &system);
                assert_eq!(shown.as_deref(), expected);
            }
        }
    }
}
