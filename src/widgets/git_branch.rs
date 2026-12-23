use std::path::Path;

use super::{Widget, is_flag_enabled, is_hidden, symbol_prefix};
use crate::context::Context;
use crate::jj;
use crate::settings::WidgetItem;

pub struct GitBranch;

impl Widget for GitBranch {
    fn default_color(&self) -> &'static str {
        "magenta"
    }

    fn unsupported_option(&self, item: &WidgetItem) -> Option<&'static str> {
        let is_link = is_flag_enabled(item, "linkToRepo")
            || (!item.metadata.contains_key("linkToRepo") && is_flag_enabled(item, "linkToGitHub"));
        if is_link {
            Some("linkToRepo")
        } else if is_flag_enabled(item, "fishStyle") {
            Some("fishStyle")
        } else if item.max_width.is_some_and(|width| width > 0.0) {
            Some("maxWidth")
        } else {
            None
        }
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let prefix = symbol_prefix(item, "⎇");
        match current_ref(context) {
            Some(name) if item.raw_value => Some(name),
            Some(name) => Some(format!("{prefix}{name}")),
            None if is_hidden(item, "no-git") => None,
            None => Some(format!("{prefix}no git")),
        }
    }
}

/// The branch, or the commit in parentheses on a detached HEAD.
fn current_ref(context: &Context) -> Option<String> {
    if !context.git.is_inside_work_tree() {
        return None;
    }
    // The full ref, since --short turns it into "heads/<name>" when a tag has
    // the same name
    if let Some(name) = context.git.run("symbolic-ref HEAD") {
        return Some(match name.strip_prefix("refs/heads/") {
            Some(branch) => branch.to_owned(),
            None => name,
        });
    }
    // jj keeps git's HEAD detached in a colocated repository, on a commit the
    // user never checked out
    if is_colocated_jj_repository(context) {
        return None;
    }
    context.git.short_sha().map(|sha| format!("({sha})"))
}

/// Whether the work tree itself holds the .jj. `jj root` alone also succeeds in
/// a plain git repository anywhere under a jj workspace.
fn is_colocated_jj_repository(context: &Context) -> bool {
    jj::is_inside_repository(context.system, context.cwd)
        && context
            .git
            .run("rev-parse --show-toplevel")
            .is_some_and(|top_level| Path::new(&top_level).join(".jj").is_dir())
}

/// Ported from src/widgets/__tests__/GitBranch.test.ts, except the TUI and the
/// options in `unsupported_option`.
#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::test_support::{FakeSystem, TempDir, render_widget};

    const GIT: &str =
        "git -c core.fsmonitor= -c safe.bareRepository=explicit -c diff.autoRefreshIndex=false";

    fn item(json: &str) -> WidgetItem {
        serde_json::from_str(json).unwrap()
    }

    fn render(options: &str, system: &FakeSystem) -> Option<String> {
        let item = item(&format!(r#"{{"type":"git-branch"{options}}}"#));
        render_widget(&GitBranch, &item, "{}", system)
    }

    const HIDE: &str = r#","metadata":{"hide":"no-git"}"#;

    #[test]
    fn renders_the_branch_name() {
        let outputs = [Some("true\n"), Some("refs/heads/feature/worktree\n")];
        let system = FakeSystem::new(outputs);
        assert_eq!(render("", &system).as_deref(), Some("⎇ feature/worktree"));
        assert_eq!(
            system.commands(),
            [
                format!("{GIT} rev-parse --is-inside-work-tree"),
                format!("{GIT} symbolic-ref HEAD")
            ]
        );
        assert_eq!(
            render(r#","rawValue":true"#, &FakeSystem::new(outputs)).as_deref(),
            Some("feature/worktree")
        );
    }

    #[test]
    fn renders_a_head_outside_refs_heads_in_full() {
        let system = FakeSystem::new([Some("true"), Some("refs/other/x")]);
        assert_eq!(render("", &system).as_deref(), Some("⎇ refs/other/x"));
    }

    #[test]
    fn replaces_or_drops_the_symbol() {
        for (symbol, expected) in [("B", "B main"), ("", "main")] {
            let system = FakeSystem::new([Some("true"), Some("refs/heads/main")]);
            let options = format!(r#","character":"{symbol}""#);
            assert_eq!(render(&options, &system).as_deref(), Some(expected));
        }
    }

    #[test]
    fn renders_the_short_commit_on_a_detached_head() {
        let system = FakeSystem::new([Some("true\n"), None, None, Some("ddfb2de\n")]);
        assert_eq!(render(HIDE, &system).as_deref(), Some("⎇ (ddfb2de)"));
        assert_eq!(
            system.commands()[2..],
            [
                "jj --color=never root".to_owned(),
                format!("{GIT} rev-parse --short HEAD")
            ]
        );
    }

    #[test]
    fn treats_a_colocated_jj_repository_as_having_no_branch() {
        let workspace = TempDir::new();
        fs::create_dir(workspace.join(".jj")).unwrap();
        for (options, expected) in [("", Some("⎇ no git")), (HIDE, None)] {
            let root = Some(workspace.str());
            let system = FakeSystem::new([Some("true"), None, root, root]);
            assert_eq!(render(options, &system).as_deref(), expected);
            assert_eq!(system.commands().len(), 4);
            assert_eq!(
                system.commands()[3],
                format!("{GIT} rev-parse --show-toplevel")
            );
        }
    }

    #[test]
    fn renders_the_commit_in_a_git_repository_nested_in_a_jj_workspace() {
        let workspace = TempDir::new();
        fs::create_dir(workspace.join(".jj")).unwrap();
        let nested = workspace.join("code");
        let system = FakeSystem::new([
            Some("true"),
            None,
            Some(workspace.str()),
            nested.to_str(),
            Some("ddfb2de"),
        ]);
        assert_eq!(render(HIDE, &system).as_deref(), Some("⎇ (ddfb2de)"));
    }

    #[test]
    fn renders_or_hides_no_git() {
        for (options, expected) in [
            ("", Some("⎇ no git")),
            (r#","rawValue":true"#, Some("⎇ no git")),
            (HIDE, None),
            (r#","metadata":{"hide":"other, no-git"}"#, None),
            (r#","metadata":{"hide":"other"}"#, Some("⎇ no git")),
        ] {
            for output in [Some("false\n"), None] {
                let system = FakeSystem::new([output]);
                assert_eq!(render(options, &system).as_deref(), expected, "{options}");
            }
        }
    }

    #[test]
    fn renders_no_git_when_branch_jj_and_commit_lookups_are_empty() {
        let system = FakeSystem::new([Some("true\n"), Some(""), Some(""), Some("")]);
        assert_eq!(render("", &system).as_deref(), Some("⎇ no git"));
    }

    #[test]
    fn reports_options_that_are_not_supported() {
        for (options, expected) in [
            (r#""maxWidth":10"#, Some("maxWidth")),
            (r#""maxWidth":0"#, None),
            (r#""metadata":{"fishStyle":"true"}"#, Some("fishStyle")),
            (r#""metadata":{"fishStyle":"false"}"#, None),
            (r#""metadata":{"linkToRepo":"true"}"#, Some("linkToRepo")),
            (r#""metadata":{"linkToGitHub":"true"}"#, Some("linkToRepo")),
            (
                r#""metadata":{"linkToRepo":"false","linkToGitHub":"true"}"#,
                None,
            ),
        ] {
            let item = item(&format!(r#"{{"type":"git-branch",{options}}}"#));
            assert_eq!(GitBranch.unsupported_option(&item), expected, "{options}");
        }
    }
}
