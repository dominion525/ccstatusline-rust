//! The widgets that show what `git status` reports.

use super::{Widget, git_error, is_hidden, raw_or_labeled, render_in_work_tree, slot_symbol};
use crate::context::Context;
use crate::git::FileStatus;
use crate::settings::WidgetItem;

/// Shows a symbol for each kind of change.
pub struct GitStatus;

impl Widget for GitStatus {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let Some(status) = context.git.file_status() else {
                return git_error();
            };
            let symbols: String = [
                (status.has_conflicts, "symbolConflicts", "!"),
                (status.staged > 0, "symbolStaged", "+"),
                (status.unstaged > 0, "symbolUnstaged", "*"),
                (status.untracked > 0, "symbolUntracked", "?"),
            ]
            .iter()
            .filter(|(is_shown, ..)| *is_shown)
            .map(|(_, slot, symbol)| slot_symbol(item, slot, symbol))
            .collect();
            (!status.is_clean()).then_some(symbols)
        })
    }
}

pub struct GitCleanStatus;

impl Widget for GitCleanStatus {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let Some(status) = context.git.file_status() else {
                return git_error();
            };
            let text = match (status.is_clean(), item.raw_value) {
                (true, true) => "clean",
                (true, false) => slot_symbol(item, "symbolClean", "✓"),
                (false, true) => "dirty",
                (false, false) => slot_symbol(item, "symbolDirty", "✗"),
            };
            Some(text.to_owned())
        })
    }
}

/// Shows a symbol while there are files with one kind of change.
pub struct ChangeFlag {
    count: fn(&FileStatus) -> usize,
    symbol: &'static str,
    color: &'static str,
}

pub static STAGED: ChangeFlag = ChangeFlag {
    count: |status| status.staged,
    symbol: "+",
    color: "green",
};

pub static UNSTAGED: ChangeFlag = ChangeFlag {
    count: |status| status.unstaged,
    symbol: "*",
    color: "yellow",
};

pub static UNTRACKED: ChangeFlag = ChangeFlag {
    count: |status| status.untracked,
    symbol: "?",
    color: "red",
};

impl Widget for ChangeFlag {
    fn default_color(&self) -> &'static str {
        self.color
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let Some(status) = context.git.file_status() else {
                return git_error();
            };
            let text = if item.raw_value {
                "true"
            } else {
                item.character.as_deref().unwrap_or(self.symbol)
            };
            ((self.count)(&status) > 0).then(|| text.to_owned())
        })
    }
}

/// Shows how many files have one kind of change.
pub struct FileCount {
    count: fn(&FileStatus) -> usize,
    label: &'static str,
    color: &'static str,
}

pub static STAGED_FILES: FileCount = FileCount {
    count: |status| status.staged,
    label: "S:",
    color: "green",
};

pub static UNSTAGED_FILES: FileCount = FileCount {
    count: |status| status.unstaged,
    label: "M:",
    color: "yellow",
};

pub static UNTRACKED_FILES: FileCount = FileCount {
    count: |status| status.untracked,
    label: "?:",
    color: "red",
};

impl Widget for FileCount {
    fn default_color(&self) -> &'static str {
        self.color
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        render_in_work_tree(item, context, || {
            let Some(status) = context.git.file_status() else {
                return git_error();
            };
            let count = (self.count)(&status);
            let is_shown = count > 0 || !is_hidden(item, "zero");
            is_shown.then(|| raw_or_labeled(item, self.label, &count.to_string()))
        })
    }
}

/// Ported from GitStatusWidgets.test.ts, GitCountWidgets.test.ts and the tests of
/// each widget in src/widgets/__tests__, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    const DIRTY: &str = "M  a\0A  b\0 M c\0MM d\0?? e\0?? f/\0";
    const CONFLICT: &str = "UU f\0";

    /// Renders for what `git status` prints, or outside a work tree for `None`.
    fn render(widget: &dyn Widget, options: &str, status: Option<&str>) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap();
        let system = match status {
            Some(status) => FakeSystem::new([Some("true\n"), Some(status)]),
            None => FakeSystem::new([Some("false\n")]),
        };
        render_widget(widget, &item, "{}", &system)
    }

    const RAW: &str = r#","rawValue":true"#;

    /// Checks what a widget shows, plain and raw, for each status.
    fn check(widget: &dyn Widget, expected: &[(&str, Option<&str>, Option<&str>)]) {
        for (status, text, raw) in expected {
            let shown = render(widget, "", Some(status));
            assert_eq!(shown.as_deref(), *text, "{status:?}");
            let shown = render(widget, RAW, Some(status));
            assert_eq!(shown.as_deref(), *raw, "{status:?} raw");
        }
    }

    #[test]
    fn shows_a_symbol_for_each_kind_of_change() {
        for (status, expected) in [
            (DIRTY, Some("+*?")),
            ("", None),
            ("A  a\0", Some("+")),
            (" M a\0", Some("*")),
            ("?? a\0", Some("?")),
            (CONFLICT, Some("!+*")),
        ] {
            check(&GitStatus, &[(status, expected, expected)]);
        }
        let symbols = r#","metadata":{"symbolConflicts":"C","symbolStaged":"S","symbolUnstaged":"","symbolUntracked":"T"}"#;
        let shown = render(&GitStatus, symbols, Some("UU a\0?? b\0"));
        assert_eq!(shown.as_deref(), Some("CST"));
    }

    #[test]
    fn shows_whether_the_work_tree_is_clean() {
        check(
            &GitCleanStatus,
            &[
                ("", Some("✓"), Some("clean")),
                (DIRTY, Some("✗"), Some("dirty")),
                (CONFLICT, Some("✗"), Some("dirty")),
                ("?? a\0", Some("✗"), Some("dirty")),
            ],
        );
        let symbols = r#","metadata":{"symbolClean":"C","symbolDirty":"D"}"#;
        for (status, expected) in [("", "C"), (DIRTY, "D")] {
            let shown = render(&GitCleanStatus, symbols, Some(status));
            assert_eq!(shown.as_deref(), Some(expected));
        }
    }

    #[test]
    fn shows_a_flag_only_while_there_are_changes() {
        for (widget, symbol, set, unset) in [
            (&STAGED, "+", "M  a\0", " M a\0"),
            (&UNSTAGED, "*", " M a\0", "?? a\0"),
            (&UNTRACKED, "?", "?? a\0", "M  a\0"),
        ] {
            check(
                widget,
                &[
                    (set, Some(symbol), Some("true")),
                    (DIRTY, Some(symbol), Some("true")),
                    (unset, None, None),
                    ("", None, None),
                ],
            );
            for (character, expected) in [("★", "★"), ("", "")] {
                let option = format!(r#","character":"{character}""#);
                assert_eq!(
                    render(widget, &option, Some(set)).as_deref(),
                    Some(expected)
                );
                assert_eq!(render(widget, &option, Some(unset)), None);
            }
        }
    }

    #[test]
    fn counts_files() {
        for (widget, dirty, raw, zero) in [
            (&STAGED_FILES, "S:3", "3", "S:0"),
            (&UNSTAGED_FILES, "M:2", "2", "M:0"),
            (&UNTRACKED_FILES, "?:2", "2", "?:0"),
        ] {
            check(
                widget,
                &[(DIRTY, Some(dirty), Some(raw)), ("", Some(zero), Some("0"))],
            );
            let hide_zero = r#","metadata":{"hide":"zero"}"#;
            assert_eq!(render(widget, hide_zero, Some("")), None);
            assert_eq!(
                render(widget, hide_zero, Some(DIRTY)).as_deref(),
                Some(dirty)
            );
            let label = r#","metadata":{"label":"Files "}"#;
            let labeled = format!("Files {raw}");
            assert_eq!(render(widget, label, Some(DIRTY)), Some(labeled));
        }
    }

    #[test]
    fn shows_or_hides_no_git() {
        let widgets: [&dyn Widget; 8] = [
            &GitStatus,
            &GitCleanStatus,
            &STAGED,
            &UNSTAGED,
            &UNTRACKED,
            &STAGED_FILES,
            &UNSTAGED_FILES,
            &UNTRACKED_FILES,
        ];
        for widget in widgets {
            for options in ["", RAW, r#","metadata":{"hide":"zero"}"#] {
                let shown = render(widget, options, None);
                assert_eq!(shown.as_deref(), Some("(no git)"));
            }
            assert_eq!(
                render(widget, r#","metadata":{"hide":"no-git"}"#, None),
                None
            );
        }
    }
}
