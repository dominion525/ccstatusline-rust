use std::path::Path;

use super::{Widget, apply_max_width, is_flag_enabled, is_hidden, symbol_prefix};
use crate::context::Context;
use crate::git_remote::Remote;
use crate::settings::WidgetItem;
use crate::{hyperlink, width};

pub struct GitBranch;

impl Widget for GitBranch {
    fn default_color(&self) -> &'static str {
        "magenta"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let prefix = symbol_prefix(item, "⎇");
        let Some(head) = current_head(context) else {
            return (!is_hidden(item, "no-git")).then(|| format!("{prefix}no git"));
        };
        let name = match &head {
            Head::Branch(name) if is_flag_enabled(item, "fishStyle") => shorten(name),
            Head::Branch(name) => name.clone(),
            Head::Detached(sha) => format!("({sha})"),
        };
        let prefix = if item.raw_value { "" } else { &prefix };
        let text = apply_max_width(item, &format!("{prefix}{name}"));
        let remote = is_link(item)
            .then(|| Remote::origin(&context.git))
            .flatten();
        Some(match remote {
            Some(remote) => {
                let (Head::Branch(name) | Head::Detached(name)) = &head;
                hyperlink::render(&remote.tree_url(name), &text)
            }
            None => text,
        })
    }
}

fn is_link(item: &WidgetItem) -> bool {
    is_flag_enabled(item, "linkToRepo")
        // The option's older name
        || (!item.metadata.contains_key("linkToRepo") && is_flag_enabled(item, "linkToGitHub"))
}

/// Shortens all names but the last to a letter, as the fish shell does with
/// directories, and a branch without slashes too.
fn shorten(branch: &str) -> String {
    let first = |name| width::split_grapheme(name).0;
    let Some((start, last)) = branch.rsplit_once('/') else {
        return first(branch).to_owned();
    };
    let start: Vec<_> = start.split('/').map(first).collect();
    format!("{}/{last}", start.join("/"))
}

enum Head {
    Branch(String),
    /// Its commit.
    Detached(String),
}

fn current_head(context: &Context) -> Option<Head> {
    if !context.git.is_inside_work_tree() {
        return None;
    }
    if let Some(name) = context.git.current_branch() {
        return Some(Head::Branch(name));
    }
    // jj keeps git's HEAD detached in a colocated repository, on a commit the
    // user never checked out
    if is_colocated_jj_repository(context) {
        return None;
    }
    context.git.short_sha().map(Head::Detached)
}

/// Whether the work tree itself holds the .jj. `jj root` alone also succeeds in
/// a plain git repository anywhere under a jj workspace.
fn is_colocated_jj_repository(context: &Context) -> bool {
    context.jj.root().is_some()
        && context
            .git
            .run("rev-parse --show-toplevel")
            .is_some_and(|top_level| Path::new(&top_level).join(".jj").is_dir())
}

/// Ported from src/widgets/__tests__/GitBranch.test.ts, except the TUI.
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

    fn render_branch(options: &str, branch: &str, remote: &str) -> String {
        let outputs = [Some("true"), Some(branch), Some(remote)];
        render(options, &FakeSystem::new(outputs)).unwrap()
    }

    fn link(url: &str, text: &str) -> String {
        format!("\x1b]8;;{url}\x1b\\{text}\x1b]8;;\x1b\\")
    }

    #[test]
    fn links_to_the_branch_of_the_origin() {
        const LINK: &str = r#","metadata":{"linkToRepo":"true"}"#;
        for (remote, branch, url) in [
            (
                "ssh://git@github.com/owner/repo.git",
                "feature/issue#1",
                "https://github.com/owner/repo/tree/feature/issue%231",
            ),
            (
                "git@gitlab.com:owner/repo.git",
                "日本",
                "https://gitlab.com/owner/repo/tree/%E6%97%A5%E6%9C%AC",
            ),
            (
                "http://git.example.lan:3000/team/app.git",
                "main",
                "http://git.example.lan:3000/team/app/tree/main",
            ),
        ] {
            assert_eq!(
                render_branch(LINK, &format!("refs/heads/{branch}"), remote),
                link(url, &format!("⎇ {branch}"))
            );
        }
        assert_eq!(
            render_branch(LINK, "refs/heads/main", "not-a-url"),
            "⎇ main"
        );
    }

    #[test]
    fn links_to_the_commit_of_a_detached_head() {
        let remote = Some("git@github.com:owner/repo.git");
        let system = FakeSystem::new([Some("true"), None, None, Some("ddfb2de"), remote]);
        let options = r#","rawValue":true,"metadata":{"linkToRepo":"true","fishStyle":"true"}"#;
        assert_eq!(
            render(options, &system).unwrap(),
            link("https://github.com/owner/repo/tree/ddfb2de", "(ddfb2de)")
        );
    }

    #[test]
    fn reads_the_older_name_of_the_link_option() {
        let remote = "git@github.com:owner/repo.git";
        for (metadata, expected) in [
            (
                r#"{"linkToGitHub":"true"}"#,
                link("https://github.com/owner/repo/tree/main", "⎇ main"),
            ),
            (
                r#"{"linkToRepo":"false","linkToGitHub":"true"}"#,
                "⎇ main".into(),
            ),
        ] {
            let options = format!(r#","metadata":{metadata}"#);
            assert_eq!(render_branch(&options, "refs/heads/main", remote), expected);
        }
    }

    #[test]
    fn limits_the_width_of_the_text_but_not_of_the_link() {
        let (branch, remote) = ("refs/heads/feature/worktree", "git@github.com:o/r.git");
        for (options, expected) in [
            (r#","maxWidth":10"#, "⎇ featu..."),
            (r#","maxWidth":10,"rawValue":true"#, "feature..."),
            (r#","maxWidth":100,"rawValue":true"#, "feature/worktree"),
            (r#","maxWidth":0"#, "⎇ feature/worktree"),
        ] {
            assert_eq!(render_branch(options, branch, remote), expected);
        }
        let options = r#","maxWidth":10,"rawValue":true,"metadata":{"linkToRepo":"true"}"#;
        assert_eq!(
            render_branch(options, branch, remote),
            link("https://github.com/o/r/tree/feature/worktree", "feature...")
        );
    }

    #[test]
    fn shortens_names_as_fish_does() {
        for (branch, expected) in [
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
            assert_eq!(shorten(branch), expected);
        }
    }
}
