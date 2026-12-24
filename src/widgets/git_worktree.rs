use super::{Widget, is_flag_enabled, is_hidden, shorten_ref, symbol_prefix};
use crate::context::Context;
use crate::js;
use crate::settings::WidgetItem;

pub struct GitWorktree;

impl Widget for GitWorktree {
    fn default_color(&self) -> &'static str {
        "blue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let prefix = symbol_prefix(item, "𖠰");
        let Some(mut name) = current_worktree(context) else {
            return (!is_hidden(item, "no-git")).then(|| format!("{prefix}no git"));
        };
        if is_flag_enabled(item, "fishStyle") {
            name = shorten_ref(&name);
        }
        Some(if item.raw_value {
            name
        } else {
            format!("{prefix}{name}")
        })
    }
}

/// The name of the linked worktree, or `main` in the main one.
fn current_worktree(context: &Context) -> Option<String> {
    if !context.git.is_inside_work_tree() {
        return None;
    }
    let output = context.git.run("rev-parse --git-dir --git-common-dir")?;
    let mut lines = output
        .split('\n')
        .map(|line| js::trim(line).replace('\\', "/"));
    let git_dir = lines.next().filter(|line| !line.is_empty())?;
    // A linked worktree's own directory is in the one all worktrees share
    let linked = lines
        .next()
        .filter(|line| !line.is_empty())
        .and_then(|common_dir| git_dir.strip_prefix(&format!("{common_dir}/worktrees/")));
    match linked {
        Some("") => None,
        Some(name) => Some(name.to_owned()),
        None => Some("main".to_owned()),
    }
}

/// Ported from src/widgets/__tests__/GitWorktree.test.ts, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(options: &str, system: &FakeSystem) -> Option<String> {
        let item = format!(r#"{{"type":"git-worktree"{options}}}"#);
        let item = serde_json::from_str(&item).unwrap();
        render_widget(&GitWorktree, &item, "{}", system)
    }

    #[test]
    fn renders_the_name_of_the_worktree() {
        for (output, expected) in [
            ("/p/.git/worktrees/some\n/p/.git\n", "𖠰 some"),
            ("/p/.git/worktrees/dir/some\n/p/.git\n", "𖠰 dir/some"),
            ("/p/worktrees/some\n/p\n", "𖠰 some"),
            ("C:\\r\\.git\\worktrees\\some\nC:\\r\\.git\n", "𖠰 some"),
            ("C:\\r\\worktrees\\some\r\nC:\\r\r\n", "𖠰 some"),
            (".git\n.git\n", "𖠰 main"),
            ("/repo/.git\n../../.git\n", "𖠰 main"),
            ("/s/.git/modules/sub\n/s/.git/modules/sub\n", "𖠰 main"),
            (
                "/worktrees/s/.git/modules/sub\n/worktrees/s/.git/modules/sub\n",
                "𖠰 main",
            ),
            ("/repo.git\n/repo.git\n", "𖠰 main"),
            ("/worktrees/x\n", "𖠰 main"),
            ("/p/worktrees/\n/p\n", "𖠰 no git"),
            ("", "𖠰 no git"),
        ] {
            let system = FakeSystem::new([Some("true\n"), Some(output)]);
            assert_eq!(render("", &system).as_deref(), Some(expected), "{output}");
            assert!(system.commands()[1].ends_with(" rev-parse --git-dir --git-common-dir"));
        }
    }

    #[test]
    fn follows_the_options() {
        const HIDE: &str = r#","metadata":{"hide":"no-git"}"#;
        const RAW: &str = r#","rawValue":true"#;
        for (options, in_git, expected) in [
            (RAW, true, Some("main")),
            (r#","character":"W""#, true, Some("W main")),
            (HIDE, true, Some("𖠰 main")),
            ("", false, Some("𖠰 no git")),
            (RAW, false, Some("𖠰 no git")),
            (HIDE, false, None),
        ] {
            let system = if in_git {
                FakeSystem::new([Some("true"), Some(".git\n.git")])
            } else {
                FakeSystem::new([Some("false"), None])
            };
            assert_eq!(render(options, &system).as_deref(), expected, "{options}");
        }
    }

    #[test]
    fn shortens_the_name() {
        const FISH: &str = r#","metadata":{"fishStyle":"true"}"#;
        for (directories, expected) in [
            (".git\n/some/path\n", "𖠰 m"),
            ("/p/.git/worktrees/dir/👩‍💻tree\n/p/.git\n", "𖠰 d/👩‍💻tree"),
            ("/p/.git/worktrees/👩‍💻tree\n/p/.git\n", "𖠰 👩‍💻"),
        ] {
            let system = FakeSystem::new([Some("true"), Some(directories)]);
            assert_eq!(render(FISH, &system).as_deref(), Some(expected));
        }
        let system = FakeSystem::new([Some("false")]);
        assert_eq!(render(FISH, &system).as_deref(), Some("𖠰 no git"));
    }
}
