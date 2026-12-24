//! The worktree Claude Code made for the session.

use super::Widget;
use crate::context::Context;
use crate::settings::WidgetItem;

pub enum ClaudeWorktree {
    Name,
    Branch,
    /// The branch the session was on before.
    OriginalBranch,
}

impl Widget for ClaudeWorktree {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, _item: &WidgetItem, context: &Context) -> Option<String> {
        let worktree = context.status.worktree.as_ref()?;
        match self {
            ClaudeWorktree::Name => worktree.name.clone(),
            ClaudeWorktree::Branch => worktree.branch.clone(),
            ClaudeWorktree::OriginalBranch => worktree.original_branch.clone(),
        }
    }
}

/// Whether the session is in such a worktree.
pub struct WorktreeMode;

impl Widget for WorktreeMode {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let is_in_worktree = context.status.worktree.is_some();
        if item.raw_value {
            return Some(is_in_worktree.to_string());
        }
        let symbol = item.character.as_deref().unwrap_or("⎇");
        (is_in_worktree && !symbol.is_empty()).then(|| symbol.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(widget: &dyn Widget, options: &str, status: &str) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"worktree"{options}}}"#)).unwrap();
        render_widget(widget, &item, status, &FakeSystem::new([]))
    }

    #[test]
    fn renders_the_names_alone() {
        const OPTIONS: &str = r#","rawValue":true,"metadata":{"label":"W "}"#;
        for (widget, key) in [
            (ClaudeWorktree::Name, "name"),
            (ClaudeWorktree::Branch, "branch"),
            (ClaudeWorktree::OriginalBranch, "original_branch"),
        ] {
            let status = format!(r#"{{"worktree":{{"{key}":"my-feature"}}}}"#);
            let shown = render(&widget, OPTIONS, &status);
            assert_eq!(shown.as_deref(), Some("my-feature"));
            for status in [r#"{"worktree":{"path":"x"}}"#, r#"{"worktree":null}"#, "{}"] {
                assert_eq!(render(&widget, "", status), None);
            }
        }
    }

    #[test]
    fn marks_a_session_in_a_worktree() {
        for (options, inside, outside) in [
            ("", Some("⎇"), None),
            (r#","character":"W""#, Some("W"), None),
            (r#","character":"""#, None, None),
            (r#","rawValue":true"#, Some("true"), Some("false")),
        ] {
            let shown = |status| render(&WorktreeMode, options, status);
            assert_eq!(shown(r#"{"worktree":{}}"#).as_deref(), inside);
            assert_eq!(shown(r#"{"worktree":null}"#).as_deref(), outside);
            assert_eq!(shown("{}").as_deref(), outside);
        }
    }
}
