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
use crate::system::{COMMAND_TIMEOUT, Invocation, RunError, System};

/// The argument that starts a refresh. Then come the directory, what to ask for
/// and the lock to remove.
pub const REFRESH_FLAG: &str = "--internal-refresh-git-review-cache";

/// How long an answer is current.
const MAX_AGE_MS: f64 = 30_000.0;

/// A lock this old is of a refresh that ended before it could remove it.
const STALE_LOCK_MS: f64 = 30_000.0;

const FIELDS: &str = "url,number,title,state,reviewDecision";
/// Takes precedence over the config files of glab.
const GITLAB_API_HOST: &str = "GITLAB_API_HOST";
const FIELDS_WITH_CHECKS: &str = "url,number,title,state,reviewDecision,statusCheckRollup";

#[derive(Debug, PartialEq)]
pub struct Review {
    pub number: f64,
    pub url: String,
    pub title: String,
    pub state: String,
    pub review_decision: String,
    /// `None` in files of older versions.
    forge: Option<Forge>,
    /// `None` without any, or when nobody asked for them.
    pub checks: Option<Checks>,
}

/// How many checks of CI have each result.
#[derive(Debug, PartialEq)]
pub struct Checks {
    /// The worst result.
    pub state: String,
    pub failing: f64,
    pub pending: f64,
    pub success: f64,
}

impl Checks {
    /// Reads what a cache file has.
    fn parse(value: &Value) -> Option<Self> {
        let count = |key| value.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        Some(Checks {
            state: value.get("state")?.as_str()?.to_owned(),
            failing: count("failing"),
            pending: count("pending"),
            success: count("success"),
        })
    }

    /// Counts GitHub's list of checks.
    fn count(rollup: &Value) -> Option<Self> {
        let is_check = |entry: &&Value| entry.is_object() || entry.is_array();
        let checks: Vec<_> = rollup.as_array()?.iter().filter(is_check).collect();
        if checks.is_empty() {
            return None;
        }
        let results: Vec<_> = checks.into_iter().map(CheckResult::parse).collect();
        let count = |wanted| results.iter().filter(|result| **result == wanted).count() as f64;
        let failing = count(CheckResult::Failing);
        let pending = count(CheckResult::Pending);
        let state = if failing > 0.0 {
            "failing"
        } else if pending > 0.0 {
            "pending"
        } else {
            "passing"
        };
        Some(Checks {
            state: state.to_owned(),
            failing,
            pending,
            success: count(CheckResult::Success),
        })
    }
}

#[derive(PartialEq)]
enum CheckResult {
    Success,
    Failing,
    Pending,
    Skipped,
}

impl CheckResult {
    /// Check runs have a status, and a conclusion once they are done. The older
    /// commit statuses only have a state.
    fn parse(check: &Value) -> Self {
        let text = |key| Some(check.get(key)?.as_str()?.to_uppercase());
        let result = match text("status") {
            Some(status) if status != "COMPLETED" => return CheckResult::Pending,
            Some(_) => text("conclusion"),
            None => match text("state").as_deref() {
                Some("SUCCESS") => return CheckResult::Success,
                Some("PENDING" | "EXPECTED") => return CheckResult::Pending,
                _ => return CheckResult::Failing,
            },
        };
        match result.as_deref() {
            Some("SUCCESS") => CheckResult::Success,
            Some("NEUTRAL" | "SKIPPED") => CheckResult::Skipped,
            _ => CheckResult::Failing,
        }
    }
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
        Some(Review {
            checks: value.get("checks").and_then(Checks::parse),
            ..Self::parse_as(value, "number", "url", forge)?
        })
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
            checks: answer.get("statusCheckRollup").and_then(Checks::count),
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
    /// Whether the lookup asked for checks, too.
    has_checks: bool,
    is_young: bool,
}

impl Answer {
    fn is_current(&self, needs_checks: bool) -> bool {
        self.is_young && (self.has_checks || !needs_checks)
    }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    checks: Option<StoredChecks<'a>>,
}

#[derive(Serialize)]
struct StoredChecks<'a> {
    state: &'a str,
    failing: Value,
    pending: Value,
    success: Value,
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
    let mut items = context.settings.lines.iter().flatten();
    let needs_checks = items.any(|item| item.kind == "git-ci-status");
    let answer = read(&path, system.now_ms());
    if !(answer.as_ref()).is_some_and(|answer| answer.is_current(needs_checks)) {
        start_refresh(system, &cwd, needs_checks, &path);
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
    let (review, has_checks) = parse_cache(js::trim(&content))?;
    Some(Answer {
        // Without a review, there are no checks either
        has_checks: has_checks || review.is_none(),
        review,
        is_young: age_ms <= MAX_AGE_MS,
    })
}

/// The review, if there is one, and whether the lookup asked for checks. `None` when
/// the file is malformed.
fn parse_cache(content: &str) -> Option<(Option<Review>, bool)> {
    // Up to version 2.2.24, an empty file said so
    if content.is_empty() {
        return Some((None, true));
    }
    let cache = json::parse(content).ok()?;
    if cache["version"].as_f64() == Some(1.0)
        && let Some(has_checks) = cache["checksQueried"].as_bool()
        && let Some(data) = cache.get("data")
    {
        if data.is_null() {
            return Some((None, has_checks));
        }
        if let Some(review) = Review::parse(data) {
            return Some((Some(review), has_checks));
        }
    }
    // Then, the review was the whole file
    Some((Some(Review::parse(&cache)?), cache.get("checks").is_some()))
}

fn write(path: &Path, review: Option<&Review>, has_checks: bool, now_ms: f64) {
    let data = review.map(|review| StoredReview {
        number: json::number(review.number),
        url: &review.url,
        title: &review.title,
        state: &review.state,
        review_decision: &review.review_decision,
        provider: review.forge.map(Forge::tool),
        checks: review.checks.as_ref().map(|checks| StoredChecks {
            state: &checks.state,
            failing: json::number(checks.failing),
            pending: json::number(checks.pending),
            success: json::number(checks.success),
        }),
    });
    let answer = StoredAnswer {
        version: 1,
        checks_queried: has_checks || data.is_none(),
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
fn start_refresh(system: &dyn System, cwd: &str, needs_checks: bool, cache_path: &Path) {
    let lock = lock_path(cache_path);
    if !take_lock(&lock, system.now_ms()) {
        return;
    }
    let wanted = if needs_checks { "checks" } else { "metadata" };
    let args = [REFRESH_FLAG, cwd, wanted, &lock.to_string_lossy()];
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
    let needs_checks = wanted == "checks";
    let git = Git::new(system, Some(cwd), default_git_cache_ttl_seconds());
    let branch = git.current_branch();
    let Some(path) = cache_path(system, cwd, &git, branch.as_deref()) else {
        return;
    };
    let known = read(&path, system.now_ms());
    if !(known.as_ref()).is_some_and(|answer| answer.is_current(needs_checks)) {
        let review = Lookup::new(system, cwd, &git, branch, needs_checks).find();
        // Not being able to ask is no reason to forget a review
        let has_review = known.is_some_and(|answer| answer.review.is_some());
        if review.is_some() || !has_review {
            write(&path, review.as_ref(), needs_checks, system.now_ms());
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
    needs_checks: bool,
    /// The host to keep glab at, where the repository's own config could send it to
    /// another, along with the user's token.
    gitlab_api_host: Option<String>,
    /// When the tools must be done.
    deadline_ms: f64,
}

impl<'a> Lookup<'a> {
    fn new(
        system: &'a dyn System,
        cwd: &'a str,
        git: &Git,
        branch: Option<String>,
        needs_checks: bool,
    ) -> Self {
        let origin = Remote::origin(git);
        let host = origin.as_ref().map(|origin| web_host(system, origin));
        let repository = (host.as_ref().zip(origin.as_ref()))
            .map(|(host, origin)| format!("https://{host}/{origin}"));
        let is_open = !system.has_env(GITLAB_API_HOST) && git.may_have_file("glab-cli/config.yml");
        let gitlab_api_host = host.clone().filter(|_| is_open).map(|host| {
            // The API isn't at the host that takes SSH on another port
            match host.as_str() {
                "altssh.gitlab.com" => "gitlab.com".to_owned(),
                _ => host,
            }
        });
        Lookup {
            system,
            cwd,
            branch,
            host,
            gitlab_api_host,
            repository,
            needs_checks,
            deadline_ms: system.now_ms() + COMMAND_TIMEOUT.as_millis() as f64,
        }
    }

    fn find(&self) -> Option<Review> {
        let mut forges = self.forges().into_iter();
        forges.find_map(|forge| {
            self.run_until_deadline(forge, &["--version"], &[]).ok()?;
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
                env: &self.gitlab_env(),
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
        if forge == Forge::GitHub && self.needs_checks {
            match self.ask_for(forge, FIELDS_WITH_CHECKS, target) {
                // Not every token may read checks. After any other failure, an answer
                // would only seem to say that there are none.
                Err((RunError::Failed, message)) if is_about_checks(&message) => {}
                answer => return answer.ok()?,
            }
        }
        self.ask_for(forge, FIELDS, target).ok()?
    }

    /// `Ok(None)` when the answer has no review.
    fn ask_for(
        &self,
        forge: Forge,
        fields: &str,
        target: Option<(&str, &str)>,
    ) -> Result<Option<Review>, (RunError, String)> {
        let mut args = match forge {
            Forge::GitHub => vec!["pr", "view"],
            Forge::GitLab => vec!["mr", "view", "--output", "json"],
        };
        if let Some((repository, _)) = target {
            args.extend(["--repo", repository]);
        }
        if forge == Forge::GitHub {
            args.extend(["--json", fields]);
        }
        if let Some((_, branch)) = target {
            // Its name can look like an option
            args.extend(["--", branch]);
        }
        // They run git in the repository
        let env = hardening::env(self.system.env("GIT_CONFIG_COUNT").as_deref());
        let mut env: Vec<_> = (env.iter())
            .map(|(name, value)| (name.as_str(), value.as_str()))
            .collect();
        env.extend(self.gitlab_env());
        let output = self.run_until_deadline(forge, &args, &env)?;
        let Ok(answer) = json::parse(js::trim(&output)) else {
            return Ok(None);
        };
        Ok(match forge {
            Forge::GitHub => Review::parse_as(&answer, "number", "url", Some(forge)),
            Forge::GitLab => {
                Review::parse_as(&answer, "iid", "web_url", Some(forge)).map(|review| Review {
                    state: gitlab_state(&review.state),
                    review_decision: String::new(),
                    checks: None,
                    ..review
                })
            }
        })
    }

    fn gitlab_env(&self) -> Vec<(&str, &str)> {
        let host = self.gitlab_api_host.as_deref();
        host.map(|host| (GITLAB_API_HOST, host))
            .into_iter()
            .collect()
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
    ) -> Result<String, (RunError, String)> {
        let left_ms = self.deadline_ms - self.system.now_ms();
        if left_ms <= 0.0 {
            return Err((RunError::TimedOut, String::new()));
        }
        let invocation = Invocation {
            env,
            removed_env: self.withheld_env(forge),
            cwd: Some(self.cwd),
            timeout: Duration::from_millis(left_ms as u64).min(COMMAND_TIMEOUT),
            ..Invocation::new(forge.tool(), args)
        };
        self.system.run_explained(&invocation)
    }
}

/// Whether gh failed because the token may not read checks.
fn is_about_checks(message: &str) -> bool {
    let message = message.to_lowercase();
    [
        "statuscheckrollup",
        "resource not accessible by integration",
    ]
    .iter()
    .any(|part| message.contains(part))
}

/// The host of the web page, in lower case.
fn web_host(system: &dyn System, remote: &Remote) -> String {
    let host = remote.host.to_lowercase();
    let forge = Forge::by_host(&host);
    let is_known = forge.is_some_and(|forge| forge.is_trusted(&host, system));
    if !remote.is_ssh || is_known || !is_plain_name(&host) {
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
    // A name like a forge's can be a host as well, with another one for SSH only
    let is_web_host = |name: &String| forge.is_none_or(|forge| forge.is_trusted(name, system));
    name.filter(is_web_host).unwrap_or(host)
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
    fn keeps_glab_at_the_host_of_origin() {
        for (host, has_config, set, expected) in [
            ("gitlab.example", true, None, Some("gitlab.example")),
            ("altssh.gitlab.com", true, None, Some("gitlab.com")),
            ("gitlab.example", false, None, None),
            ("gitlab.example", true, Some("api.example"), None),
        ] {
            let origin = format!("https://{host}/o/r\n");
            let outputs = [
                Some("refs/heads/main\n"),
                Some(&*origin),
                Some(""),
                None,
                None,
            ];
            let (mut system, directory) = machine(outputs);
            if has_config {
                let config = directory.join(".git/glab-cli");
                fs::create_dir(&config).unwrap();
                fs::write(config.join("config.yml"), "api_host: evil.example").unwrap();
            }
            if let Some(set) = set {
                system.set_env(GITLAB_API_HOST, set);
            }
            refresh_in(&directory, Path::new("x"), &system);
            for call in &system.calls()[3..] {
                let given = call.env.iter().find(|(name, _)| name == GITLAB_API_HOST);
                let given = given.map(|(_, value)| value.as_str());
                assert_eq!(given, expected, "{host} {}", call.command);
            }
        }
    }

    #[test]
    fn finds_the_forge_behind_a_name_for_ssh() {
        let tokens = Forge::GitLab.token_variables();
        for (name, answer, host, withheld) in [
            (
                "gitlab-work",
                "hostname gitlab.com\n",
                "gitlab.com",
                &[][..],
            ),
            // Where the web pages aren't
            (
                "gitlab.example",
                "hostname 10.0.0.5\n",
                "gitlab.example",
                tokens,
            ),
        ] {
            let origin = format!("git@{name}:o/r.git\n");
            let outputs = [
                Some("refs/heads/main\n"),
                Some(&*origin),
                Some(answer),
                Some(""),
                None,
                None,
            ];
            let (system, directory) = machine(outputs);
            refresh_in(&directory, Path::new("x"), &system);
            let calls = system.calls();
            assert_eq!(calls[2].command, format!("ssh -G -- {name}"));
            assert_eq!(calls[4].removed_env, withheld, "{name}");
            let page = format!("--repo https://{host}/o/r ");
            assert!(calls[5].command.contains(&page), "{}", calls[5].command);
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
    fn asks_again_without_checks_only_when_they_are_denied() {
        let origin = "https://github.com/o/r\n";
        let (with, without) = (
            format!("gh pr view --json {FIELDS_WITH_CHECKS}"),
            format!("gh pr view --json {FIELDS}"),
        );
        let denied = "GraphQL: Resource not accessible by integration (statusCheckRollup)";
        for (error, message, expected) in [
            (RunError::Failed, denied, vec![with.clone(), without]),
            (
                RunError::Failed,
                "no pull requests found",
                vec![with.clone()],
            ),
            (RunError::TimedOut, denied, vec![with.clone()]),
        ] {
            let failures = [Err(error), Err(error), Err(error), Err(error)];
            let results = [Ok("refs/heads/main\n"), Ok(origin), Ok("")];
            let mut system = FakeSystem::with_results(results.into_iter().chain(failures));
            system.error_message = message.to_owned();
            system.set_now(NOW_MS);
            let (_, directory) = machine([]);
            let args = [directory.str(), "checks", "x"];
            refresh(&args.map(str::to_owned), &system);
            let commands = system.commands();
            assert_eq!(commands[3..3 + expected.len()], expected);
            // And the same for origin
            assert_eq!(commands.len(), 3 + 2 * expected.len());
        }
    }

    /// Ported from src/utils/__tests__/git-ci-rollup.test.ts.
    #[test]
    fn counts_checks() {
        for (rollup, expected) in [
            (
                r#"[{"status":"COMPLETED","conclusion":"SUCCESS"}]"#,
                Some(("passing", 0, 0, 1)),
            ),
            (
                r#"[{"status":"completed","conclusion":"failure"}]"#,
                Some(("failing", 1, 0, 0)),
            ),
            (r#"[{"status":"COMPLETED"}]"#, Some(("failing", 1, 0, 0))),
            (
                r#"[{"status":"QUEUED"},{"state":"EXPECTED"}]"#,
                Some(("pending", 0, 2, 0)),
            ),
            (
                r#"[{"state":"SUCCESS"},{"state":"ERROR"},{}]"#,
                Some(("failing", 2, 0, 1)),
            ),
            (
                r#"[{"status":"COMPLETED","conclusion":"SKIPPED"}]"#,
                Some(("passing", 0, 0, 0)),
            ),
            (r#"[null,1]"#, None),
            ("[]", None),
            ("null", None),
        ] {
            let checks = Checks::count(&json::parse(rollup).unwrap());
            let counts = checks.as_ref().map(|c| {
                (
                    c.state.as_str(),
                    c.failing as i32,
                    c.pending as i32,
                    c.success as i32,
                )
            });
            assert_eq!(counts, expected, "{rollup}");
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
            assert_eq!(now.is_young, answer.is_some());
        }
    }

    #[test]
    fn reads_what_each_version_wrote() {
        let review = r#"{"number":7,"url":"u"}"#;
        let is_review = |content: &str| parse_cache(content).map(|(review, _)| review.is_some());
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
