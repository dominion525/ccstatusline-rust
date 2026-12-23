//! Runs git and caches what it prints, in the cache files the original uses.

mod hardening;

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use self::hardening::{filter_overrides, parse_filters};
use crate::js;
use crate::json;
use crate::node::{self, mtime_ms, resolve};
use crate::system::{Invocation, System};

/// Keeps read-only commands from taking .git/index.lock. Older versions of git
/// don't know the --no-optional-locks flag.
const ENV: [(&str, &str); 1] = [("GIT_OPTIONAL_LOCKS", "0")];

const CACHE_VERSION: u8 = 1;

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

    pub fn is_inside_work_tree(&self) -> bool {
        self.run("rev-parse --is-inside-work-tree").as_deref() == Some("true")
    }

    pub fn short_sha(&self) -> Option<String> {
        self.run("rev-parse --short HEAD")
    }

    /// The output of a space-separated git command, without trailing
    /// whitespace. `None` when it fails or prints nothing.
    pub fn run(&self, command: &str) -> Option<String> {
        let repository = self.repository();
        if repository.is_none()
            && self
                .cwd
                .is_some_and(|cwd| self.is_definitely_outside_repository(cwd))
        {
            return None;
        }

        let now = self.system.now_ms();
        if let Some(entry) = self.memory.borrow().get(command)
            && self.is_fresh(entry, repository.as_ref(), now)
        {
            return entry.output.clone();
        }
        if let Some(entry) = self.read_cached(repository.as_ref(), command, now) {
            let output = entry.output.clone();
            self.memory.borrow_mut().insert(command.to_owned(), entry);
            return output;
        }

        let args: Vec<&str> = command.split_ascii_whitespace().collect();
        let output = self
            .execute(&args)
            .map(|output| js::trim_end(&output).to_owned())
            .filter(|output| !output.is_empty());

        // Stamped after the run, so a command slower than the TTL is still
        // reused for the full TTL
        let entry = CacheEntry {
            output: output.clone(),
            created_at: self.system.now_ms(),
            head_mtime_ms: repository.as_ref().and_then(|r| r.head_mtime_ms),
            index_mtime_ms: repository.as_ref().and_then(|r| r.index_mtime_ms),
        };
        if let (Some(repository), Some(cwd)) = (&repository, self.cwd) {
            write_cached(&repository.cache_path, cwd, command, entry.clone());
        }
        self.memory.borrow_mut().insert(command.to_owned(), entry);
        output
    }

    /// Runs git so that it doesn't start programs the repository's config names.
    /// `None` when it fails, or when that can't be prevented.
    fn execute(&self, command: &[&str]) -> Option<String> {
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
        self.start(&args, None)
    }

    fn start(&self, args: &[&str], empty_exit_code: Option<i32>) -> Option<String> {
        let args = [&hardening::ARGS, args].concat();
        let invocation = Invocation {
            env: &ENV,
            cwd: self.cwd,
            empty_exit_code,
            ..Invocation::new("git", &args)
        };
        self.system.run(&invocation).ok()
    }

    /// The arguments that turn off the repository's own filters, or `None` when that
    /// isn't possible.
    fn filter_overrides(&self) -> Option<Vec<String>> {
        let current = || std::env::current_dir().unwrap_or_default();
        let start = self.cwd.and_then(existing_directory);
        let start = start.unwrap_or_else(current);
        // Without a .git, git could only find a bare repository, which it refuses
        let git_dir = discover_git_dir(&start).filter(|dir| may_define_filters(dir));
        let Some(git_dir) = git_dir else {
            return Some(Vec::new());
        };

        let mut ancestors = start.ancestors();
        let work_tree = ancestors.find(|directory| directory.join(".git").exists());
        let work_tree = work_tree.unwrap_or(&start);
        if let Some(output) = self.read_filters(&["--includes", "--show-scope"]) {
            return filter_overrides(&parse_filters(&output, true), work_tree);
        }
        // git before 2.26 has no --show-scope, and --worktree is newer than --local,
        // which covers it where it's missing
        let local = self.read_filters(&["--local", "--includes"])?;
        let worktree = self.read_filters(&["--worktree", "--includes"]);
        // Any other reason must not pass for having no filters
        if worktree.is_none() && fs::symlink_metadata(git_dir.join("config.worktree")).is_ok() {
            return None;
        }
        let worktree = worktree.unwrap_or_default();
        let mut entries = parse_filters(&local, false);
        entries.extend(parse_filters(&worktree, false));
        filter_overrides(&entries, work_tree)
    }

    fn read_filters(&self, options: &[&str]) -> Option<String> {
        const NO_MATCH: i32 = 1;
        let args = [&["config"], options, &["-z", "--get-regexp", r"^filter\."]];
        self.start(&args.concat(), Some(NO_MATCH))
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
        let overrides = ["GIT_DIR", "GIT_WORK_TREE", "GIT_COMMON_DIR"];
        if overrides.iter().any(|name| self.system.has_env(name)) {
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

    fn is_fresh(&self, entry: &CacheEntry, repository: Option<&Repository>, now: f64) -> bool {
        repository.is_none_or(|repository| {
            entry.head_mtime_ms == repository.head_mtime_ms
                && entry.index_mtime_ms == repository.index_mtime_ms
        }) && (self.cache_ttl_ms == 0.0 || now - entry.created_at <= self.cache_ttl_ms)
    }

    fn read_cached(
        &self,
        repository: Option<&Repository>,
        command: &str,
        now: f64,
    ) -> Option<CacheEntry> {
        read_entries(&repository?.cache_path, self.cwd?)?
            .remove(command)
            .filter(|entry| self.is_fresh(entry, repository, now))
    }
}

/// Whether the repository's config files could define a filter, maybe through an
/// include. Reading them is far cheaper than asking git, and most have none.
fn may_define_filters(git_dir: &Path) -> bool {
    let read = |path: PathBuf| node::read_text(&path).unwrap_or_default();
    let common_dir = read(git_dir.join("commondir"));
    let common_dir = js::trim(&common_dir);
    let mut directories = vec![git_dir.to_path_buf()];
    if !common_dir.is_empty() {
        directories.push(resolve(git_dir, common_dir));
    }
    directories.iter().any(|directory| {
        ["config", "config.worktree"].iter().any(|name| {
            let config = read(directory.join(name)).to_ascii_lowercase();
            config.contains("filter") || config.contains("include")
        })
    })
}

/// One file per repository and directory, since some outputs depend on both.
fn cache_path(cache_dir: &Path, git_dir: &Path, cwd: &str) -> PathBuf {
    let hash = node::sha256_hex(&format!("{}\0{cwd}", git_dir.display()), 16);
    cache_dir.join("git-cache").join(format!("git-{hash}.json"))
}

/// The entries cached for `cwd`, or `None` when the file is missing, malformed
/// or for another directory.
fn read_entries(path: &Path, cwd: &str) -> Option<BTreeMap<String, CacheEntry>> {
    let mut cache = json::parse(&String::from_utf8_lossy(&fs::read(path).ok()?)).ok()?;
    if cache["version"].as_f64() != Some(f64::from(CACHE_VERSION)) || cache["cwd"] != cwd {
        return None;
    }
    let Value::Object(entries) = cache["entries"].take() else {
        return None;
    };
    Some(
        entries
            .into_iter()
            .filter_map(|(command, entry)| Some((command, serde_json::from_value(entry).ok()?)))
            .collect(),
    )
}

/// Adds an entry to the cache file. Failing to only costs a cache miss.
fn write_cached(path: &Path, cwd: &str, command: &str, entry: CacheEntry) {
    let mut entries = read_entries(path, cwd).unwrap_or_default();
    entries.insert(command.to_owned(), entry);
    let content = json!({ "version": CACHE_VERSION, "cwd": cwd, "entries": entries }).to_string();

    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let written = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&temporary, content))
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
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
        let git_path = directory.join(OsStr::new(".git"));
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
    let content = fs::read(path).ok()?;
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

/// Ported from src/utils/__tests__/git.test.ts and git-hardening-exec.test.ts. The
/// tests for reading status and diff belong to widgets this port doesn't have yet,
/// and those for finding git.exe to Windows.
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
            "git -c core.fsmonitor= -c safe.bareRepository=explicit symbolic-ref --short HEAD"
        );
        assert_eq!(calls[0].cwd.as_deref(), Some(root.str()));
        assert_eq!(
            calls[0].env,
            [("GIT_OPTIONAL_LOCKS".to_owned(), "0".to_owned())]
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

    const HARDENED: &str = "git -c core.fsmonitor= -c safe.bareRepository=explicit";

    #[test]
    fn asks_for_filters_only_when_a_config_could_have_them() {
        for (file, content, has_filters) in [
            ("config", "[core]\n", false),
            ("config", "[FILTER \"x\"]\n", true),
            ("config.worktree", "[include]\n", true),
        ] {
            let root = create_repository();
            fs::write(root.join(".git").join(file), content).unwrap();
            let system = FakeSystem::new([Some("a"), Some("b"), Some("c")]);
            let git = Git::new(&system, Some(root.str()), 5.0);
            git.run("status -z");
            git.run("diff --shortstat");
            let config =
                format!("{HARDENED} config --includes --show-scope -z --get-regexp ^filter\\.");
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
    fn reads_the_config_shared_by_worktrees() {
        let root = TempDir::new();
        let git_dir = root.join("main/.git/worktrees/x");
        fs::create_dir_all(&git_dir).unwrap();
        assert!(!may_define_filters(&git_dir));
        fs::write(git_dir.join("commondir"), "../..\n").unwrap();
        fs::write(root.join("main/.git/config"), "[filter \"x\"]\n").unwrap();
        assert!(may_define_filters(&git_dir));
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
            fn run(&self, invocation: &Invocation) -> Result<String, RunError> {
                let config = self.root.join("global");
                let mut env = invocation.env.to_vec();
                env.push(("GIT_CONFIG_GLOBAL", config.to_str().unwrap()));
                env.push(("GIT_CONFIG_NOSYSTEM", "1"));
                RealSystem.run(&Invocation {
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
            Git::new(&system, cwd.to_str(), 0.0).execute(command)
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
