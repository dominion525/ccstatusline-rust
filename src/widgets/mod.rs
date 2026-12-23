//! The widgets a status line is made of.

mod model;
mod version;

use crate::settings::WidgetItem;
use crate::status::StatusJson;

pub trait Widget {
    fn default_color(&self) -> &'static str;
    /// The widget's text, or `None` when there is nothing to show.
    fn render(&self, item: &WidgetItem, status: &StatusJson) -> Option<String>;
}

pub fn get(kind: &str) -> Option<&'static dyn Widget> {
    match kind {
        "model" => Some(&model::Model),
        "version" => Some(&version::Version),
        _ => None,
    }
}

/// The original's widgets that this port doesn't have yet, with `git-pr`, its
/// old name for `git-review`. Porting a widget moves it from here to `get`.
const UNPORTED: &[&str] = &[
    "output-style",
    "git-branch",
    "git-changes",
    "git-insertions",
    "git-deletions",
    "git-staged-files",
    "git-unstaged-files",
    "git-untracked-files",
    "git-clean-status",
    "git-root-dir",
    "git-review",
    "git-ci-status",
    "git-worktree",
    "git-status",
    "git-staged",
    "git-unstaged",
    "git-untracked",
    "git-ahead-behind",
    "git-conflicts",
    "git-sha",
    "git-origin-owner",
    "git-origin-repo",
    "git-origin-owner-repo",
    "git-upstream-owner",
    "git-upstream-repo",
    "git-upstream-owner-repo",
    "git-is-fork",
    "jj-bookmarks",
    "jj-workspace",
    "jj-root-dir",
    "jj-changes",
    "jj-insertions",
    "jj-deletions",
    "jj-description",
    "jj-revision",
    "current-working-dir",
    "tokens-input",
    "tokens-output",
    "tokens-cached",
    "tokens-total",
    "cache-hit-rate",
    "cache-read",
    "cache-write",
    "input-speed",
    "output-speed",
    "total-speed",
    "context-length",
    "context-window",
    "context-percentage",
    "context-percentage-usable",
    "session-clock",
    "session-cost",
    "session-cost-rate",
    "block-timer",
    "terminal-width",
    "custom-text",
    "custom-symbol",
    "custom-command",
    "link",
    "claude-session-id",
    "claude-account-email",
    "claude-status",
    "sandbox-status",
    "session-name",
    "free-memory",
    "session-usage",
    "block-forecast",
    "block-limit-timer",
    "weekly-usage",
    "weekly-limit-timer",
    "extra-usage-utilization",
    "extra-usage-remaining",
    "extra-usage-used",
    "extra-usage-limit",
    "extra-usage-daily-budget",
    "extra-usage-today",
    "weekly-sonnet-usage",
    "weekly-opus-usage",
    "fable-weekly-usage",
    "fable-weekly-limit-timer",
    "spend-limit-usage",
    "spend-limit-amount",
    "reset-timer",
    "weekly-reset-timer",
    "context-bar",
    "skills",
    "thinking-effort",
    "vim-mode",
    "voice-status",
    "fast-mode",
    "remote-control-status",
    "worktree-mode",
    "worktree-name",
    "worktree-branch",
    "worktree-original-branch",
    "compaction-counter",
    "cache-timer",
    "cache-misses",
    "last-cache-miss",
    "cache-miss-tokens",
    "cache-if-cold",
    "git-pr",
];

/// Whether the original would render this widget and this port can't. Kinds
/// that the original doesn't know either render nothing in both.
pub fn is_unported(kind: &str) -> bool {
    UNPORTED.contains(&kind)
}

/// The value alone in raw mode, otherwise after the item's label override or
/// the widget's own label.
fn raw_or_labeled(item: &WidgetItem, label: &str, value: &str) -> String {
    if item.raw_value {
        return value.to_owned();
    }
    let label = item.metadata.get("label").map_or(label, String::as_str);
    format!("{label}{value}")
}

/// Ported from src/widgets/shared/__tests__/raw-or-labeled.test.ts. The label
/// editing functions tested there belong to the TUI.
#[cfg(test)]
mod tests {
    use super::*;

    fn item(raw_value: bool, label: Option<&str>) -> WidgetItem {
        WidgetItem {
            kind: "model".into(),
            raw_value,
            metadata: label
                .map(|l| ("label".into(), l.into()))
                .into_iter()
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn every_original_widget_is_either_ported_or_listed_as_unported() {
        // 103 widgets, and the old name git-pr
        let ported = ["model", "version"];
        assert_eq!(ported.len() + UNPORTED.len(), 104);
        assert!(ported.iter().all(|kind| get(kind).is_some()));
        assert!(UNPORTED.iter().all(|kind| get(kind).is_none()));
    }

    #[test]
    fn prepends_the_default_label() {
        assert_eq!(
            raw_or_labeled(&item(false, None), "Model: ", "Opus"),
            "Model: Opus"
        );
    }

    #[test]
    fn prepends_the_label_override_verbatim() {
        assert_eq!(
            raw_or_labeled(&item(false, Some("M ")), "Model: ", "Opus"),
            "M Opus"
        );
    }

    #[test]
    fn treats_an_empty_override_as_no_label() {
        assert_eq!(
            raw_or_labeled(&item(false, Some("")), "Model: ", "Opus"),
            "Opus"
        );
    }

    #[test]
    fn ignores_the_override_in_raw_value_mode() {
        assert_eq!(
            raw_or_labeled(&item(true, Some("M ")), "Model: ", "Opus"),
            "Opus"
        );
    }
}
