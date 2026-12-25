//! The widgets that show one thing about the jj workspace.

use super::{Widget, is_hidden, last_name, raw_or_labeled, symbol_prefix};
use crate::context::Context;
use crate::settings::WidgetItem;

pub enum JjWidget {
    Bookmarks,
    Description,
    Revision,
    RootDir,
    Workspace,
}

impl JjWidget {
    fn symbol(&self) -> Option<&'static str> {
        match self {
            JjWidget::Bookmarks => Some("🔖"),
            JjWidget::Revision => Some("\u{f1fa}"),
            JjWidget::Workspace => Some("◆"),
            JjWidget::Description | JjWidget::RootDir => None,
        }
    }

    fn prefix(&self, item: &WidgetItem) -> Option<String> {
        self.symbol().map(|symbol| symbol_prefix(item, symbol))
    }

    fn text(&self, item: &WidgetItem, value: &str) -> String {
        match self.prefix(item) {
            Some(prefix) => raw_or_labeled(item, &prefix, value),
            None => value.to_owned(),
        }
    }

    /// What to show, or else what to say instead.
    fn value(&self, context: &Context) -> Result<String, &'static str> {
        const NO_JJ: &str = "no jj";
        let jj = &context.jj;
        let root = jj.root().ok_or(NO_JJ)?;
        match self {
            JjWidget::Bookmarks => Some(jj.bookmarks().join(", "))
                .filter(|names| !names.is_empty())
                .ok_or("(none)"),
            JjWidget::Description => match jj.description().ok_or(NO_JJ)? {
                description if description.is_empty() => Ok("(no description)".to_owned()),
                description => Ok(description),
            },
            JjWidget::Revision => jj.change_id().ok_or(NO_JJ),
            JjWidget::RootDir => Ok(last_name(&root).to_owned()),
            JjWidget::Workspace => jj.workspace().ok_or(NO_JJ),
        }
    }
}

impl Widget for JjWidget {
    fn default_color(&self) -> &'static str {
        match self {
            JjWidget::Bookmarks => "magenta",
            JjWidget::Description => "white",
            JjWidget::Revision => "green",
            JjWidget::RootDir => "cyan",
            JjWidget::Workspace => "blue",
        }
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        match self.value(context) {
            Ok(value) => Some(self.text(item, &value)),
            Err(_) if is_hidden(item, "no-jj") => None,
            Err(missing) => Some(self.prefix(item).unwrap_or_default() + missing),
        }
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        let value = match self {
            JjWidget::Bookmarks => "main",
            JjWidget::Description => "(no description)",
            JjWidget::Revision => "kkmpptxz",
            JjWidget::RootDir => "my-repo",
            JjWidget::Workspace => "default",
        };
        Some(self.text(item, value))
    }
}

/// Ported from the tests of each widget and JjWidgetSharedBehavior.test.ts in
/// src/widgets/__tests__, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    const WIDGETS: [JjWidget; 5] = [
        JjWidget::Bookmarks,
        JjWidget::Description,
        JjWidget::Revision,
        JjWidget::RootDir,
        JjWidget::Workspace,
    ];

    /// What each widget shows when its command prints that in a workspace.
    fn render(options: &str, output: Option<&str>) -> [Option<String>; 5] {
        let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap();
        WIDGETS.map(|widget| {
            let system = FakeSystem::new([Some("/me/repo\n"), output]);
            render_widget(&widget, &item, "{}", &system)
        })
    }

    fn texts(texts: [&str; 5]) -> [Option<String>; 5] {
        texts.map(|text| Some(text.to_owned()))
    }

    #[test]
    fn shows_what_jj_prints() {
        assert_eq!(
            render("", Some("main x\n")),
            texts([
                "🔖 main, x",
                "main x",
                "\u{f1fa} main x",
                "repo",
                "◆ main x"
            ])
        );
        assert_eq!(
            render(r#","rawValue":true"#, Some("a\n\nb\n")),
            texts(["a, b", "a\n\nb", "a\n\nb", "repo", "a"])
        );
        assert_eq!(
            render(r#","character":"@""#, Some("a")),
            texts(["@ a", "a", "@ a", "repo", "@ a"])
        );
        assert_eq!(
            render(r#","character":"""#, Some("a")),
            texts(["a", "a", "a", "repo", "a"])
        );
    }

    #[test]
    fn says_when_there_is_nothing() {
        let raw = r#","rawValue":true"#;
        for options in ["", raw] {
            assert_eq!(
                render(options, Some("\n")),
                texts([
                    "🔖 (none)",
                    "(no description)",
                    "\u{f1fa} no jj",
                    "repo",
                    "◆ no jj"
                ])
            );
            assert_eq!(
                render(options, None),
                texts(["🔖 (none)", "no jj", "\u{f1fa} no jj", "repo", "◆ no jj"])
            );
        }
        let hide = r#","metadata":{"hide":"no-jj"}"#;
        let root = || Some("repo".to_owned());
        assert_eq!(render(hide, None), [None, None, None, root(), None]);
    }

    #[test]
    fn says_or_hides_that_there_is_no_workspace() {
        for (hide, expected) in [
            (
                "",
                ["🔖 no jj", "no jj", "\u{f1fa} no jj", "no jj", "◆ no jj"].map(Some),
            ),
            ("no-jj", [None; 5]),
        ] {
            let item = format!(r#"{{"type":"x","metadata":{{"hide":"{hide}"}}}}"#);
            let item = serde_json::from_str(&item).unwrap();
            for (widget, expected) in WIDGETS.iter().zip(expected) {
                let system = FakeSystem::new([None]);
                let shown = render_widget(widget, &item, "{}", &system);
                assert_eq!(shown.as_deref(), expected);
            }
        }
    }
}
