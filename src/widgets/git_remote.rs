//! The widgets that show the repositories of the origin and upstream remotes.

use super::{Widget, is_flag_enabled, is_hidden};
use crate::context::Context;
use crate::git_remote::{self, Remote};
use crate::hyperlink;
use crate::settings::WidgetItem;

pub struct GitRemote {
    source: Source,
    part: Part,
}

enum Source {
    Origin,
    Upstream,
}

enum Part {
    Owner,
    Repo,
    OwnerRepo,
}

pub static ORIGIN_OWNER: GitRemote = GitRemote::new(Source::Origin, Part::Owner);
pub static ORIGIN_REPO: GitRemote = GitRemote::new(Source::Origin, Part::Repo);
pub static ORIGIN_OWNER_REPO: GitRemote = GitRemote::new(Source::Origin, Part::OwnerRepo);
pub static UPSTREAM_OWNER: GitRemote = GitRemote::new(Source::Upstream, Part::Owner);
pub static UPSTREAM_REPO: GitRemote = GitRemote::new(Source::Upstream, Part::Repo);
pub static UPSTREAM_OWNER_REPO: GitRemote = GitRemote::new(Source::Upstream, Part::OwnerRepo);

impl GitRemote {
    const fn new(source: Source, part: Part) -> Self {
        GitRemote { source, part }
    }
}

impl Widget for GitRemote {
    fn default_color(&self) -> &'static str {
        match self.source {
            Source::Origin => "cyan",
            Source::Upstream => "magenta",
        }
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let (remote, missing, state) = match self.source {
            Source::Origin => (Remote::origin(&context.git), "no remote", "no-remote"),
            Source::Upstream => (Remote::upstream(&context.git), "no upstream", "no-upstream"),
        };
        let Some(remote) = remote else {
            return (!is_hidden(item, state)).then(|| missing.to_owned());
        };
        let is_owner_enough = || {
            matches!(self.source, Source::Origin)
                && is_flag_enabled(item, "ownerOnlyWhenFork")
                && git_remote::is_fork(&context.git)
        };
        let text = match self.part {
            Part::Owner => remote.owner.clone(),
            Part::Repo => remote.repo.clone(),
            Part::OwnerRepo if is_owner_enough() => remote.owner.clone(),
            Part::OwnerRepo => remote.to_string(),
        };
        Some(if is_flag_enabled(item, "linkToRepo") {
            hyperlink::render(&remote.web_url(), &text)
        } else {
            text
        })
    }
}

/// Shows a symbol when the repository is a fork.
pub struct GitIsFork;

impl Widget for GitIsFork {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let text = match (git_remote::is_fork(&context.git), item.raw_value) {
            (true, true) => "true",
            (true, false) => item.character.as_deref().unwrap_or("⑂"),
            (false, _) if is_hidden(item, "not-fork") => return None,
            (false, true) => "false",
            (false, false) => "isFork: false",
        };
        Some(text.to_owned())
    }
}

/// Ported from GitRemoteWidgets.test.ts and GitIsFork.test.ts in
/// src/widgets/__tests__, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    const MINE: Option<&str> = Some("https://github.com/me/proj.git\n");
    const THEIRS: Option<&str> = Some("git@github.com:them/proj.git\n");

    fn render(widget: &dyn Widget, options: &str, outputs: &[Option<&str>]) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"x"{options}}}"#)).unwrap();
        render_widget(
            widget,
            &item,
            "{}",
            &FakeSystem::new(outputs.iter().copied()),
        )
    }

    #[test]
    fn shows_a_part_of_the_remote_and_links_to_it() {
        for (widget, url, text, link) in [
            (&ORIGIN_OWNER, MINE, "me", "me/proj"),
            (&ORIGIN_REPO, MINE, "proj", "me/proj"),
            (&ORIGIN_OWNER_REPO, MINE, "me/proj", "me/proj"),
            (&UPSTREAM_OWNER, THEIRS, "them", "them/proj"),
            (&UPSTREAM_REPO, THEIRS, "proj", "them/proj"),
            (&UPSTREAM_OWNER_REPO, THEIRS, "them/proj", "them/proj"),
        ] {
            assert_eq!(render(widget, "", &[url]).as_deref(), Some(text));
            let options = r#","metadata":{"linkToRepo":"true"}"#;
            let expected = format!("\x1b]8;;https://github.com/{link}\x1b\\{text}\x1b]8;;\x1b\\");
            assert_eq!(render(widget, options, &[url]), Some(expected));
        }
    }

    #[test]
    fn shows_or_hides_a_missing_remote() {
        for widget in [&ORIGIN_OWNER, &ORIGIN_REPO, &ORIGIN_OWNER_REPO] {
            assert_eq!(render(widget, "", &[None]).as_deref(), Some("no remote"));
            let hide = r#","metadata":{"hide":"no-remote"}"#;
            assert_eq!(render(widget, hide, &[None]), None);
        }
        for widget in [&UPSTREAM_OWNER, &UPSTREAM_REPO, &UPSTREAM_OWNER_REPO] {
            let outputs = [None, None];
            assert_eq!(render(widget, "", &outputs).as_deref(), Some("no upstream"));
            let hide = r#","metadata":{"hide":"no-upstream"}"#;
            assert_eq!(render(widget, hide, &outputs), None);
        }
    }

    #[test]
    fn shows_only_the_owner_of_a_fork_when_asked() {
        let options = r#","metadata":{"ownerOnlyWhenFork":"true"}"#;
        let shown = render(&ORIGIN_OWNER_REPO, options, &[MINE, THEIRS]);
        assert_eq!(shown.as_deref(), Some("me"));
        let shown = render(&ORIGIN_OWNER_REPO, options, &[MINE, None, None]);
        assert_eq!(shown.as_deref(), Some("me/proj"));
    }

    #[test]
    fn shows_whether_the_repository_is_a_fork() {
        for (options, fork, no_fork) in [
            ("", Some("⑂"), Some("isFork: false")),
            (r#","rawValue":true"#, Some("true"), Some("false")),
            (r#","character":"Ψ""#, Some("Ψ"), Some("isFork: false")),
            (r#","metadata":{"hide":"not-fork"}"#, Some("⑂"), None),
        ] {
            let shown = render(&GitIsFork, options, &[MINE, THEIRS]);
            assert_eq!(shown.as_deref(), fork);
            let shown = render(&GitIsFork, options, &[MINE, MINE]);
            assert_eq!(shown.as_deref(), no_fork);
        }
    }
}
