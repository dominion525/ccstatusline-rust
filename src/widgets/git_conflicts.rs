use super::{Widget, git_error, is_hidden, render_in_work_tree, slot_symbol};
use crate::context::Context;
use crate::settings::WidgetItem;

/// Shows how many files have merge conflicts.
pub struct GitConflicts;

impl Widget for GitConflicts {
    fn default_color(&self) -> &'static str {
        "red"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let Some(count) = context.git.conflict_count() else {
                return git_error();
            };
            if count == 0 && is_hidden(item, "zero") {
                return None;
            }
            if item.raw_value {
                return Some(count.to_string());
            }
            let zero_display = item.metadata.get("zeroDisplay");
            if count == 0 && zero_display.is_some_and(|display| display == "clean") {
                return Some(slot_symbol(item, "symbolClean", "✓").to_owned());
            }
            let symbol = item.character.as_deref().unwrap_or("⚠");
            Some(format!("{symbol}{count}"))
        })
    }
}

/// Ported from src/widgets/__tests__/GitConflicts.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, conflicts: Option<&str>) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"git-conflicts"{options}}}"#));
        let system = match conflicts {
            Some(conflicts) => FakeSystem::new([Some("true\n"), Some(conflicts)]),
            None => FakeSystem::new([Some("false\n")]),
        };
        render_widget(&GitConflicts, &item.unwrap(), "{}", &system)
    }

    #[test]
    fn renders_the_count() {
        let two = "100644 x 1\ta b\x00100644 x 2\ta b\x00100644 x 1\ta  b\0";
        for (options, none, some) in [
            ("", Some("⚠0"), "⚠2"),
            (r#","rawValue":true"#, Some("0"), "2"),
            (r#","character":"C""#, Some("C0"), "C2"),
            (r#","character":"""#, Some("0"), "2"),
            (r#","metadata":{"hide":"zero"}"#, None, "⚠2"),
            (r#","metadata":{"hide":"zero"},"rawValue":true"#, None, "2"),
            (r#","metadata":{"zeroDisplay":"clean"}"#, Some("✓"), "⚠2"),
            (r#","metadata":{"zeroDisplay":"x"}"#, Some("⚠0"), "⚠2"),
            (
                r#","metadata":{"zeroDisplay":"clean","symbolClean":"★"}"#,
                Some("★"),
                "⚠2",
            ),
            (
                r#","metadata":{"zeroDisplay":"clean"},"rawValue":true"#,
                Some("0"),
                "2",
            ),
            (
                r#","metadata":{"hide":"zero","zeroDisplay":"clean"}"#,
                None,
                "⚠2",
            ),
        ] {
            assert_eq!(render(options, Some("")).as_deref(), none, "{options}");
            assert_eq!(render(options, Some(two)).as_deref(), Some(some));
        }
    }

    #[test]
    fn renders_or_hides_no_git() {
        assert_eq!(render("", None).as_deref(), Some("(no git)"));
        assert_eq!(render(r#","metadata":{"hide":"no-git"}"#, None), None);
    }
}
