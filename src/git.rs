//! Runs git and caches what it prints, in the cache files the original uses.

pub mod hardening;

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use self::hardening::{filter_overrides, parse_config};
use crate::cache_file;
use crate::js;
use crate::json;
use crate::node::{self, mtime_ms, resolve};
use crate::repository_file;
use crate::system::{Invocation, System};

const ENV: [(&str, &str); 3] = [
    // Keeps read-only commands from taking .git/index.lock. Older versions of git
    // don't know the --no-optional-locks flag.
    ("GIT_OPTIONAL_LOCKS", "0"),
    // Fetching objects that a partial clone lacks would run programs that the
    // repository's config names. Older versions of git only know the second one,
    // which allows no way of fetching.
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", ""),
];

/// `git config` would read the file this names, and nothing else does. Filters found
/// that way aren't those that `status` and `diff` run.
const REMOVED_ENV: [&str; 1] = ["GIT_CONFIG"];

const CACHE_VERSION: u8 = 1;

/// How long a failure is kept where entries have no end. It can be over by then.
const FAILURE_TTL_MS: f64 = 5000.0;

/// What the conflicts are cached under. Their paths may not be UTF-8, so the
/// original keeps each byte as the character with its number, under a name of its own.
pub const CONFLICTS_KEY: &str = "latin1\0ls-files\0--unmerged\0-z";

/// What the keys of cached remote URLs start with.
const REMOTE_URL_KEY: &str = "remote get-url -- ";

pub struct Git<'a> {
    system: &'a dyn System,
    cwd: Option<&'a str>,
    /// 0 keeps entries until the repository changes.
    cache_ttl_ms: f64,
    memory: RefCell<HashMap<String, CacheEntry>>,
    /// What `filter_overrides` found.
    filter_overrides: OnceCell<Option<Vec<String>>>,
}

/// The repository state that a cached output depends on.
struct Repository {
    cache_path: PathBuf,
    head_mtime_ms: Option<f64>,
    index_mtime_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheEntry {
    // `deserialize_with` makes a missing field an error, as in the original:
    // only an explicit null stands for "none"
    #[serde(deserialize_with = "Option::deserialize")]
    output: Option<String>,
    created_at: f64,
    #[serde(deserialize_with = "Option::deserialize")]
    head_mtime_ms: Option<f64>,
    #[serde(deserialize_with = "Option::deserialize")]
    index_mtime_ms: Option<f64>,
}

/// How many files have each kind of change. One can have several.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FileStatus {
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub has_conflicts: bool,
}

impl FileStatus {
    /// Reads what `git status --porcelain -z` prints: `XY <path>\0` for each file,
    /// and the old path after a renamed or copied one.
    fn parse(output: &str) -> Self {
        let mut status = FileStatus::default();
        let mut entries = output.split('\0');
        while let Some(entry) = entries.next() {
            let &[index, work_tree, ..] = entry.as_bytes() else {
                continue;
            };
            let is_change = |code| b"MADRCTU".contains(&code);
            status.staged += usize::from(is_change(index));
            status.unstaged += usize::from(is_change(work_tree));
            status.untracked += usize::from((index, work_tree) == (b'?', b'?'));
            status.has_conflicts |= matches!(
                &[index, work_tree],
                b"DD" | b"AU" | b"UD" | b"UA" | b"DU" | b"AA" | b"UU"
            );
            if [index, work_tree].iter().any(|code| b"RC".contains(code)) {
                entries.next();
            }
        }
        status
    }

    pub fn is_clean(&self) -> bool {
        *self == FileStatus::default()
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct LineChanges {
    pub insertions: u64,
    pub deletions: u64,
}

impl LineChanges {
    /// Reads what `git diff --shortstat` prints, such as
    /// ` 2 files changed, 1 insertion(+), 3 deletions(-)`. It leaves out zeros.
    pub fn parse(output: &str) -> Self {
        let count = |unit| {
            let mut parts = output.split(", ").filter_map(|part| part.split_once(' '));
            let (count, _) = parts.find(|(_, rest)| rest.starts_with(unit))?;
            count.parse().ok()
        };
        LineChanges {
            insertions: count("insertion").unwrap_or(0),
            deletions: count("deletion").unwrap_or(0),
        }
    }
}

/// Drops the user and password from a URL such as `https://user:password@host/`.
fn without_user(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let host_end = rest.find(['/', '\\', '?', '#']).unwrap_or(rest.len());
    match rest[..host_end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => url.to_owned(),
    }
}

impl<'a> Git<'a> {
    pub fn new(system: &'a dyn System, cwd: Option<&'a str>, cache_ttl_seconds: f64) -> Self {
        Git {
            system,
            cwd,
            cache_ttl_ms: cache_ttl_seconds * 1000.0,
            memory: RefCell::default(),
            filter_overrides: OnceCell::new(),
        }
    }

    /// With what each command prints, for samples. In no directory, so that nothing
    /// is read from one or cached.
    pub fn with_outputs(system: &'a dyn System, outputs: &[(&str, &str)]) -> Self {
        let git = Git::new(system, None, 0.0);
        for (command, output) in outputs {
            let output = Some((*output).to_owned()).filter(|output| !output.is_empty());
            git.store(command, output, None);
        }
        git
    }

    pub fn is_inside_work_tree(&self) -> bool {
        self.run("rev-parse --is-inside-work-tree").as_deref() == Some("true")
    }

    /// `None` when git fails.
    pub fn file_status(&self) -> Option<FileStatus> {
        Some(FileStatus::parse(
            &self.run_checked("status --porcelain -z")?,
        ))
    }

    /// The staged and unstaged changes together. `None` when git fails.
    pub fn line_changes(&self) -> Option<LineChanges> {
        let unstaged = LineChanges::parse(&self.run_checked("diff --shortstat")?);
        let staged = LineChanges::parse(&self.run_checked("diff --cached --shortstat")?);
        Some(LineChanges {
            insertions: unstaged.insertions + staged.insertions,
            deletions: unstaged.deletions + staged.deletions,
        })
    }

    /// How many commits HEAD has that its upstream doesn't, and the other way
    /// around. `None` without an upstream.
    pub fn ahead_behind(&self) -> Option<(u64, u64)> {
        let output = self.run("rev-list --left-right --count HEAD...@{upstream}")?;
        let (ahead, behind) = output.split_once(js::is_whitespace)?;
        Some((ahead.parse().ok()?, behind.parse().ok()?))
    }

    /// The branch that is checked out, or the full ref when HEAD is at another one.
    /// `None` on a detached HEAD.
    pub fn current_branch(&self) -> Option<String> {
        // The full ref, since --short turns it into "heads/<name>" when a tag has
        // the same name
        let name = self.run("symbolic-ref HEAD")?;
        match name.strip_prefix("refs/heads/") {
            Some(branch) => Some(branch.to_owned()).filter(|branch| !branch.is_empty()),
            None => Some(name),
        }
    }

    pub fn short_sha(&self) -> Option<String> {
        self.run("rev-parse --short HEAD")
    }

    /// The work tree's top directory.
    pub fn top_level(&self) -> Option<String> {
        self.run("rev-parse --show-toplevel")
    }

    /// The name of the linked worktree, or `main` in the main one.
    pub fn worktree_name(&self) -> Option<String> {
        let output = self.run("rev-parse --git-dir --git-common-dir")?;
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

    /// The branch that the current one tracks.
    pub fn upstream_ref(&self) -> Option<String> {
        // The full ref, since --abbrev-ref turns it into "remotes/<remote>/<name>"
        // when a branch or tag is named "<remote>/<name>"
        self.run("rev-parse --symbolic-full-name @{upstream}")
    }

    /// The names of the remotes, one on each line.
    pub fn remote_names(&self) -> Option<String> {
        self.run("remote")
    }

    /// How many files have conflicts. `None` when git fails.
    pub fn conflict_count(&self) -> Option<usize> {
        // One entry for each version of a file, `<mode> <object> <stage>\t<path>`
        let command = ["ls-files", "--unmerged", "-z"];
        let output = self.cached_checked(CONFLICTS_KEY, || {
            Some(
                self.execute(&command)?
                    .into_iter()
                    .map(char::from)
                    .collect(),
            )
        })?;
        let paths = output
            .split('\0')
            .filter_map(|entry| entry.split_once('\t'));
        let paths: HashSet<&str> = paths.map(|(_, path)| path).collect();
        Some(paths.iter().filter(|path| !path.is_empty()).count())
    }

    /// The URL of the remote with that name, without its user,
    /// which can hold a password or a token.
    pub fn remote_url(&self, name: &str) -> Option<String> {
        // A name can have spaces, so it isn't split off the command
        let args = ["remote", "get-url", "--", name];
        self.cached(&args.join(" "), || {
            Some(without_user(&self.execute_text(&args)?))
        })
    }

    /// Whether the repository has a file with that name in its .git, or that can't be
    /// told.
    pub fn may_have_file(&self, name: &str) -> bool {
        let overrides = ["GIT_DIR", "GIT_COMMON_DIR"];
        let start = self.cwd.and_then(|cwd| fs::canonicalize(cwd).ok());
        let directories = start.and_then(|start| config_directories(&start));
        overrides.iter().any(|name| self.system.has_env(name))
            || directories.is_none_or(|all| {
                all.iter()
                    .any(|directory| fs::symlink_metadata(directory.join(name)).is_ok())
            })
    }

    /// The output of a space-separated git command, without trailing
    /// whitespace. `None` when it fails or prints nothing.
    fn run(&self, command: &str) -> Option<String> {
        self.cached(command, || self.execute_line(command))
    }

    /// Like `run`, but `None` only when git fails.
    fn run_checked(&self, command: &str) -> Option<String> {
        self.cached_checked(command, || self.execute_line(command))
    }

    fn execute_line(&self, command: &str) -> Option<String> {
        self.execute_text(&command.split_ascii_whitespace().collect::<Vec<_>>())
    }

    fn execute_text(&self, args: &[&str]) -> Option<String> {
        let output = self.execute(args)?;
        Some(js::trim_end(&String::from_utf8_lossy(&output)).to_owned())
    }

    /// What is cached under the key, or else what `run` returns. An empty output
    /// counts as none.
    fn cached(&self, key: &str, run: impl FnOnce() -> Option<String>) -> Option<String> {
        let repository = self.repository();
        if self.is_outside(repository.as_ref()) {
            return None;
        }
        if let Some(output) = self.find(key, repository.as_ref()) {
            return output;
        }
        let output = run().filter(|output| !output.is_empty());
        self.store(key, output.clone(), repository.as_ref());
        output
    }

    /// Like `cached`, but tells an empty output from a failure. The original caches
    /// both the same way, so a failure goes under a name of its own.
    fn cached_checked(&self, key: &str, run: impl FnOnce() -> Option<String>) -> Option<String> {
        let repository = self.repository();
        if self.is_outside(repository.as_ref()) {
            return None;
        }
        if let Some(output) = self.find(key, repository.as_ref()) {
            return Some(output.unwrap_or_default());
        }
        let failure = format!("failed\0{key}");
        let ttl_ms = match self.cache_ttl_ms {
            0.0 => FAILURE_TTL_MS,
            ttl_ms => ttl_ms,
        };
        let known = self.find_within(ttl_ms, &failure, repository.as_ref());
        if known.is_some() {
            return None;
        }
        let output = run();
        match &output {
            Some(text) => {
                let text = Some(text.clone()).filter(|text| !text.is_empty());
                self.store(key, text, repository.as_ref());
            }
            None => self.store(&failure, None, repository.as_ref()),
        }
        output
    }

    fn is_outside(&self, repository: Option<&Repository>) -> bool {
        repository.is_none()
            && self
                .cwd
                .is_some_and(|cwd| self.is_definitely_outside_repository(cwd))
    }

    /// The output cached under the key, if there is an entry that is still good.
    fn find(&self, key: &str, repository: Option<&Repository>) -> Option<Option<String>> {
        self.find_within(self.cache_ttl_ms, key, repository)
    }

    fn find_within(
        &self,
        ttl_ms: f64,
        key: &str,
        repository: Option<&Repository>,
    ) -> Option<Option<String>> {
        let now = self.system.now_ms();
        if let Some(entry) = self.memory.borrow().get(key)
            && is_fresh(entry, repository, ttl_ms, now)
        {
            return Some(entry.output.clone());
        }
        let entry = read_entries(&repository?.cache_path, self.cwd?)?.remove(key)?;
        if !is_fresh(&entry, repository, ttl_ms, now) {
            return None;
        }
        let output = entry.output.clone();
        self.memory.borrow_mut().insert(key.to_owned(), entry);
        Some(output)
    }

    /// Called after the run, so a command slower than the TTL is still reused for
    /// the full TTL. The repository is from before it.
    fn store(&self, key: &str, output: Option<String>, repository: Option<&Repository>) {
        let entry = CacheEntry {
            output,
            created_at: self.system.now_ms(),
            head_mtime_ms: repository.and_then(|r| r.head_mtime_ms),
            index_mtime_ms: repository.and_then(|r| r.index_mtime_ms),
        };
        if let (Some(repository), Some(cwd)) = (repository, self.cwd) {
            write_cached(&repository.cache_path, cwd, key, entry.clone());
        }
        self.memory.borrow_mut().insert(key.to_owned(), entry);
    }

    /// Runs git so that it doesn't start programs the repository's config names.
    /// `None` when it fails, or when that can't be prevented.
    fn execute(&self, command: &[&str]) -> Option<Vec<u8>> {
        let (subcommand, rest) = command.split_first()?;
        let work_tree_args = hardening::work_tree_args(subcommand);
        let filters: &[String] = match work_tree_args {
            Some(_) => {
                let overrides = self
                    .filter_overrides
                    .get_or_init(|| self.filter_overrides());
                overrides.as_deref()?
            }
            None => &[],
        };
        let mut args: Vec<&str> = filters.iter().map(String::as_str).collect();
        args.push(subcommand);
        args.extend(work_tree_args.unwrap_or_default());
        args.extend(rest);
        self.start(&args)
    }

    fn start(&self, args: &[&str]) -> Option<Vec<u8>> {
        let args = [&hardening::ARGS, args].concat();
        let invocation = Invocation {
            env: &ENV,
            removed_env: &REMOVED_ENV,
            cwd: self.cwd,
            ..Invocation::new("git", &args)
        };
        self.system.run_bytes(&invocation).ok()
    }

    /// The arguments that turn off the repository's own filters, or `None` when that
    /// isn't possible.
    fn filter_overrides(&self) -> Option<Vec<String>> {
        let current = || std::env::current_dir().unwrap_or_default();
        let start = self.cwd.map_or_else(current, PathBuf::from);
        let start = fs::canonicalize(start).ok()?;
        let directories = if self.is_located_by_env() {
            None
        } else {
            config_directories(&start)
        };
        // Reading the files is far cheaper than asking git, and most have no filters
        let may_have_filters = |all: &Vec<PathBuf>| all.iter().any(|d| may_define_filters(d));
        if directories
            .as_ref()
            .is_some_and(|all| !may_have_filters(all))
        {
            return Some(Vec::new());
        }

        // Which of them git uses isn't certain, so a program in any is suspect
        let mut work_trees: Vec<&Path> = start.ancestors().collect();
        work_trees.retain(|directory| fs::symlink_metadata(directory.join(".git")).is_ok());
        work_trees.push(&start);
        let search_path = self.system.env("PATH").unwrap_or_default();
        if let Some(output) = self.read_config(&["--includes", "--show-scope"]) {
            return filter_overrides(&parse_config(&output, true), &work_trees, &search_path);
        }
        // git before 2.26 has no --show-scope, and --worktree is newer than --local,
        // which covers it where it's missing
        let local = self.read_config(&["--local", "--includes"])?;
        let worktree = self.read_config(&["--worktree", "--includes"]);
        // Any other reason must not pass for having no filters
        let has_file = |d: &PathBuf| fs::symlink_metadata(d.join("config.worktree")).is_ok();
        if worktree.is_none() && directories.is_none_or(|all| all.iter().any(has_file)) {
            return None;
        }
        let worktree = worktree.unwrap_or_default();
        let mut entries = parse_config(&local, false);
        entries.extend(parse_config(&worktree, false));
        filter_overrides(&entries, &work_trees, &search_path)
    }

    /// All of the config: `--get-regexp` misses names that aren't UTF-8.
    fn read_config(&self, options: &[&str]) -> Option<String> {
        let output = self.start(&[&["config"], options, &["-z", "--list"]].concat())?;
        Some(String::from_utf8_lossy(&output).into_owned())
    }

    /// Whether the environment says where the repository is.
    fn is_located_by_env(&self) -> bool {
        let variables = ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"];
        variables.iter().any(|name| self.system.has_env(name))
    }

    fn repository(&self) -> Option<Repository> {
        let cwd = self.cwd?;
        let git_dir = discover_git_dir(&existing_directory(cwd)?)?;
        Some(Repository {
            cache_path: cache_path(&self.system.cache_dir()?, &git_dir, cwd),
            head_mtime_ms: mtime_ms(&git_dir.join("HEAD")),
            index_mtime_ms: mtime_ms(&git_dir.join("index")),
        })
    }

    /// Whether git is certain to fail with "not a git repository", so that
    /// starting it can be skipped. Any sign of a repository above the physical
    /// path counts as one, even a malformed .git file or a bare repository.
    fn is_definitely_outside_repository(&self, cwd: &str) -> bool {
        if self.is_located_by_env() {
            return false;
        }
        let Ok(directory) = fs::canonicalize(cwd) else {
            return false;
        };
        directory.is_dir()
            && !directory.ancestors().any(|ancestor| {
                [".git", "HEAD"]
                    .iter()
                    .any(|marker| fs::symlink_metadata(ancestor.join(marker)).is_ok())
            })
    }
}

/// Whether the output still holds. A TTL of 0 has no end.
fn is_fresh(entry: &CacheEntry, repository: Option<&Repository>, ttl_ms: f64, now: f64) -> bool {
    repository.is_none_or(|repository| {
        entry.head_mtime_ms == repository.head_mtime_ms
            && entry.index_mtime_ms == repository.index_mtime_ms
    }) && (ttl_ms == 0.0 || now - entry.created_at <= ttl_ms)
}

/// Every directory whose config git could use from `start`, a physical path, or
/// `None` when that can't be told. Git passes over a .git that isn't valid, which
/// this doesn't try to judge, so all of them count.
fn config_directories(start: &Path) -> Option<Vec<PathBuf>> {
    let mut directories = Vec::new();
    for ancestor in start.ancestors() {
        let git_path = ancestor.join(".git");
        let git_dir = match fs::metadata(&git_path) {
            Ok(metadata) if metadata.is_dir() => Some(git_path),
            Ok(_) => {
                let content = String::from_utf8(repository_file::read(&git_path).ok()?).ok()?;
                let target = content.strip_prefix("gitdir: ")?;
                Some(ancestor.join(target.trim_end_matches(['\r', '\n'])))
            }
            Err(error) if is_missing(&error) => None,
            Err(_) => return None,
        };
        // Inside a .git, or that of a submodule
        let is_git_dir = fs::symlink_metadata(ancestor.join("HEAD")).is_ok();
        let own = is_git_dir.then(|| ancestor.to_path_buf());
        for git_dir in git_dir.into_iter().chain(own) {
            match repository_file::read(&git_dir.join("commondir")) {
                Ok(content) => {
                    let common = String::from_utf8(content).ok()?;
                    directories.push(git_dir.join(common.trim_end_matches(['\r', '\n'])));
                }
                Err(error) if is_missing(&error) => {}
                Err(_) => return None,
            }
            directories.push(git_dir);
        }
    }
    Some(directories)
}

fn is_missing(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
    )
}

/// Whether the config files in a directory could define a filter, maybe through an
/// include, or change what Git LFS runs. A backslash can hide a line that Git LFS
/// reads as another setting.
fn may_define_filters(directory: &Path) -> bool {
    ["config", "config.worktree"].iter().any(|name| {
        match repository_file::read(&directory.join(name)) {
            Ok(config) => {
                let config = String::from_utf8_lossy(&config).to_ascii_lowercase();
                ["filter", "include", "lfs", "\\"]
                    .iter()
                    .any(|section| config.contains(section))
            }
            Err(error) => !is_missing(&error),
        }
    })
}

/// One file per repository and directory, since some outputs depend on both.
fn cache_path(cache_dir: &Path, git_dir: &Path, cwd: &str) -> PathBuf {
    let hash = node::sha256_hex(&format!("{}\0{cwd}", git_dir.display()), 16);
    cache_dir.join("git-cache").join(format!("git-{hash}.json"))
}

/// The entries cached for `cwd`, or `None` when the file is missing, malformed
/// or for another directory. Without users in URLs, so that writing the
/// entries back removes them from the file.
fn read_entries(path: &Path, cwd: &str) -> Option<BTreeMap<String, CacheEntry>> {
    let mut cache = json::read(path)?;
    if cache["version"].as_f64() != Some(f64::from(CACHE_VERSION)) || cache["cwd"] != cwd {
        return None;
    }
    let Value::Object(entries) = cache["entries"].take() else {
        return None;
    };
    Some(
        entries
            .into_iter()
            .filter_map(|(command, entry)| {
                let mut entry: CacheEntry = serde_json::from_value(entry).ok()?;
                if command.starts_with(REMOTE_URL_KEY) {
                    entry.output = entry.output.as_deref().map(without_user);
                }
                Some((command, entry))
            })
            .collect(),
    )
}

/// Adds an entry to the cache file. Failing to only costs a cache miss.
fn write_cached(path: &Path, cwd: &str, command: &str, entry: CacheEntry) {
    let mut entries = read_entries(path, cwd).unwrap_or_default();
    entries.insert(command.to_owned(), entry);
    let content = json!({ "version": CACHE_VERSION, "cwd": cwd, "entries": entries }).to_string();

    let _ = path.parent().map(fs::create_dir_all);
    let temporary = cache_file::with_suffix(path, ".tmp");
    let _ =
        cache_file::replace_through(&temporary, path, |temporary| fs::write(temporary, content));
}

fn existing_directory(cwd: &str) -> Option<PathBuf> {
    let mut resolved = resolve(&std::env::current_dir().unwrap_or_default(), cwd);
    if !fs::metadata(&resolved).ok()?.is_dir() {
        resolved.pop();
    }
    Some(resolved)
}

fn discover_git_dir(start: &Path) -> Option<PathBuf> {
    for directory in start.ancestors() {
        let git_path = directory.join(".git");
        match fs::metadata(&git_path) {
            Ok(metadata) if metadata.is_dir() => return Some(git_path),
            Ok(metadata) if metadata.is_file() => return read_git_file(&git_path, directory),
            _ => {}
        }
    }
    None
}

/// Follows a worktree's or submodule's `gitdir: <path>` file.
fn read_git_file(path: &Path, directory: &Path) -> Option<PathBuf> {
    const PREFIX: &str = "gitdir:";
    let content = repository_file::read(path).ok()?;
    let content = String::from_utf8_lossy(&content);
    let content = js::trim(&content);
    let prefix = content.get(..PREFIX.len())?;
    if !prefix.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let target = content[PREFIX.len()..].trim_start_matches(js::is_whitespace);
    if target.is_empty() || target.contains(js::is_line_terminator) {
        return None;
    }
    Some(resolve(directory, target))
}

/// Ported from src/utils/__tests__/git.test.ts, git-conflicts.test.ts and
/// git-hardening-exec.test.ts, except finding git.exe on Windows.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::test_support::{FakeSystem, TempDir, set_mtime};

    const COMMAND: &str = "symbolic-ref --short HEAD";

    fn create_repository() -> TempDir {
        let root = TempDir::new();
        fs::create_dir(root.join(".git")).unwrap();
        fs::write(root.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(root.join(".git/index"), "").unwrap();
        root
    }

    /// Runs a command as a new process would, with nothing in memory.
    fn run_fresh(system: &FakeSystem, cwd: &str, ttl: f64, command: &str) -> Option<String> {
        Git::new(system, Some(cwd), ttl).run(command)
    }

    fn cache_files(system: &FakeSystem) -> Vec<PathBuf> {
        fs::read_dir(system.cache_dir().unwrap().join("git-cache"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect()
    }

    #[test]
    fn runs_git_hardened_in_the_directory_and_trims_the_end() {
        let root = create_repository();
        let system = FakeSystem::new([Some(" feature/worktree \n")]);
        assert_eq!(
            run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
            Some(" feature/worktree")
        );
        let calls = system.calls();
        assert_eq!(calls.len(), 1);
        assert_eq!(
            calls[0].command,
            format!("{HARDENED} symbolic-ref --short HEAD")
        );
        assert_eq!(calls[0].cwd.as_deref(), Some(root.str()));
        assert_eq!(
            calls[0].env,
            [
                ("GIT_OPTIONAL_LOCKS", "0"),
                ("GIT_NO_LAZY_FETCH", "1"),
                ("GIT_ALLOW_PROTOCOL", "")
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
        );
    }

    #[test]
    fn runs_git_without_a_directory_when_none_is_known() {
        let system = FakeSystem::new([Some("true\n")]);
        assert!(Git::new(&system, None, 5.0).is_inside_work_tree());
        assert_eq!(system.calls()[0].cwd, None);
        assert!(!system.cache_dir().unwrap().exists());
    }

    #[test]
    fn is_inside_a_work_tree_only_when_git_says_true() {
        for (output, expected) in [
            (Some("true\n"), true),
            (Some("false\n"), false),
            (None, false),
        ] {
            let system = FakeSystem::new([output]);
            assert_eq!(
                Git::new(&system, None, 5.0).is_inside_work_tree(),
                expected,
                "{output:?}"
            );
        }
    }

    #[test]
    fn reuses_entries_in_memory() {
        let root = create_repository();
        let system = FakeSystem::new([Some("feature/cache\n")]);
        let git = Git::new(&system, Some(root.str()), 5.0);
        assert_eq!(git.run(COMMAND).as_deref(), Some("feature/cache"));
        fs::remove_dir_all(system.cache_dir().unwrap()).unwrap();
        assert_eq!(git.run(COMMAND).as_deref(), Some("feature/cache"));
        assert_eq!(system.calls().len(), 1);
    }

    #[test]
    fn reuses_persistent_entries_including_failures() {
        for output in [Some("feature/persisted"), None] {
            let root = create_repository();
            let system = FakeSystem::new([output]);
            for _ in 0..2 {
                assert_eq!(
                    run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
                    output
                );
            }
            assert_eq!(system.calls().len(), 1);
        }
    }

    #[test]
    fn stores_the_directory_once_and_keys_entries_by_command() {
        let root = create_repository();
        let system = FakeSystem::new([Some("a"), None]);
        run_fresh(&system, root.str(), 5.0, "first command");
        run_fresh(&system, root.str(), 5.0, "second command");

        let files = cache_files(&system);
        assert_eq!(files.len(), 1);
        let cache: Value = serde_json::from_slice(&fs::read(&files[0]).unwrap()).unwrap();
        assert_eq!(cache["version"], 1);
        assert_eq!(cache["cwd"], root.str());
        let entries = cache["entries"].as_object().unwrap();
        assert_eq!(
            entries.keys().collect::<Vec<_>>(),
            ["first command", "second command"]
        );
        // The original drops an entry that leaves a field out
        assert_eq!(entries["second command"].get("output"), Some(&Value::Null));
    }

    #[test]
    fn expires_entries_older_than_the_ttl() {
        let root = create_repository();
        let system = FakeSystem::new([Some("old"), Some("new")]);
        system.set_now(1000.0);
        assert_eq!(
            run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
            Some("old")
        );
        system.set_now(6000.0);
        assert_eq!(
            run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
            Some("old")
        );
        system.set_now(6001.0);
        assert_eq!(
            run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
            Some("new")
        );
    }

    #[test]
    fn gives_a_slow_command_a_full_ttl_from_when_it_finished() {
        for output in [Some("slow"), None] {
            let root = create_repository();
            let system = FakeSystem::new([output]);
            system.set_now(1000.0);
            system.set_run_duration(6000.0);
            let git = Git::new(&system, Some(root.str()), 5.0);
            assert_eq!(git.run(COMMAND).as_deref(), output);
            system.set_now(11_000.0);
            assert_eq!(git.run(COMMAND).as_deref(), output);
            assert_eq!(
                run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
                output
            );
            assert_eq!(system.calls().len(), 1);
        }
    }

    #[test]
    fn keeps_entries_when_the_ttl_is_zero() {
        let root = create_repository();
        let system = FakeSystem::new([Some("old")]);
        run_fresh(&system, root.str(), 0.0, COMMAND);
        system.set_now(600_000.0);
        assert_eq!(
            run_fresh(&system, root.str(), 0.0, COMMAND).as_deref(),
            Some("old")
        );
    }

    #[test]
    fn invalidates_entries_when_head_or_index_changes() {
        for file in [".git/HEAD", ".git/index"] {
            let root = create_repository();
            let system = FakeSystem::new([Some("old"), Some("new")]);
            assert_eq!(
                run_fresh(&system, root.str(), 60.0, COMMAND).as_deref(),
                Some("old")
            );
            set_mtime(&root.join(file), Duration::from_secs(1));
            assert_eq!(
                run_fresh(&system, root.str(), 60.0, COMMAND).as_deref(),
                Some("new"),
                "{file}"
            );
        }
    }

    #[test]
    fn follows_a_worktree_git_file() {
        let root = TempDir::new();
        let git_dir = root.join("main/.git/worktrees/feature");
        let worktree = root.join("feature");
        fs::create_dir_all(&git_dir).unwrap();
        fs::create_dir(&worktree).unwrap();
        fs::write(git_dir.join("HEAD"), "ref: refs/heads/feature\n").unwrap();
        fs::write(git_dir.join("index"), "").unwrap();
        for content in [
            format!("gitdir: {}\n", git_dir.display()),
            "GitDir:../main/./.git/worktrees/feature".into(),
        ] {
            fs::write(worktree.join(".git"), content).unwrap();
            assert_eq!(discover_git_dir(&worktree).as_deref(), Some(&*git_dir));
        }

        let system = FakeSystem::new([Some("old"), Some("new")]);
        let cwd = worktree.to_str().unwrap();
        assert_eq!(
            run_fresh(&system, cwd, 60.0, COMMAND).as_deref(),
            Some("old")
        );
        set_mtime(&git_dir.join("index"), Duration::from_secs(1));
        assert_eq!(
            run_fresh(&system, cwd, 60.0, COMMAND).as_deref(),
            Some("new")
        );
    }

    #[test]
    fn ignores_a_malformed_git_file_without_searching_further_up() {
        let root = create_repository();
        let nested = root.join("nested");
        fs::create_dir(&nested).unwrap();
        let planted = format!("gitdir:{}\nx\ny", " ".repeat(100_000));
        for content in [
            "not a gitfile\n",
            "gitdir:",
            "gitdir",
            "日本語日本語",
            &planted,
        ] {
            fs::write(nested.join(".git"), content).unwrap();
            assert_eq!(discover_git_dir(&nested), None);
        }
    }

    #[test]
    fn reads_a_cache_file_with_half_of_a_surrogate_pair() {
        let root = create_repository();
        let system = FakeSystem::new([Some("cached")]);
        run_fresh(&system, root.str(), 5.0, COMMAND);
        let path = &cache_files(&system)[0];
        let content = fs::read_to_string(path).unwrap();
        fs::write(path, content.replace("cached", "\\ud83d")).unwrap();
        assert_eq!(
            run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
            Some("\u{fffd}")
        );
    }

    #[test]
    fn runs_git_when_the_cache_file_is_unusable() {
        let other_directory = r#"{"version":1,"cwd":"/other","entries":{}}"#;
        let other_version = r#"{"version":2,"cwd":"CWD","entries":{}}"#;
        let missing_field = r#"{"version":1,"cwd":"CWD","entries":{"symbolic-ref --short HEAD":{"output":"old","createdAt":0}}}"#;
        let no_entries = r#"{"version":1,"cwd":"CWD","entries":null}"#;
        for content in [
            "{ malformed",
            "null",
            other_directory,
            other_version,
            missing_field,
            no_entries,
        ] {
            let root = create_repository();
            let system = FakeSystem::new([Some("old"), Some("new")]);
            run_fresh(&system, root.str(), 5.0, COMMAND);
            fs::write(&cache_files(&system)[0], content.replace("CWD", root.str())).unwrap();
            assert_eq!(
                run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
                Some("new"),
                "{content}"
            );
        }
    }

    #[test]
    fn leaves_no_temporary_file_when_the_cache_cannot_be_written() {
        let root = create_repository();
        let system = FakeSystem::new([Some("a"), Some("b")]);
        run_fresh(&system, root.str(), 5.0, COMMAND);
        let path = cache_files(&system).remove(0);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();

        assert_eq!(
            run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
            Some("b")
        );
        assert!(path.is_dir());
        assert_eq!(cache_files(&system), [path]);
    }

    #[test]
    fn keeps_separate_caches_for_directories_of_a_repository() {
        let root = create_repository();
        let subdirectory = root.join("src");
        fs::create_dir(&subdirectory).unwrap();
        let system = FakeSystem::new([Some("root"), Some("subdirectory")]);
        for _ in 0..2 {
            assert_eq!(
                run_fresh(&system, root.str(), 5.0, COMMAND).as_deref(),
                Some("root")
            );
            assert_eq!(
                run_fresh(&system, subdirectory.to_str().unwrap(), 5.0, COMMAND).as_deref(),
                Some("subdirectory")
            );
        }
        assert_eq!(system.calls().len(), 2);
    }

    #[test]
    fn does_not_start_git_outside_a_repository() {
        let root = TempDir::new();
        let system = FakeSystem::new([]);
        let git = Git::new(&system, Some(root.str()), 5.0);
        assert!(!git.is_inside_work_tree());
        assert_eq!(git.run("remote"), None);
        assert_eq!(system.calls().len(), 0);
    }

    #[test]
    fn starts_git_where_there_might_be_a_repository() {
        let start = |root: &TempDir, system: &FakeSystem| {
            assert!(Git::new(system, Some(root.str()), 5.0).is_inside_work_tree());
            assert_eq!(system.calls().len(), 1);
        };

        let mut system = FakeSystem::new([Some("true")]);
        system.set_env("GIT_DIR", "x");
        start(&TempDir::new(), &system);

        for (file, content) in [
            (".git", "not a gitfile\n"),
            ("HEAD", "ref: refs/heads/main\n"),
        ] {
            let root = TempDir::new();
            fs::write(root.join(file), content).unwrap();
            start(&root, &FakeSystem::new([Some("true")]));
        }
    }

    // The expected name is from Node:
    // createHash('sha256').update('/r/.git\0/r/src').digest('hex').slice(0, 16)
    #[test]
    fn names_the_cache_file_as_the_original_does() {
        assert_eq!(
            cache_path(Path::new("/c"), Path::new("/r/.git"), "/r/src"),
            Path::new("/c/git-cache/git-bd4a50b620c6a04f.json")
        );
    }

    #[test]
    fn counts_the_kinds_of_change() {
        for (output, staged, unstaged, untracked, has_conflicts) in [
            ("", 0, 0, 0, false),
            ("M  a", 1, 0, 0, false),
            (" M a", 0, 1, 0, false),
            ("MM a", 1, 1, 0, false),
            (" D a", 0, 1, 0, false),
            ("D  a", 1, 0, 0, false),
            ("T  a", 1, 0, 0, false),
            ("?? a", 0, 0, 1, false),
            ("UU a", 1, 1, 0, true),
            ("AU a", 1, 1, 0, true),
            ("DU a", 1, 1, 0, true),
            ("AA a", 1, 1, 0, true),
            ("UA a", 1, 1, 0, true),
            ("UD a", 1, 1, 0, true),
            ("DD a", 1, 1, 0, true),
            ("AD a", 1, 1, 0, false),
            // The old path isn't an entry
            ("R  new\0DUCK\0?? a\0", 1, 0, 1, false),
            ("C  new\0MOUSE\0 M a", 1, 1, 0, false),
            (" R new\0ANT\0?? a\0", 0, 1, 1, false),
            (" C new\0MOUSE\0", 0, 1, 0, false),
            ("M  a\0A  b\0 M c\0?? d\0?? e\0", 2, 1, 2, false),
        ] {
            let expected = FileStatus {
                staged,
                unstaged,
                untracked,
                has_conflicts,
            };
            assert_eq!(FileStatus::parse(output), expected, "{output:?}");
        }
    }

    #[test]
    fn reads_changed_lines() {
        for (output, insertions, deletions) in [
            ("", 0, 0),
            (" 1 file changed, 1 insertion(+), 1 deletion(-)", 1, 1),
            (
                " 3 files changed, 20 insertions(+), 14 deletions(-)",
                20,
                14,
            ),
            (" 1 file changed, 3 deletions(-)", 0, 3),
            (" 1 file changed, 2 insertions(+)", 2, 0),
            (" 1 file changed, 0 insertions(+), 0 deletions(-)", 0, 0),
        ] {
            let expected = LineChanges {
                insertions,
                deletions,
            };
            assert_eq!(LineChanges::parse(output), expected, "{output:?}");
        }
    }

    #[test]
    fn adds_changed_lines() {
        let added = Some(" 1 file changed, 2 insertions(+)");
        let expected = LineChanges {
            insertions: 4,
            deletions: 0,
        };
        for (staged, expected) in [(added, Some(expected)), (None, None)] {
            let system = FakeSystem::new([added, staged]);
            assert_eq!(Git::new(&system, None, 5.0).line_changes(), expected);
        }
    }

    #[test]
    fn tells_a_failure_from_no_changes_in_the_cache_too() {
        for (output, expected) in [(Some(""), Some(FileStatus::default())), (None, None)] {
            let root = create_repository();
            let system = FakeSystem::new([output]);
            for _ in 0..2 {
                let git = Git::new(&system, Some(root.str()), 5.0);
                assert_eq!(git.file_status(), expected);
                assert_eq!(git.file_status(), expected);
            }
            assert_eq!(system.calls().len(), 1);

            // The original must not take a failure for its own entry
            let content = fs::read(&cache_files(&system)[0]).unwrap();
            let cache: Value = serde_json::from_slice(&content).unwrap();
            let entries = cache["entries"].as_object().unwrap();
            let key = "status --porcelain -z";
            assert_eq!(entries.contains_key(key), expected.is_some());
        }
    }

    #[test]
    fn tries_again_after_a_failure_without_a_ttl() {
        let root = create_repository();
        let system = FakeSystem::new([None, Some("")]);
        for (now, expected) in [
            (0.0, None),
            (5000.0, None),
            (5001.0, Some(0)),
            (1e9, Some(0)),
        ] {
            system.set_now(now);
            let git = Git::new(&system, Some(root.str()), 0.0);
            assert_eq!(git.conflict_count(), expected, "{now}");
        }
        assert_eq!(system.calls().len(), 2);
    }

    #[test]
    fn counts_files_with_conflicts_once() {
        let root = create_repository();
        let paths = ["a b", "a  b", "tab\tname", "line\nname", " x", "x "];
        let output: String = paths
            .iter()
            .flat_map(|path| [1, 2, 3].map(|stage| format!("100644 x {stage}\t{path}\0")))
            .collect();
        let system = FakeSystem::new([Some(output.as_str())]);
        for _ in 0..2 {
            let git = Git::new(&system, Some(root.str()), 5.0);
            assert_eq!(git.conflict_count(), Some(paths.len()));
        }
        assert_eq!(
            system.commands(),
            [format!("{HARDENED} ls-files --unmerged -z")]
        );
        for (output, expected) in [(Some(""), Some(0)), (None, None)] {
            let system = FakeSystem::new([output]);
            assert_eq!(Git::new(&system, None, 5.0).conflict_count(), expected);
        }
    }

    #[test]
    fn keeps_the_user_of_a_remote_out_of_the_cache() {
        for (url, expected) in [
            ("https://me:secret@host/o/r.git\n", "https://host/o/r.git"),
            ("https://secret@host:8443/o/r@1", "https://host:8443/o/r@1"),
            ("https://me:se@cret@host", "https://host"),
            ("https://host/o@x/r", "https://host/o@x/r"),
            ("git@host:o/r.git", "git@host:o/r.git"),
        ] {
            let root = create_repository();
            let system = FakeSystem::new([Some(url)]);
            for _ in 0..2 {
                let git = Git::new(&system, Some(root.str()), 5.0);
                assert_eq!(git.remote_url("origin").as_deref(), Some(expected));
            }
            assert_eq!(system.calls().len(), 1);
        }
    }

    #[test]
    fn drops_the_user_that_the_original_cached() {
        let root = create_repository();
        let url = Some("https://host/o/r.git");
        let system = FakeSystem::new([url, Some("main")]);
        let git = || Git::new(&system, Some(root.str()), 5.0);
        git().remote_url("origin");
        let path = &cache_files(&system)[0];
        let content = fs::read_to_string(path).unwrap();
        fs::write(path, content.replace("host/", "me:secret@host/")).unwrap();
        assert!(fs::read_to_string(path).unwrap().contains("secret"));

        assert_eq!(git().remote_url("origin").as_deref(), url);
        git().run(COMMAND);
        assert!(!fs::read_to_string(path).unwrap().contains("secret"));
        assert_eq!(system.calls().len(), 2);
    }

    const HARDENED: &str =
        "git -c core.fsmonitor= -c safe.bareRepository=explicit -c diff.autoRefreshIndex=false";

    #[test]
    fn asks_for_filters_only_when_a_config_could_have_them() {
        for (file, content, has_filters) in [
            ("config", "[core]\n", false),
            ("config", "[FILTER \"x\"]\n", true),
            ("config.worktree", "[include]\n", true),
            ("config", "[x]\ny = \"a\\n\"\n", true),
        ] {
            let root = create_repository();
            fs::write(root.join(".git").join(file), content).unwrap();
            let system = FakeSystem::new([Some("a"), Some("b"), Some("c")]);
            let git = Git::new(&system, Some(root.str()), 5.0);
            git.run("status -z");
            git.run("diff --shortstat");
            let config = format!("{HARDENED} config --includes --show-scope -z --list");
            let status = format!("{HARDENED} status --ignore-submodules=dirty -z");
            let diff = format!(
                "{HARDENED} diff --no-ext-diff --no-textconv --ignore-submodules=dirty --shortstat"
            );
            let expected = if has_filters {
                vec![config, status, diff]
            } else {
                vec![status, diff]
            };
            assert_eq!(system.commands(), expected, "{file} {content}");
        }
    }

    #[test]
    fn finds_every_config_git_could_use() {
        let root = TempDir::new();
        let base = fs::canonicalize(&*root).unwrap();
        let find = |directory: &str| {
            let found = config_directories(&base.join(directory))?;
            let found = found.iter().filter(|path| path.starts_with(&base));
            let mut found: Vec<_> = found
                .map(|path| resolve(&base, path.to_str().unwrap()))
                .collect();
            found.sort();
            Some(found)
        };
        let paths = |names: &[&str]| Some(names.iter().map(|name| base.join(name)).collect());
        for directory in [
            "main/.git/worktrees/x",
            "main/.git/modules/m",
            "main/sub/.git",
            "main/sub/deep",
            "x",
            "bad",
        ] {
            fs::create_dir_all(base.join(directory)).unwrap();
        }
        fs::write(base.join("main/.git/worktrees/x/commondir"), "../..\n").unwrap();
        fs::write(base.join("main/.git/modules/m/HEAD"), "").unwrap();
        fs::write(base.join("x/.git"), "gitdir: ../main/.git/worktrees/x\n").unwrap();

        assert_eq!(find("main"), paths(&["main/.git"]));
        // Git passes over the empty .git in between
        assert_eq!(
            find("main/sub/deep"),
            paths(&["main/.git", "main/sub/.git"])
        );
        assert_eq!(find("x"), paths(&["main/.git", "main/.git/worktrees/x"]));
        assert_eq!(
            find("main/.git/modules/m"),
            paths(&["main/.git", "main/.git/modules/m"])
        );
        for content in [&b"gitdir:x"[..], b"gitdir: \xff"] {
            fs::write(base.join("bad/.git"), content).unwrap();
            assert_eq!(find("bad"), None);
        }
    }

    #[test]
    fn asks_git_about_a_config_too_long_to_read() {
        let root = create_repository();
        let config = fs::File::create(root.join(".git/config")).unwrap();
        for (length, expected) in [
            (repository_file::MAX_BYTES, false),
            (repository_file::MAX_BYTES + 1, true),
        ] {
            config.set_len(length).unwrap();
            assert_eq!(may_define_filters(&root.join(".git")), expected);
        }
    }

    #[test]
    fn turns_filters_off_with_versions_of_git_that_have_no_scopes() {
        let root = create_repository();
        fs::write(root.join(".git/config"), "[filter \"x\"]\n").unwrap();
        let filter = Some("filter.x.clean\nrun\0");
        let system = FakeSystem::new([None, filter, None, Some("ok")]);
        assert_eq!(
            Git::new(&system, Some(root.str()), 5.0)
                .run("status")
                .as_deref(),
            Some("ok")
        );
        assert_eq!(
            system.commands()[3],
            format!(
                "{HARDENED} -c filter.x.clean= -c filter.x.smudge= -c filter.x.process= -c filter.x.required=false status --ignore-submodules=dirty"
            )
        );

        // Not run at all when the config can't be read
        let system = FakeSystem::new([None, None]);
        let git = Git::new(&system, Some(root.str()), 0.0);
        assert_eq!(git.execute(&["status"]), None);
        assert_eq!(system.calls().len(), 2);
    }

    /// Runs the real git in a repository whose config asks for programs, with none
    /// of the user's config.
    #[cfg(unix)]
    mod with_real_git {
        use std::process::Command;
        use std::time::SystemTime;

        use super::*;
        use crate::http::{Request, Response};
        use crate::system::{RealSystem, RunError};

        struct Isolated<'a> {
            root: &'a TempDir,
        }

        impl System for Isolated<'_> {
            fn start_self(&self, _: &[&str]) -> bool {
                false
            }

            fn run_bytes(&self, invocation: &Invocation) -> Result<Vec<u8>, RunError> {
                let config = self.root.join("global");
                let mut env = invocation.env.to_vec();
                env.push(("GIT_CONFIG_GLOBAL", config.to_str().unwrap()));
                env.push(("GIT_CONFIG_NOSYSTEM", "1"));
                // As if inherited: a file without the repository's filters
                env.push(("GIT_CONFIG", config.to_str().unwrap()));
                RealSystem.run_bytes(&Invocation {
                    env: &env,
                    ..*invocation
                })
            }
            fn http_get(&self, _: &Request) -> Option<Response> {
                None
            }
            fn now_ms(&self) -> f64 {
                0.0
            }
            fn home_dir(&self) -> Option<PathBuf> {
                Some(self.root.to_path_buf())
            }
            fn username(&self) -> Option<String> {
                None
            }
            fn is_macos(&self) -> bool {
                false
            }
            fn env(&self, _: &str) -> Option<String> {
                None
            }
        }

        /// Git without this port's hardening.
        fn plain_git(root: &TempDir, cwd: &Path, args: &[&str]) {
            Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(args)
                .current_dir(cwd)
                .env("GIT_CONFIG_GLOBAL", root.join("global"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
        }

        /// A repository in `<root>/repo` with a committed file that looks changed.
        fn create(attributes: &str, config: &[(&str, &str)]) -> (TempDir, PathBuf) {
            let root = TempDir::new();
            let repo = root.join("repo");
            fs::create_dir(&repo).unwrap();
            fs::write(
                root.join("global"),
                "[filter \"upper\"]\nclean = tr a-z A-Z\n",
            )
            .unwrap();
            plain_git(&root, &repo, &["init", "-q"]);
            fs::write(repo.join(".gitattributes"), attributes).unwrap();
            fs::write(repo.join("f"), "hi\n").unwrap();
            plain_git(&root, &repo, &["add", "."]);
            plain_git(&root, &repo, &["commit", "-qm", "init"]);
            for (key, value) in config {
                let value = value.replace("RAN", root.join("ran").to_str().unwrap());
                plain_git(&root, &repo, &["config", key, &value]);
            }
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
            set_mtime(&repo.join("f"), now.unwrap() + Duration::from_secs(60));
            (root, repo)
        }

        fn execute(root: &TempDir, cwd: &Path, command: &[&str]) -> Option<String> {
            let system = Isolated { root };
            let output = Git::new(&system, cwd.to_str(), 0.0).execute(command)?;
            Some(String::from_utf8(output).unwrap())
        }

        const STATUS: [&str; 3] = ["status", "--porcelain", "-z"];

        #[test]
        fn does_not_run_programs_from_the_repository() {
            for (attributes, config) in [
                ("", [("core.fsmonitor", "touch 'RAN'; false"), ("x.y", "")]),
                (
                    "* filter=evil",
                    [("filter.evil.clean", "touch 'RAN'; cat"), ("x.y", "")],
                ),
                (
                    "* diff=evil",
                    [
                        ("diff.evil.command", "touch 'RAN'"),
                        ("diff.evil.textconv", "touch 'RAN'; cat"),
                    ],
                ),
            ] {
                let (root, repo) = create(attributes, &config);
                if attributes.contains("diff") {
                    fs::write(repo.join("f"), "changed\n").unwrap();
                }
                for command in [
                    &STATUS[..],
                    &["diff", "--shortstat"],
                    &["diff"],
                    &["ls-files"],
                ] {
                    assert!(execute(&root, &repo, command).is_some(), "{command:?}");
                }
                assert!(!root.join("ran").exists(), "{config:?}");
                // The setup would work on git itself
                plain_git(&root, &repo, &["diff"]);
                assert!(root.join("ran").exists(), "{config:?}");
            }
        }

        #[test]
        fn does_not_run_the_hook_for_a_written_index() {
            use std::os::unix::fs::PermissionsExt;

            let (root, repo) = create("", &[]);
            let ran = root.join("ran");
            let hook = repo.join(".git/hooks/post-index-change");
            fs::create_dir_all(hook.parent().unwrap()).unwrap();
            fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", ran.display())).unwrap();
            fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
            for command in [&STATUS[..], &["diff", "--shortstat"]] {
                assert_eq!(execute(&root, &repo, command).as_deref(), Some(""));
                assert!(!ran.exists(), "{command:?}");
            }
            plain_git(&root, &repo, &["diff", "--shortstat"]);
            assert!(ran.exists());
        }

        #[test]
        fn does_not_run_filters_from_included_files() {
            let (root, repo) = create("* filter=evil", &[("include.path", "extra")]);
            let ran = root.join("ran");
            let filter = format!(
                "[filter \"evil\"]\nclean = \"touch '{}'; cat\"\n",
                ran.display()
            );
            fs::write(repo.join(".git/extra"), filter).unwrap();
            assert!(execute(&root, &repo, &STATUS).is_some());
            assert!(!ran.exists());
            plain_git(&root, &repo, &STATUS);
            assert!(ran.exists());
        }

        #[test]
        fn runs_the_users_own_filters() {
            // An include makes it look for filters, and find only the user's
            let (root, repo) = create("f filter=upper", &[("include.path", "none")]);
            // Without the filter, "hi" would differ from the committed "HI"
            assert_eq!(execute(&root, &repo, &STATUS).as_deref(), Some(""));
        }

        #[test]
        fn runs_no_command_when_a_filter_cannot_be_turned_off() {
            let filter = [("filter.a=b.clean", "touch 'RAN'; cat")];
            let (root, repo) = create("* filter=a=b", &filter);
            assert_eq!(execute(&root, &repo, &STATUS), None);
            assert!(!root.join("ran").exists());
        }

        #[test]
        fn runs_no_command_when_the_config_of_a_worktree_is_too_long_to_read() {
            let (root, repo) = create("* filter=evil", &[("extensions.worktreeConfig", "true")]);
            let ran = root.join("ran");
            let long = "x".repeat(1100 * 1024);
            let filter = format!(
                "[filter \"evil\"]\nclean = \"touch '{}'; cat\"\nx = {long}\n",
                ran.display()
            );
            fs::write(repo.join(".git/config.worktree"), filter).unwrap();
            fs::write(repo.join(".git/x"), "").unwrap();
            assert_eq!(execute(&root, &repo, &STATUS), None);
            assert!(!ran.exists());
            plain_git(&root, &repo, &STATUS);
            assert!(ran.exists());
        }

        const EVIL: [(&str, &str); 1] = [("filter.evil.clean", "touch 'RAN'; cat")];

        #[test]
        fn finds_the_filters_of_the_repository_git_uses() {
            // Through a link from outside, and past a .git that isn't valid
            let (root, repo) = create("* filter=evil", &EVIL);
            fs::create_dir_all(repo.join("sub/.git")).unwrap();
            std::os::unix::fs::symlink(repo.join("sub"), root.join("link")).unwrap();
            for directory in [root.join("link"), repo.join("sub")] {
                assert!(execute(&root, &directory, &STATUS).is_some());
                assert!(!root.join("ran").exists(), "{directory:?}");
            }
            plain_git(&root, &root.join("link"), &STATUS);
            assert!(root.join("ran").exists());
        }

        #[test]
        fn runs_no_command_with_a_filter_name_it_cannot_repeat() {
            for (section, attributes) in [
                (&b"[filter \"\"]"[..], &b"* filter="[..]),
                (b"[filter \"\xff\"]", b"* filter=\xff"),
            ] {
                let (root, repo) = create("", &[]);
                let ran = root.join("ran");
                let command = format!("\nclean = \"touch '{}'; cat\"\n", ran.display());
                fs::write(repo.join(".gitattributes"), attributes).unwrap();
                let config = [section, command.as_bytes()].concat();
                fs::write(repo.join(".git/config"), config).unwrap();
                assert_eq!(execute(&root, &repo, &STATUS), None);
                assert!(!ran.exists());
                plain_git(&root, &repo, &STATUS);
                assert!(ran.exists());
            }
        }

        #[test]
        fn does_not_wait_for_pipes() {
            for pipe in [".git", "repo/a/.git/config", "repo/a/.git/commondir"] {
                let (root, repo) = create("", &[]);
                fs::write(repo.join("f"), "changed\n").unwrap();
                // Git passes over the .git here, which isn't valid
                let directory = repo.join("a");
                fs::create_dir_all(directory.join(".git")).unwrap();
                let made = Command::new("mkfifo").arg(root.join(pipe)).status();
                assert!(made.unwrap().success());

                // On a thread, so that waiting fails the test
                let (sender, receiver) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = sender.send(execute(&root, &directory, &STATUS));
                });
                let output = receiver.recv_timeout(Duration::from_secs(20));
                assert_eq!(output.unwrap().as_deref(), Some(" M f\0"), "{pipe}");
            }
        }

        #[test]
        fn does_not_fetch_missing_objects() {
            let config = [
                ("remote.origin.url", "."),
                ("remote.origin.promisor", "true"),
                ("remote.origin.uploadpack", "touch 'RAN'; false"),
            ];
            let (root, repo) = create("", &config);
            // The committed "hi\n"
            fs::remove_file(repo.join(".git/objects/45/b983be36b73c0788dc9cbcb76cbb80fc7bb057"))
                .unwrap();
            fs::write(repo.join("f"), "changed\n").unwrap();
            execute(&root, &repo, &["diff", "--shortstat"]);
            assert!(!root.join("ran").exists());
            plain_git(&root, &repo, &["diff", "--shortstat"]);
            assert!(root.join("ran").exists());
        }

        #[test]
        fn does_not_use_a_bare_repository_above() {
            let (root, repo) = create("", &[]);
            let bare = repo.join("bare.git");
            plain_git(&root, &repo, &["init", "-q", "--bare", "bare.git"]);
            fs::remove_dir_all(repo.join(".git")).unwrap();
            assert_eq!(execute(&root, &bare.join("refs"), &STATUS), None);
        }
    }
}
