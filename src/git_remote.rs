//! The repositories that a git repository's remotes lead to.

use std::fmt;

use url::Url;

use crate::git::Git;
use crate::{hyperlink, js};

#[derive(Debug, PartialEq, Eq)]
pub struct Remote {
    /// Whether its pages are served over plain HTTP, as git reads it.
    is_plain_http: bool,
    /// Whether git reaches it through SSH, whose config can give hosts other names.
    pub is_ssh: bool,
    pub host: String,
    /// With slashes for nested groups.
    pub owner: String,
    pub repo: String,
}

impl Remote {
    pub fn origin(git: &Git) -> Option<Self> {
        Self::named(git, "origin")
    }

    /// The remote named "upstream", or else the one the branch tracks.
    pub fn upstream(git: &Git) -> Option<Self> {
        Self::named(git, "upstream").or_else(|| Self::named(git, &tracked_remote(git)?))
    }

    fn named(git: &Git, name: &str) -> Option<Self> {
        Self::parse(&git.remote_url(name)?)
    }

    fn parse(url: &str) -> Option<Self> {
        let url = js::trim(url);
        let is_plain_http = url
            .get(..7)
            .is_some_and(|start| start.eq_ignore_ascii_case("http://"));
        let is_ssh = !url.contains("://") || url.to_ascii_lowercase().starts_with("ssh://");
        let (host, path) = split_scp_url(url).or_else(|| split_url(url))?;
        let mut names: Vec<&str> = path.split('/').filter(|name| !name.is_empty()).collect();
        let repo = names.pop()?.to_owned();
        (!names.is_empty()).then(|| Remote {
            is_plain_http,
            is_ssh,
            host,
            owner: names.join("/"),
            repo,
        })
    }

    /// Going by the name of the host.
    pub fn is_on_gitlab(&self) -> bool {
        self.host.to_lowercase().contains("gitlab")
    }

    /// The address of the repository's web page.
    pub fn web_url(&self) -> String {
        let scheme = if self.is_plain_http { "http" } else { "https" };
        format!("{scheme}://{}/{self}", self.host)
    }

    /// The page with the files of a branch or commit. GitLab redirects it to its own.
    pub fn tree_url(&self, name: &str) -> String {
        format!("{}/tree/{}", self.web_url(), hyperlink::encode_path(name))
    }
}

impl fmt::Display for Remote {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.repo)
    }
}

/// Whether origin and its counterpart are different repositories. That is the
/// remote named "upstream", or else "fork" where origin is the parent. The branch's
/// remote doesn't count, as it can be origin itself.
pub fn is_fork(git: &Git) -> bool {
    let Some(origin) = Remote::origin(git) else {
        return false;
    };
    Remote::named(git, "upstream")
        .or_else(|| Remote::named(git, "fork"))
        .is_some_and(|other| (origin.owner, origin.repo) != (other.owner, other.repo))
}

/// The name of the remote that the branch's upstream is in.
fn tracked_remote(git: &Git) -> Option<String> {
    // The full ref, since --abbrev-ref turns it into "remotes/<remote>/<name>"
    // when a branch or tag is named "<remote>/<name>"
    let upstream = git.run("rev-parse --symbolic-full-name @{upstream}")?;
    let upstream = upstream.strip_prefix("refs/remotes/")?;
    let remotes = git.run("remote")?;
    // Names can have slashes, so one can start with another
    let is_in = |remote: &&str| {
        let rest = upstream.strip_prefix(remote);
        !remote.is_empty() && rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    let remote = remotes
        .split('\n')
        .filter(is_in)
        .max_by_key(|remote| remote.len());
    remote.map(str::to_owned)
}

/// Splits `git@host:owner/repo.git` into the host and the path without `.git`.
fn split_scp_url(url: &str) -> Option<(String, String)> {
    if url.contains("://") {
        return None;
    }
    let split = |text: &str, start: usize| {
        let colon = start + text[start..].find(':').filter(|&length| length > 0)?;
        Some((start, colon))
    };
    // What precedes an @ is the user, unless no host follows it
    let after_user = url.find('@').filter(|&at| at > 0).map(|at| at + 1);
    let (start, colon) = after_user
        .and_then(|start| split(url, start))
        .or_else(|| split(url, 0))?;
    let path = &url[colon + 1..];
    if path.is_empty() || path.contains(js::is_line_terminator) {
        return None;
    }
    let path = [".git/", ".git", "/"]
        .iter()
        .find_map(|end| path.strip_suffix(end).filter(|path| !path.is_empty()))
        .unwrap_or(path);
    Some((url[start..colon].to_owned(), path.to_owned()))
}

/// Splits `https://host/owner/repo.git` into the host and the path without `.git`.
fn split_url(url: &str) -> Option<(String, String)> {
    let url = Url::parse(url).ok()?;
    let host = url.host_str().unwrap_or_default();
    let host = match (url.scheme(), url.port()) {
        ("http" | "https", Some(port)) => format!("{host}:{port}"),
        // The port of another protocol isn't the web page's
        ("http" | "https" | "ssh" | "git", _) => host.to_owned(),
        _ => return None,
    };
    let path = url.path().trim_end_matches('/');
    Some((host, path.strip_suffix(".git").unwrap_or(path).to_owned()))
}

/// Ported from src/utils/__tests__/git-remote.test.ts. More URLs are compared with
/// the original in tests/parity.rs, from tests/fixtures/remote-urls.txt.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::FakeSystem;

    fn parts(url: &str) -> Option<[String; 3]> {
        let remote = Remote::parse(url)?;
        Some([remote.host, remote.owner, remote.repo])
    }

    #[test]
    fn parses_urls() {
        for (url, host, owner, repo) in [
            (
                "git@github.com:owner/repo.git",
                "github.com",
                "owner",
                "repo",
            ),
            ("git@github.com:owner/repo", "github.com", "owner", "repo"),
            ("git@github.com:owner/repo/", "github.com", "owner", "repo"),
            ("git@git.lab:a/b/c.git", "git.lab", "a/b", "c"),
            ("a:b@c/d", "a", "b@c", "d"),
            ("a@:b/c", "a@", "b", "c"),
            (
                "https://github.com/owner/repo.git",
                "github.com",
                "owner",
                "repo",
            ),
            (
                "http://github.com/owner/repo",
                "github.com",
                "owner",
                "repo",
            ),
            ("https://git.lab/a/b/c.git", "git.lab", "a/b", "c"),
            ("https://git.lab:8443/a/b.git", "git.lab:8443", "a", "b"),
            ("ssh://git@git.lab:2222/a/b.git", "git.lab", "a", "b"),
            (
                "git://github.com/owner/repo.git",
                "github.com",
                "owner",
                "repo",
            ),
            (
                "https://github.com//owner//repo.git//",
                "github.com",
                "owner",
                "repo",
            ),
            (
                "  https://github.com/owner/repo.git  ",
                "github.com",
                "owner",
                "repo",
            ),
        ] {
            let expected = [host, owner, repo].map(str::to_owned);
            assert_eq!(parts(url), Some(expected), "{url:?}");
        }
    }

    #[test]
    fn rejects_what_names_no_owner_and_repository() {
        for url in [
            "",
            "   ",
            "not-a-url",
            "https://github.com/owner",
            "https://github.com/owner/.git",
            "ftp://github.com/owner/repo.git",
            "git@host:repo",
            "git@host:",
            "git@host:a/b\nc",
        ] {
            assert_eq!(parts(url), None, "{url:?}");
        }
    }

    #[test]
    fn builds_web_urls() {
        for (url, expected) in [
            (
                "git@github.com:owner/repo.git",
                "https://github.com/owner/repo",
            ),
            ("git@git.lab:a/b/c.git", "https://git.lab/a/b/c"),
            (
                "HTTP://git.lan:3000/team/app.git",
                "http://git.lan:3000/team/app",
            ),
        ] {
            assert_eq!(Remote::parse(url).unwrap().web_url(), expected);
        }
    }

    /// The upstream, and the arguments of the commands that found it.
    fn upstream(outputs: &[Option<&str>]) -> (Option<String>, Vec<String>) {
        let system = FakeSystem::new(outputs.iter().copied());
        let remote = Remote::upstream(&Git::new(&system, None, 5.0));
        let commands = system.commands();
        let arguments = commands
            .iter()
            .map(|command| command.rsplit_once("=false ").unwrap().1.to_owned());
        (remote.map(|remote| remote.to_string()), arguments.collect())
    }

    #[test]
    fn prefers_the_remote_named_upstream() {
        let (remote, commands) = upstream(&[Some("https://github.com/them/repo.git\n")]);
        assert_eq!(remote.as_deref(), Some("them/repo"));
        assert_eq!(commands, ["remote get-url -- upstream"]);
    }

    #[test]
    fn falls_back_to_the_remote_the_branch_tracks() {
        let (remote, commands) = upstream(&[
            None,
            Some("refs/remotes/team/upstream/feature/worktree\n"),
            Some("origin\nteam\n\nteam/upstream\nteam/up\n"),
            Some("https://github.com/team/repo.git\n"),
        ]);
        assert_eq!(remote.as_deref(), Some("team/repo"));
        assert_eq!(
            commands[1..],
            [
                "rev-parse --symbolic-full-name @{upstream}",
                "remote",
                "remote get-url -- team/upstream"
            ]
        );
        for outputs in [
            &[None, None][..],
            &[None, Some("refs/heads/main\n")],
            &[None, Some("refs/remotes/me/main\n"), Some("origin\n")],
            &[None, Some("refs/remotes/me/main\n"), None],
        ] {
            assert_eq!(upstream(outputs).0, None);
        }
    }

    #[test]
    fn detects_forks() {
        const MINE: Option<&str> = Some("https://github.com/me/repo.git\n");
        const THEIRS: Option<&str> = Some("https://github.com/them/repo.git\n");
        const RENAMED: Option<&str> = Some("https://github.com/me/renamed.git\n");
        for (outputs, expected) in [
            (&[MINE, THEIRS][..], true),
            (&[MINE, RENAMED], true),
            (&[THEIRS, None, MINE], true),
            (&[MINE, None, MINE], false),
            (&[MINE, None, None], false),
            (&[MINE, MINE], false),
            (&[None], false),
        ] {
            let system = FakeSystem::new(outputs.iter().copied());
            assert_eq!(is_fork(&Git::new(&system, None, 5.0)), expected);
        }
    }
}
