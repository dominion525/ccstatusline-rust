//! The widgets a status line is made of.

mod block_forecast;
mod block_timer;
mod cache_expiry;
mod cache_misses;
mod cache_tokens;
mod claude_features;
mod claude_session;
pub mod claude_status;
mod claude_worktree;
mod compaction_counter;
mod context_usage;
mod current_dir;
mod custom;
mod custom_command;
mod environment;
mod extra_usage;
mod git_branch;
mod git_changes;
mod git_ci_status;
mod git_conflicts;
mod git_history;
mod git_remote;
mod git_review;
mod git_root_dir;
mod git_status;
mod git_worktree;
mod jj;
mod jj_changes;
mod limit_timer;
mod model;
mod own_version;
mod reset_timer;
mod session_clock;
mod session_cost;
mod skills;
pub mod speed;
mod spend_limit;
pub mod thinking_effort;
mod token_count;
pub mod usage_bar;
mod usage_percent;
mod usage_time;
mod version;

use cache_expiry::{CacheIfCold, CacheTimer};
use cache_misses::CacheMisses;
use cache_tokens::CacheTokens;
use claude_worktree::{ClaudeWorktree, WorktreeMode};
use context_usage::ContextPercentage;
use custom::Custom;
use extra_usage::ExtraUsageWidget;
use git_changes::GitChanges;
use jj::JjWidget;
use jj_changes::JjChanges;

use crate::context::Context;
use crate::git::Git;
use crate::js;
use crate::settings::WidgetItem;
use crate::width;

pub trait Widget {
    fn default_color(&self) -> &'static str;
    /// The widget's text, or `None` when there is nothing to show.
    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String>;
    /// What the configuration screen shows for it, where that isn't what it
    /// renders in the sample session.
    fn preview(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        self.render(item, context)
    }
    /// Whether the text colors parts of itself and leaves the rest to the
    /// renderer.
    fn colors_only_its_runs(&self, _item: &WidgetItem) -> bool {
        false
    }
    /// Whether the text has colors of its own, which replace the item's.
    fn has_own_colors(&self, _item: &WidgetItem) -> bool {
        false
    }
    /// Whether it only decorates the widget it is merged with.
    fn is_decorative(&self) -> bool {
        false
    }
    /// An option set on the item that this port doesn't support.
    fn unsupported_option(&self, _item: &WidgetItem) -> Option<&'static str> {
        None
    }
}

/// `None` for what isn't a widget. That renders nothing.
pub fn get(kind: &str) -> Option<&'static dyn Widget> {
    match kind {
        "block-forecast" => Some(&block_forecast::BlockForecast),
        "block-limit-timer" => Some(&limit_timer::SESSION),
        "block-timer" => Some(&block_timer::BlockTimer),
        "cache-hit-rate" => Some(&CacheTokens::HitRate),
        "cache-if-cold" => Some(&CacheIfCold),
        "cache-miss-tokens" => Some(&CacheMisses::Tokens),
        "cache-misses" => Some(&CacheMisses::Count),
        "cache-read" => Some(&CacheTokens::Read),
        "cache-timer" => Some(&CacheTimer),
        "cache-write" => Some(&CacheTokens::Write),
        "claude-session-id" => Some(&claude_session::SessionId),
        "compaction-counter" => Some(&compaction_counter::CompactionCounter),
        "context-bar" => Some(&context_usage::ContextBar),
        "context-length" => Some(&context_usage::ContextLength),
        "context-percentage" => Some(&ContextPercentage::Total),
        "context-percentage-usable" => Some(&ContextPercentage::Usable),
        "context-window" => Some(&context_usage::ContextWindow),
        "current-working-dir" => Some(&current_dir::CurrentWorkingDir),
        "free-memory" => Some(&environment::FreeMemory),
        "terminal-width" => Some(&environment::TerminalWidth),
        "custom-command" => Some(&custom_command::CustomCommand),
        "custom-symbol" => Some(&Custom::Symbol),
        "custom-text" => Some(&Custom::Text),
        "link" => Some(&custom::Link),
        "extra-usage-daily-budget" => Some(&ExtraUsageWidget::DailyBudget),
        "extra-usage-limit" => Some(&ExtraUsageWidget::Limit),
        "extra-usage-remaining" => Some(&ExtraUsageWidget::Remaining),
        "extra-usage-today" => Some(&ExtraUsageWidget::Today),
        "extra-usage-used" => Some(&ExtraUsageWidget::Used),
        "extra-usage-utilization" => Some(&ExtraUsageWidget::Utilization),
        "fable-weekly-limit-timer" => Some(&limit_timer::FABLE_WEEKLY),
        "fable-weekly-usage" => Some(&usage_percent::FABLE_WEEKLY),
        "git-ahead-behind" => Some(&git_history::GitAheadBehind),
        "git-branch" => Some(&git_branch::GitBranch),
        "git-changes" => Some(&GitChanges::Both),
        "git-ci-status" => Some(&git_ci_status::GitCiStatus),
        "git-clean-status" => Some(&git_status::GitCleanStatus),
        "git-conflicts" => Some(&git_conflicts::GitConflicts),
        "git-deletions" => Some(&GitChanges::Deletions),
        "git-insertions" => Some(&GitChanges::Insertions),
        "git-is-fork" => Some(&git_remote::GitIsFork),
        "git-origin-owner" => Some(&git_remote::ORIGIN_OWNER),
        "git-origin-owner-repo" => Some(&git_remote::ORIGIN_OWNER_REPO),
        "git-origin-repo" => Some(&git_remote::ORIGIN_REPO),
        // git-pr is its old name
        "git-review" | "git-pr" => Some(&git_review::GitReview),
        "git-root-dir" => Some(&git_root_dir::GitRootDir),
        "git-sha" => Some(&git_history::GitSha),
        "git-staged" => Some(&git_status::STAGED),
        "git-staged-files" => Some(&git_status::STAGED_FILES),
        "git-status" => Some(&git_status::GitStatus),
        "git-unstaged" => Some(&git_status::UNSTAGED),
        "git-unstaged-files" => Some(&git_status::UNSTAGED_FILES),
        "git-untracked" => Some(&git_status::UNTRACKED),
        "git-untracked-files" => Some(&git_status::UNTRACKED_FILES),
        "git-upstream-owner" => Some(&git_remote::UPSTREAM_OWNER),
        "git-upstream-owner-repo" => Some(&git_remote::UPSTREAM_OWNER_REPO),
        "git-upstream-repo" => Some(&git_remote::UPSTREAM_REPO),
        "git-worktree" => Some(&git_worktree::GitWorktree),
        "input-speed" => Some(&speed::INPUT),
        "jj-bookmarks" => Some(&JjWidget::Bookmarks),
        "jj-changes" => Some(&JjChanges(GitChanges::Both)),
        "jj-deletions" => Some(&JjChanges(GitChanges::Deletions)),
        "jj-insertions" => Some(&JjChanges(GitChanges::Insertions)),
        "jj-description" => Some(&JjWidget::Description),
        "jj-revision" => Some(&JjWidget::Revision),
        "jj-root-dir" => Some(&JjWidget::RootDir),
        "jj-workspace" => Some(&JjWidget::Workspace),
        "last-cache-miss" => Some(&CacheMisses::Last),
        "model" => Some(&model::Model),
        "output-speed" => Some(&speed::OUTPUT),
        "reset-timer" => Some(&reset_timer::SESSION),
        "session-clock" => Some(&session_clock::SessionClock),
        "output-style" => Some(&claude_session::OutputStyle),
        "remote-control-status" => Some(&claude_features::RemoteControlStatus),
        "sandbox-status" => Some(&claude_features::SandboxStatus),
        "claude-account-email" => Some(&claude_session::AccountEmail),
        "claude-status" => Some(&claude_status::ClaudeStatus),
        "session-name" => Some(&claude_session::SessionName),
        "session-cost" => Some(&session_cost::SessionCost),
        "session-cost-rate" => Some(&session_cost::SessionCostRate),
        "session-usage" => Some(&usage_percent::SESSION),
        "spend-limit-amount" => Some(&spend_limit::SpendLimit::Amount),
        "spend-limit-usage" => Some(&spend_limit::SpendLimit::Usage),
        "tokens-cached" => Some(&token_count::CACHED),
        "tokens-input" => Some(&token_count::INPUT),
        "tokens-output" => Some(&token_count::OUTPUT),
        "tokens-total" => Some(&token_count::TOTAL),
        "total-speed" => Some(&speed::TOTAL),
        "version" => Some(&version::Version),
        // Only this port has it
        "ccstatusline-rust-version" => Some(&own_version::OwnVersion),
        "weekly-limit-timer" => Some(&limit_timer::WEEKLY),
        "weekly-opus-usage" => Some(&usage_percent::WEEKLY_OPUS),
        "weekly-reset-timer" => Some(&reset_timer::WEEKLY),
        "weekly-sonnet-usage" => Some(&usage_percent::WEEKLY_SONNET),
        "weekly-usage" => Some(&usage_percent::WEEKLY),
        "fast-mode" => Some(&claude_session::FastMode),
        "skills" => Some(&skills::Skills),
        "thinking-effort" => Some(&thinking_effort::ThinkingEffort),
        "vim-mode" => Some(&claude_session::VimMode),
        "voice-status" => Some(&claude_features::VoiceStatus),
        "worktree-branch" => Some(&ClaudeWorktree::Branch),
        "worktree-mode" => Some(&WorktreeMode),
        "worktree-name" => Some(&ClaudeWorktree::Name),
        "worktree-original-branch" => Some(&ClaudeWorktree::OriginalBranch),
        _ => None,
    }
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

/// The item's symbol override or the widget's own symbol, and a space. An empty
/// override drops the space too.
fn symbol_prefix(item: &WidgetItem, symbol: &str) -> String {
    match item.character.as_deref().unwrap_or(symbol) {
        "" => String::new(),
        symbol => format!("{symbol} "),
    }
}

/// The item's display format, or the first when it has none of the widget's.
fn display_format<'a>(item: &WidgetItem, formats: &[&'a str]) -> &'a str {
    let format = item.metadata.get("format");
    let known = formats
        .iter()
        .find(|known| format.is_some_and(|f| f == *known));
    known.unwrap_or(&formats[0])
}

/// One of several symbols of a widget: the item's override or the widget's own.
fn slot_symbol<'a>(item: &'a WidgetItem, slot: &str, symbol: &'a str) -> &'a str {
    item.metadata.get(slot).map_or(symbol, String::as_str)
}

/// Renders inside a git work tree; outside, says so unless the item hides that.
fn render_in_work_tree(
    item: &WidgetItem,
    context: &Context,
    render: impl FnOnce() -> Option<String>,
) -> Option<String> {
    if context.git.is_inside_work_tree() {
        render()
    } else {
        (!is_hidden(item, "no-git")).then(|| "(no git)".to_owned())
    }
}

/// Renders what git says of the changes. Its failure must not pass for no changes.
fn render_git_changes<'a, 'b, T>(
    item: &WidgetItem,
    context: &'b Context<'a>,
    read: impl FnOnce(&'b Git<'a>) -> Option<T>,
    render: impl FnOnce(T) -> Option<String>,
) -> Option<String> {
    render_in_work_tree(item, context, || match read(&context.git) {
        Some(changes) => render(changes),
        None => Some("(git error)".to_owned()),
    })
}

/// The last name in a path. One of separators alone stays as it is.
fn last_name(path: &str) -> &str {
    let mut names = path.rsplit(['/', '\\']).filter(|name| !name.is_empty());
    names.next().unwrap_or(path)
}

/// Shortens all names but the last to a letter, as the fish shell does with
/// directories, and a name without slashes too.
fn shorten_ref(name: &str) -> String {
    let first = |name| width::split_grapheme(name).0;
    let Some((start, last)) = name.rsplit_once('/') else {
        return first(name).to_owned();
    };
    let start: Vec<_> = start.split('/').map(first).collect();
    format!("{}/{last}", start.join("/"))
}

/// The text cut to the item's width limit, if it has one.
fn apply_max_width(item: &WidgetItem, text: &str) -> String {
    match item.max_width {
        Some(columns) if columns > 0.0 => width::truncate(text, columns as usize),
        _ => text.to_owned(),
    }
}

pub fn is_flag_enabled(item: &WidgetItem, key: &str) -> bool {
    item.metadata.get(key).is_some_and(|value| value == "true")
}

/// Whether the item's comma-separated `hide` list has the state.
pub fn is_hidden(item: &WidgetItem, state: &str) -> bool {
    item.metadata
        .get("hide")
        .is_some_and(|states| states.split(',').any(|key| js::trim(key) == state))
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
    fn says_so_when_git_cannot_tell_what_changed() {
        use crate::test_support::{FakeSystem, render_git_widget};

        for kind in [
            "git-changes",
            "git-clean-status",
            "git-conflicts",
            "git-deletions",
            "git-insertions",
            "git-staged",
            "git-staged-files",
            "git-status",
            "git-unstaged",
            "git-unstaged-files",
            "git-untracked",
            "git-untracked-files",
        ] {
            let mut item = item(true, None);
            item.metadata.insert("hide".into(), "zero".into());
            let system = FakeSystem::new([Some("true\n"), None]);
            let shown = render_git_widget(get(kind).unwrap(), &item, &system);
            assert_eq!(shown.as_deref(), Some("(git error)"), "{kind}");
        }
    }

    #[test]
    fn shortens_names_as_fish_does() {
        for (name, expected) in [
            ("main", "m"),
            ("feature/worktree", "f/worktree"),
            ("fix/np/story", "f/n/story"),
            ("🇨🇳release", "🇨🇳"),
            ("👍🏽fix/topic", "👍🏽/topic"),
            ("❤️health/topic", "❤️/topic"),
            (
                "🇨🇳release/👩‍💻tools/e\u{301}quipe/topic",
                "🇨🇳/👩‍💻/e\u{301}/topic",
            ),
            ("feature/👩‍💻tools", "f/👩‍💻tools"),
        ] {
            assert_eq!(shorten_ref(name), expected);
        }
    }

    #[test]
    fn has_every_widget_of_the_original() {
        // 103 widgets, and the old name git-pr
        let kinds = [
            "block-forecast",
            "block-limit-timer",
            "block-timer",
            "cache-hit-rate",
            "cache-if-cold",
            "cache-miss-tokens",
            "cache-misses",
            "cache-read",
            "last-cache-miss",
            "cache-timer",
            "cache-write",
            "context-bar",
            "context-length",
            "context-percentage",
            "extra-usage-daily-budget",
            "extra-usage-limit",
            "extra-usage-remaining",
            "extra-usage-today",
            "extra-usage-used",
            "extra-usage-utilization",
            "fable-weekly-limit-timer",
            "fable-weekly-usage",
            "git-ahead-behind",
            "git-branch",
            "git-changes",
            "git-ci-status",
            "git-clean-status",
            "git-conflicts",
            "git-deletions",
            "git-insertions",
            "git-is-fork",
            "git-origin-owner",
            "git-origin-owner-repo",
            "git-origin-repo",
            "git-pr",
            "git-review",
            "git-root-dir",
            "git-sha",
            "git-staged",
            "git-staged-files",
            "git-status",
            "git-unstaged",
            "git-unstaged-files",
            "git-untracked",
            "git-untracked-files",
            "git-upstream-owner",
            "git-upstream-owner-repo",
            "git-upstream-repo",
            "git-worktree",
            "input-speed",
            "jj-bookmarks",
            "jj-changes",
            "jj-deletions",
            "jj-description",
            "jj-insertions",
            "jj-revision",
            "jj-root-dir",
            "jj-workspace",
            "model",
            "output-speed",
            "reset-timer",
            "session-clock",
            "session-cost",
            "session-usage",
            "spend-limit-amount",
            "spend-limit-usage",
            "tokens-cached",
            "tokens-input",
            "tokens-output",
            "tokens-total",
            "total-speed",
            "version",
            "weekly-limit-timer",
            "weekly-opus-usage",
            "weekly-reset-timer",
            "weekly-sonnet-usage",
            "weekly-usage",
            "claude-session-id",
            "context-window",
            "fast-mode",
            "context-percentage-usable",
            "output-style",
            "remote-control-status",
            "sandbox-status",
            "thinking-effort",
            "compaction-counter",
            "claude-account-email",
            "claude-status",
            "session-name",
            "custom-command",
            "custom-symbol",
            "custom-text",
            "link",
            "current-working-dir",
            "free-memory",
            "terminal-width",
            "skills",
            "voice-status",
            "session-cost-rate",
            "vim-mode",
            "worktree-branch",
            "worktree-mode",
            "worktree-name",
            "worktree-original-branch",
        ];
        assert_eq!(kinds.len(), 104);
        assert!(kinds.iter().all(|kind| get(kind).is_some()));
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
