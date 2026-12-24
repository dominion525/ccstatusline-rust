//! The pull request, or merge request on GitLab, of the branch that is checked
//! out.
//!
//! Asking for it takes the command line tools of GitHub and GitLab, `gh` and
//! `glab`, seconds. So a render only shows what is in the cache file, one that the
//! original uses too, and starts this program again to bring that up to date.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde_json::Value;

use crate::cache_file::{self, with_suffix};
use crate::context::Context;
use crate::git::{Git, hardening};
use crate::git_remote::Remote;
use crate::js;
use crate::json;
use crate::node;
use crate::settings::default_git_cache_ttl_seconds;
use crate::system::{COMMAND_TIMEOUT, Invocation, System};

/// The argument that starts a refresh. Then come the directory, what to ask for
/// and the lock to remove.
pub const REFRESH_FLAG: &str = "--internal-refresh-git-review-cache";

/// How long an answer is current.
const MAX_AGE_MS: f64 = 30_000.0;

/// A lock this old is of a refresh that ended before it could remove it.
const STALE_LOCK_MS: f64 = 30_000.0;

const FIELDS: &str = "url,number,title,state,reviewDecision";

#[derive(Debug, PartialEq)]
pub struct Review {
    pub number: f64,
    pub url: String,
    pub title: String,
    pub state: String,
    pub review_decision: String,
    /// `None` in files of older versions.
    forge: Option<Forge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Forge {
    GitHub,
    GitLab,
}

impl Forge {
    fn by_host(host: &str) -> Option<Self> {
        if host.contains("github") {
            Some(Forge::GitHub)
        } else if host.contains("gitlab") {
            Some(Forge::GitLab)
        } else {
            None
        }
    }

    /// Whether the host is the forge's own, or the one that the user set for its tool.
    /// Any repository can name a host that only looks like it.
    fn is_trusted(self, host: &str, system: &dyn System) -> bool {
        let (own, variables): (&[&str], &[&str]) = match self {
            Forge::GitHub => (&["github.com", "ssh.github.com"], &["GH_HOST"]),
            Forge::GitLab => (
                &["gitlab.com", "altssh.gitlab.com"],
                &["GITLAB_HOST", "GITLAB_URI", "GL_HOST"],
            ),
        };
        let is_set = |variable: &&str| {
            system.env(variable).is_some_and(|url| {
                let set = url.split_once("://").map_or(url.as_str(), |(_, rest)| rest);
                set.trim_end_matches('/').eq_ignore_ascii_case(host)
            })
        };
        own.contains(&host) || variables.iter().any(is_set)
    }

    /// The variables with tokens that the tool sends to whatever host it is given.
    fn token_variables(self) -> &'static [&'static str] {
        match self {
            Forge::GitHub => &["GH_ENTERPRISE_TOKEN", "GITHUB_ENTERPRISE_TOKEN"],
            Forge::GitLab => &["GITLAB_TOKEN", "GITLAB_ACCESS_TOKEN", "OAUTH_TOKEN"],
        }
    }

    /// The forge's command line tool.
    fn tool(self) -> &'static str {
        match self {
            Forge::GitHub => "gh",
            Forge::GitLab => "glab",
        }
    }
}

impl Review {
    pub fn parse(value: &Value) -> Option<Self> {
        // Named after the forge's tool
        let provider = value.get("provider").and_then(Value::as_str);
        let forge = [Forge::GitHub, Forge::GitLab]
            .into_iter()
            .find(|forge| provider == Some(forge.tool()));
        Self::parse_as(value, "number", "url", forge)
    }

    /// What the forge's tool prints, or a cache file.
    fn parse_as(answer: &Value, number: &str, url: &str, forge: Option<Forge>) -> Option<Self> {
        let text = |key| answer.get(key).and_then(Value::as_str);
        let owned = |key| text(key).unwrap_or_default().to_owned();
        Some(Review {
            number: answer.get(number)?.as_f64()?,
            url: text(url)?.to_owned(),
            title: owned("title"),
            state: owned("state"),
            review_decision: owned("reviewDecision"),
            forge,
        })
    }

    /// Whether it is a merge request.
    pub fn is_on_gitlab(&self) -> bool {
        self.forge.map_or_else(
            || {
                let url = self.url.to_lowercase();
                url.contains("/-/merge_requests/") || url.contains("gitlab")
            },
            |forge| forge == Forge::GitLab,
        )
    }
}

/// What a cache file says.
struct Answer {
    /// `None` when there is no review.
    review: Option<Review>,
    is_current: bool,
}

/// The answer as JSON, with its members in the original's order.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredAnswer<'a> {
    version: u8,
    data: Option<StoredReview<'a>>,
    checks_queried: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredReview<'a> {
    number: Value,
    url: &'a str,
    title: &'a str,
    state: &'a str,
    review_decision: &'a str,
    provider: Option<&'a str>,
}

/// What an earlier lookup found. `None` when it found nothing, or without one.
/// Starts the next lookup if it is time for that.
pub fn find(context: &Context) -> Option<Review> {
    let current = std::env::current_dir();
    let cwd = match context.cwd {
        Some(cwd) => cwd.to_owned(),
        None => current.ok()?.to_string_lossy().into_owned(),
    };
    let system = context.system;
    let branch = context.git.current_branch();
    let path = cache_path(system, &cwd, &context.git, branch.as_deref())?;
    let answer = read(&path, system.now_ms());
    if !answer.as_ref().is_some_and(|answer| answer.is_current) {
        start_refresh(system, &cwd, &path);
    }
    answer?.review
}

/// The file depends on the branch, or on the commit when none is checked out.
fn cache_path(system: &dyn System, cwd: &str, git: &Git, branch: Option<&str>) -> Option<PathBuf> {
    let checked_out = (branch.map(|branch| format!("branch:{branch}")))
        .or_else(|| git.short_sha().map(|sha| format!("head:{sha}")))
        .unwrap_or_else(|| "unknown".to_owned());
    let hash = node::sha256_hex(&format!("{cwd}\0{checked_out}"), 16);
    let directory = system.cache_dir()?.join("git-review");
    Some(directory.join(format!("git-review-{hash}.json")))
}

fn lock_path(cache_path: &Path) -> PathBuf {
    with_suffix(cache_path, ".lock")
}

/// `None` when the file is missing or malformed.
fn read(path: &Path, now_ms: f64) -> Option<Answer> {
    let age_ms = now_ms - node::mtime_ms(path)?;
    let content = node::read_text(path)?;
    Some(Answer {
        review: parse_cache(js::trim(&content))?,
        is_current: age_ms <= MAX_AGE_MS,
    })
}

/// `None` when the file is malformed, `Some(None)` when it says that there is no
/// review.
fn parse_cache(content: &str) -> Option<Option<Review>> {
    // Up to version 2.2.24, an empty file said so
    if content.is_empty() {
        return Some(None);
    }
    let cache = json::parse(content).ok()?;
    let is_current = cache["version"].as_f64() == Some(1.0) && cache["checksQueried"].is_boolean();
    if is_current && let Some(data) = cache.get("data") {
        if data.is_null() {
            return Some(None);
        }
        if let Some(review) = Review::parse(data) {
            return Some(Some(review));
        }
    }
    // Then, the review was the whole file
    Review::parse(&cache).map(Some)
}

fn write(path: &Path, review: Option<&Review>, now_ms: f64) {
    let data = review.map(|review| StoredReview {
        number: json::number(review.number),
        url: &review.url,
        title: &review.title,
        state: &review.state,
        review_decision: &review.review_decision,
        provider: review.forge.map(Forge::tool),
    });
    let answer = StoredAnswer {
        version: 1,
        // Without a review, there are no checks either
        checks_queried: data.is_none(),
        data,
    };
    let directory = path.parent().map_or(Ok(()), fs::create_dir_all);
    if directory.is_ok()
        && let Ok(content) = serde_json::to_string(&answer)
    {
        cache_file::replace(path, &content, now_ms);
    }
}

/// Starts this program to look the review up, unless it already does.
fn start_refresh(system: &dyn System, cwd: &str, cache_path: &Path) {
    let lock = lock_path(cache_path);
    if !take_lock(&lock, system.now_ms()) {
        return;
    }
    let args = [REFRESH_FLAG, cwd, "metadata", &lock.to_string_lossy()];
    if !system.start_self(&args) {
        let _ = fs::remove_file(lock);
    }
}

fn take_lock(lock: &Path, now_ms: f64) -> bool {
    let directory = lock.parent().map_or(Ok(()), fs::create_dir_all);
    let create = || fs::File::create_new(lock);
    match directory.and_then(|()| create()) {
        Ok(_) => true,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            node::mtime_ms(lock).is_some_and(|ms| now_ms - ms > STALE_LOCK_MS)
                && fs::remove_file(lock).and_then(|()| create()).is_ok()
        }
        Err(_) => false,
    }
}

/// Looks the review up for later renders. The arguments are those after the flag.
pub fn refresh(args: &[String], system: &dyn System) {
    let [cwd, wanted, lock, ..] = args else {
        return;
    };
    if cwd.is_empty() || lock.is_empty() || !["metadata", "checks"].contains(&wanted.as_str()) {
        return;
    }
    let git = Git::new(system, Some(cwd), default_git_cache_ttl_seconds());
    let branch = git.current_branch();
    let Some(path) = cache_path(system, cwd, &git, branch.as_deref()) else {
        return;
    };
    let known = read(&path, system.now_ms());
    if !known.as_ref().is_some_and(|answer| answer.is_current) {
        let review = Lookup::new(system, cwd, &git, branch).find();
        // Not being able to ask is no reason to forget a review
        let has_review = known.is_some_and(|answer| answer.review.is_some());
        if review.is_some() || !has_review {
            write(&path, review.as_ref(), system.now_ms());
        }
    }
    // Nothing but this lookup's lock, whatever the argument says
    if Path::new(lock) == lock_path(&path) {
        let _ = fs::remove_file(lock);
    }
}

struct Lookup<'a> {
    system: &'a dyn System,
    cwd: &'a str,
    branch: Option<String>,
    /// The host of origin, without a name that only the user's SSH config knows.
    host: Option<String>,
    /// The address of origin's web page.
    repository: Option<String>,
    /// When the tools must be done.
    deadline_ms: f64,
}

impl<'a> Lookup<'a> {
    fn new(system: &'a dyn System, cwd: &'a str, git: &Git, branch: Option<String>) -> Self {
        let origin = Remote::origin(git);
        let host = origin.as_ref().map(|origin| web_host(system, origin));
        let repository = (host.as_ref().zip(origin.as_ref()))
            .map(|(host, origin)| format!("https://{host}/{origin}"));
        Lookup {
            system,
            cwd,
            branch,
            host,
            repository,
            deadline_ms: system.now_ms() + COMMAND_TIMEOUT.as_millis() as f64,
        }
    }

    fn find(&self) -> Option<Review> {
        let mut forges = self.forges().into_iter();
        forges.find_map(|forge| {
            self.run_until_deadline(forge, &["--version"], &[])?;
            // The tool's own idea of the repository first. For a fork, that can be
            // the parent, which may not have the review
            self.ask(forge, None).or_else(|| {
                let repository = self.repository.as_deref()?;
                self.ask(forge, Some((repository, self.branch.as_deref()?)))
            })
        })
    }

    /// Where the review can be. When the host's name doesn't tell, what the user is
    /// logged in to does.
    fn forges(&self) -> Vec<Forge> {
        let Some(host) = &self.host else {
            return vec![Forge::GitHub, Forge::GitLab];
        };
        if let Some(forge) = Forge::by_host(host) {
            return vec![forge];
        }
        let is_logged_in = |forge: &Forge| {
            let args = ["auth", "status", "--hostname", host];
            let invocation = Invocation {
                removed_env: self.withheld_env(*forge),
                ..Invocation::new(forge.tool(), &args)
            };
            self.system.run_bytes(&invocation).is_ok()
        };
        let mut forges = vec![Forge::GitLab, Forge::GitHub];
        forges.retain(is_logged_in);
        forges
    }

    /// Asks for the review of the current branch, or of a repository's branch.
    fn ask(&self, forge: Forge, target: Option<(&str, &str)>) -> Option<Review> {
        let mut args = match forge {
            Forge::GitHub => vec!["pr", "view"],
            Forge::GitLab => vec!["mr", "view", "--output", "json"],
        };
        if let Some((repository, _)) = target {
            args.extend(["--repo", repository]);
        }
        if forge == Forge::GitHub {
            args.extend(["--json", FIELDS]);
        }
        if let Some((_, branch)) = target {
            // Its name can look like an option
            args.extend(["--", branch]);
        }
        // They run git in the repository
        let env = hardening::env(self.system.env("GIT_CONFIG_COUNT").as_deref());
        let env: Vec<_> = (env.iter())
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        let output = self.run_until_deadline(forge, &args, &env)?;
        let answer = json::parse(js::trim(&output)).ok()?;
        match forge {
            Forge::GitHub => Review::parse_as(&answer, "number", "url", Some(forge)),
            Forge::GitLab => {
                Review::parse_as(&answer, "iid", "web_url", Some(forge)).map(|review| Review {
                    state: gitlab_state(&review.state),
                    review_decision: String::new(),
                    ..review
                })
            }
        }
    }

    /// The tokens that are not for the host of origin. Those that the user logged in
    /// to it with are stored under its name, and stay in use.
    fn withheld_env(&self, forge: Forge) -> &'static [&'static str] {
        let host = self.host.as_deref();
        match host.is_some_and(|host| forge.is_trusted(host, self.system)) {
            true => &[],
            false => forge.token_variables(),
        }
    }

    fn run_until_deadline(
        &self,
        forge: Forge,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> Option<String> {
        let left_ms = self.deadline_ms - self.system.now_ms();
        if left_ms <= 0.0 {
            return None;
        }
        let invocation = Invocation {
            env,
            removed_env: self.withheld_env(forge),
            cwd: Some(self.cwd),
            timeout: Duration::from_millis(left_ms as u64).min(COMMAND_TIMEOUT),
            ..Invocation::new(forge.tool(), args)
        };
        self.system.run(&invocation).ok()
    }
}

/// The host of the web page, in lower case.
fn web_host(system: &dyn System, remote: &Remote) -> String {
    let host = remote.host.to_lowercase();
    if !remote.is_ssh || Forge::by_host(&host).is_some() || !is_plain_name(&host) {
        return host;
    }
    let args = ["-G", "--", &host];
    let config = system.run(&Invocation::new("ssh", &args));
    let name = config.ok().and_then(|config| {
        config.lines().find_map(|line| {
            let (key, value) = js::trim(line).split_once(js::is_whitespace)?;
            let value = js::trim(value);
            (key.eq_ignore_ascii_case("hostname") && !value.is_empty())
                .then(|| value.to_lowercase())
        })
    });
    name.unwrap_or(host)
}

/// Whether the name is safe to give to SSH. The user's config can put it in a shell
/// command, and old versions don't check it.
fn is_plain_name(host: &str) -> bool {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    !host.starts_with('-') && host.chars().all(is_plain)
}

/// In GitHub's words.
fn gitlab_state(state: &str) -> String {
    match state {
        "opened" => "OPEN".to_owned(),
        _ => state.to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::status::StatusJson;
    use crate::test_support::{FakeSystem, TempDir, set_mtime};

    const NOW_MS: f64 = 1_793_196_000_000.0;
    const PULL: &str = r#"{"number":7,"url":"u"}"#;

    /// A machine whose commands print those, and a repository on it.
    fn machine<'a>(outputs: impl IntoIterator<Item = Option<&'a str>>) -> (FakeSystem, TempDir) {
        let system = FakeSystem::new(outputs);
        system.set_now(NOW_MS);
        let directory = TempDir::new();
        fs::create_dir(directory.join(".git")).unwrap();
        fs::write(directory.join(".git/HEAD"), "ref: refs/heads/main").unwrap();
        (system, directory)
    }

    fn path(system: &FakeSystem, directory: &TempDir) -> PathBuf {
        let hash = node::sha256_hex(&format!("{}\0branch:main", directory.str()), 16);
        let reviews = system.cache_dir().unwrap().join("git-review");
        fs::create_dir_all(&reviews).unwrap();
        reviews.join(format!("git-review-{hash}.json"))
    }

    fn write_aged(path: &Path, content: &str, age_ms: f64) {
        fs::write(path, content).unwrap();
        set_mtime(path, Duration::from_millis((NOW_MS - age_ms) as u64));
    }

    fn refresh_in(directory: &TempDir, lock: &Path, system: &FakeSystem) {
        let args = [directory.str(), "metadata", lock.to_str().unwrap()];
        refresh(&args.map(str::to_owned), system);
    }

    #[test]
    fn starts_one_refresh_when_it_is_time() {
        // The ages of the answer and of a lock, in seconds
        for (answer, lock, expected) in [
            (None, None, true),
            (Some(30), None, false),
            (Some(31), None, true),
            (Some(31), Some(30), false),
            (Some(31), Some(31), true),
        ] {
            let (system, directory) = machine([Some("refs/heads/main\n")]);
            let path = path(&system, &directory);
            if let Some(age) = answer {
                write_aged(&path, PULL, f64::from(age) * 1000.0);
            }
            if let Some(age) = lock {
                write_aged(&lock_path(&path), "", f64::from(age) * 1000.0);
            }
            let status = format!(r#"{{"cwd":"{}"}}"#, directory.str());
            let status = StatusJson::parse(&status).unwrap();
            let settings = Settings::parse(r#"{"version":4,"lines":[]}"#).unwrap();
            let context = Context::new(&status, &settings, &system).unwrap();
            for _ in 0..2 {
                assert_eq!(find(&context).is_some(), answer.is_some());
            }
            let started = format!(
                "self {REFRESH_FLAG} {} metadata {}",
                directory.str(),
                lock_path(&path).display()
            );
            let commands = system.commands();
            let count = commands.iter().filter(|c| **c == started).count();
            assert_eq!(count, usize::from(expected), "{answer:?} {lock:?}");
            assert_eq!(commands.len(), 1 + count);
        }
    }

    #[test]
    fn removes_only_its_own_lock() {
        let (system, directory) = machine([Some("refs/heads/main\n"), None, None, None]);
        let path = path(&system, &directory);
        let other = directory.join("other");
        for lock in [&other, &lock_path(&path)] {
            fs::write(lock, "").unwrap();
        }
        refresh_in(&directory, &other, &system);
        assert!(other.exists() && lock_path(&path).exists());
        refresh_in(&directory, &lock_path(&path), &system);
        assert!(!lock_path(&path).exists());
    }

    #[test]
    fn gives_all_questions_one_deadline() {
        let origin = "https://github.com/o/r\n";
        let (system, directory) =
            machine([Some("refs/heads/main\n"), Some(origin), Some(""), None]);
        system.set_run_duration(3000.0);
        refresh_in(&directory, Path::new("x"), &system);
        // There would be a third with --repo
        assert_eq!(
            system.commands()[2..],
            [
                "gh --version".to_owned(),
                format!("gh pr view --json {FIELDS}")
            ]
        );
    }

    #[test]
    fn gives_tokens_only_to_hosts_the_user_trusts() {
        let github = Forge::GitHub.token_variables();
        let gitlab = Forge::GitLab.token_variables();
        for (host, variable, withheld) in [
            ("github.com", None, &[][..]),
            ("gitlab.com", None, &[]),
            ("github.com.example", None, github),
            ("github.example", None, github),
            ("github.example", Some(("GH_HOST", "GitHub.example")), &[]),
            (
                "github.example",
                Some(("GITLAB_HOST", "github.example")),
                github,
            ),
            ("gitlab.example", None, gitlab),
            (
                "gitlab.example",
                Some(("GITLAB_HOST", "https://gitlab.example/")),
                &[],
            ),
            ("gitlab.example", Some(("GL_HOST", "gitlab.com")), gitlab),
        ] {
            let origin = format!("https://{host}/o/r\n");
            let outputs = [
                Some("refs/heads/main\n"),
                Some(origin.as_str()),
                Some(""),
                None,
                None,
            ];
            let (mut system, directory) = machine(outputs);
            if let Some((name, value)) = variable {
                system.set_env(name, value);
            }
            refresh_in(&directory, Path::new("x"), &system);
            let calls = &system.calls()[2..];
            assert_eq!(calls.len(), 3);
            for call in calls {
                assert_eq!(
                    call.removed_env, withheld,
                    "{host} {variable:?} {}",
                    call.command
                );
            }
        }
    }

    #[test]
    fn gives_ssh_only_plain_names() {
        for (host, is_plain) in [
            ("work", true),
            ("my_work-2.example", true),
            ("-oproxycommand=x", false),
            ("-x", false),
            ("a$(x)", false),
            ("a`x`", false),
            ("a;x", false),
            ("a b", false),
            ("日本", false),
        ] {
            let origin = format!("git@{host}:o/r.git\n");
            let outputs = [
                Some("refs/heads/main\n"),
                Some(origin.as_str()),
                None,
                None,
                None,
            ];
            let (system, directory) = machine(outputs);
            refresh_in(&directory, Path::new("x"), &system);
            let commands = system.commands();
            let asks_ssh = commands.contains(&format!("ssh -G -- {host}"));
            assert_eq!(asks_ssh, is_plain, "{commands:?}");
            assert_eq!(commands.len(), 4 + usize::from(is_plain));
        }
    }

    #[test]
    fn replaces_an_old_answer_only_with_what_it_learned() {
        let new = r#"{"number":8,"url":"u"}"#;
        for (old, answer, expected) in [
            (PULL, None, 7.0),
            (PULL, Some(new), 8.0),
            ("", Some(new), 8.0),
        ] {
            let outputs = [Some("refs/heads/main\n"), None, Some(""), answer, None];
            let (system, directory) = machine(outputs);
            let path = path(&system, &directory);
            write_aged(&path, old, 31_000.0);
            refresh_in(&directory, Path::new("x"), &system);
            let now = read(&path, NOW_MS).unwrap();
            assert_eq!(now.review.unwrap().number, expected);
            assert_eq!(now.is_current, answer.is_some());
        }
    }

    #[test]
    fn reads_what_each_version_wrote() {
        let review = r#"{"number":7,"url":"u"}"#;
        let is_review = |content: &str| parse_cache(content).map(|found| found.is_some());
        for content in [
            review,
            &format!(r#"{{"version":1,"checksQueried":false,"data":{review}}}"#),
        ] {
            assert_eq!(is_review(content), Some(true), "{content}");
        }
        for content in ["", r#"{"version":1,"checksQueried":true,"data":null}"#] {
            assert_eq!(is_review(content), Some(false), "{content}");
        }
        for content in [
            "{",
            "null",
            "[]",
            r#"{"number":"7","url":"u"}"#,
            r#"{"number":7}"#,
            r#"{"version":1,"checksQueried":true}"#,
            r#"{"version":2,"checksQueried":true,"data":null}"#,
            r#"{"version":1,"data":null}"#,
        ] {
            assert_eq!(is_review(content), None, "{content}");
        }
    }

    #[test]
    fn tells_merge_requests_by_the_forge_and_else_by_the_url() {
        for (url, provider, expected) in [
            ("https://github.com/o/r/pull/1", "null", false),
            ("https://GitLab.com/o/r/1", "null", true),
            ("https://code.example/o/r/-/merge_requests/1", "null", true),
            ("https://code.example/o/r/1", r#""glab""#, true),
            ("https://gitlab.example/o/r/1", r#""gh""#, false),
        ] {
            let review = format!(r#"{{"number":1,"url":"{url}","provider":{provider}}}"#);
            let review = Review::parse(&json::parse(&review).unwrap()).unwrap();
            assert_eq!(review.is_on_gitlab(), expected, "{url} {provider}");
        }
    }
}
