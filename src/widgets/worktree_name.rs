use super::Widget;
use crate::context::Context;
use crate::settings::WidgetItem;

/// The name of the worktree Claude Code made for the session.
pub struct WorktreeName;

impl Widget for WorktreeName {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, _item: &WidgetItem, context: &Context) -> Option<String> {
        context.status.worktree_name().map(str::to_owned)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    #[test]
    fn renders_the_name_alone() {
        for (status, expected) in [
            (r#"{"worktree":{"name":"my-feature"}}"#, Some("my-feature")),
            (r#"{"worktree":{"branch":"x"}}"#, None),
            (r#"{"worktree":null}"#, None),
            ("{}", None),
        ] {
            let item = r#"{"type":"worktree-name","metadata":{"label":"W "}}"#;
            let item = serde_json::from_str(item).unwrap();
            let rendered = render_widget(&WorktreeName, &item, status, &FakeSystem::new([]));
            assert_eq!(rendered.as_deref(), expected);
        }
    }
}
