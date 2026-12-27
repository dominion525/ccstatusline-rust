//! Compares this port with what the original printed for the same settings and
//! input, recorded by scripts/record_parity.rb.
//! It was recorded on macOS. The programs that stand in for others are shell
//! scripts, so Windows skips the cases that need them.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Deserialize)]
struct Recording {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    /// As text when a string. Without any, there is no file.
    #[serde(default)]
    settings: Value,
    /// The names and contents of the file, unless it is as it was, and its backups.
    /// Also those of Claude Code's settings.
    #[serde(default)]
    saved: Vec<[String; 2]>,
    input: String,
    /// Whether there is a stand-in for jj, or "installed" for jj itself.
    jj: Value,
    transcript: Option<String>,
    /// By their paths in the home directory.
    #[serde(default)]
    files: BTreeMap<String, File>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    args: Vec<String>,
    /// The script that stands in for macOS's `security`.
    security: Option<String>,
    /// Those that stand in for `gh`, `glab` and `ssh`, which fail without one.
    #[serde(default)]
    tools: BTreeMap<String, String>,
    stdout: String,
    success: bool,
    /// The arguments of each call of `security`.
    security_calls: Vec<String>,
    /// The usage locks left behind, with their contents.
    locks: Vec<[String; 2]>,
    /// The logs of used skills, if there are any.
    #[serde(default)]
    skills: Vec<[String; 2]>,
    /// What looking for a review did, in a case with tools.
    #[serde(default)]
    review: Review,
}

#[derive(Deserialize, Default, Debug, PartialEq)]
struct Review {
    /// The calls of the tools, with how much config they pass on to git.
    calls: Vec<String>,
    /// The files left behind, by their extensions.
    files: Vec<[String; 2]>,
}

#[derive(Deserialize)]
struct File {
    content: String,
    /// In seconds, negative for a date ahead of now.
    age: i64,
}

/// What a run of the port did, in the order a case records it.
type Outcome = (
    String,
    bool,
    Vec<String>,
    Vec<[String; 2]>,
    Vec<[String; 2]>,
    Review,
    Vec<[String; 2]>,
);

#[test]
fn matches_the_original() {
    let recording: Recording =
        serde_json::from_str(include_str!("fixtures/parity.json")).expect("valid fixture");
    assert!(!recording.cases.is_empty());

    let directory =
        std::env::temp_dir().join(format!("ccstatusline-rust-parity-{}", std::process::id()));
    fs::create_dir_all(&directory).unwrap();
    let directory = plain(directory);
    let root = inside(&directory, "root");
    fs::create_dir(&root).unwrap();
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/repositories.sh"
    );
    let built = isolated(Command::new("sh").arg(script).arg(&root))
        // Git Bash would change URLs that look like paths
        .env("MSYS_NO_PATHCONV", "1")
        .status()
        .unwrap();
    assert!(built.success());
    // git prints paths with their links resolved
    let real_root = plain(root.canonicalize().unwrap());

    let count = recording.cases.len();
    let has_jj = Command::new("jj").arg("--version").output().is_ok();
    let is_skipped = |case: &Case| {
        (case.jj == "installed" && !has_jj)
            || (cfg!(windows) && (needs_shell(case) || needs_unix_files(case)))
    };
    let skipped = recording
        .cases
        .iter()
        .filter(|case| is_skipped(case))
        .count();
    // The cases share only the repositories, which they don't change
    let next = AtomicUsize::new(0);
    let mismatches = Mutex::new(BTreeMap::new());
    let compare_cases = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(case) = recording.cases.get(index) else {
                return;
            };
            // Only macOS has the keychain
            if (case.security.is_some() && !cfg!(target_os = "macos")) || is_skipped(case) {
                continue;
            }
            // A home per case, so that none reads what another cached
            let home = inside(&directory, &format!("home{index}"));
            fs::create_dir(&home).unwrap();
            if let Some(mismatch) = compare(case, &root, &real_root, &home) {
                mismatches.lock().unwrap().insert(index, mismatch);
            }
        }
    };
    // Each case runs several programs, some with a time limit
    let threads = thread::available_parallelism().map_or(1, |count| count.get().div_ceil(2));
    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(compare_cases);
        }
    });
    let mismatches: Vec<_> = mismatches.into_inner().unwrap().into_values().collect();
    let removed = fs::remove_dir_all(&directory);
    // Windows keeps what a program started by a render still has open
    if !cfg!(windows) {
        removed.unwrap();
    }

    println!("{} cases compared", count - skipped);
    if skipped > 0 {
        println!("{skipped} cases skipped, as they need jj, a shell or files of Unix");
    }
    assert!(
        mismatches.is_empty(),
        "{} of {count} cases differ:\n{}",
        mismatches.len(),
        mismatches.join("\n")
    );
}

/// Windows takes slashes too, which need no escapes in JSON. Its short names, as of
/// the temporary directory, are written out.
fn plain(path: PathBuf) -> PathBuf {
    if !cfg!(windows) {
        return path;
    }
    let path = path.canonicalize().unwrap();
    let path = path.to_str().unwrap().trim_start_matches(r"\\?\");
    path.replace('\\', "/").into()
}

/// `join` would add a backslash on Windows, which needs an escape in JSON.
fn inside(directory: &Path, name: &str) -> PathBuf {
    format!("{}/{name}", directory.display()).into()
}

fn needs_shell(case: &Case) -> bool {
    let runs_commands = case.settings.to_string().contains("custom-command");
    runs_commands || case.jj != false || case.security.is_some() || !case.tools.is_empty()
}

/// Windows has no such file names, copies the link in `changes`, and tells a missing
/// file from one below a file differently.
fn needs_unix_files(case: &Case) -> bool {
    [
        "claude-status asked for by a file",
        "features in {\"cwd\":\"{home}/project/.claude/settings.json\"}",
        "git diff beside git status in changes",
        "git diff in changes",
        "git diff in changes/sub",
        "git-conflicts in conflict-names",
        "git-root-dir in root back\\slash",
    ]
    .contains(&case.name.as_str())
}

/// What differs, if anything does.
fn compare(case: &Case, root: &Path, real_root: &Path, home: &Path) -> Option<String> {
    let mut stdout = case.stdout.clone();
    if cfg!(windows) {
        // Before the drive
        stdout = stdout.replace("://file{root}", "://file/{root}");
    }
    let mut original: Outcome = (
        stdout.replace("{root}", real_root.to_str().unwrap()),
        case.success,
        case.security_calls.clone(),
        case.locks.clone(),
        case.skills.clone(),
        Review {
            calls: (case.review.calls.iter())
                .map(|call| call.replace("{root}", root.to_str().unwrap()))
                .collect(),
            files: case.review.files.clone(),
        },
        case.saved.clone(),
    );
    // The original asks ssh twice in a row
    original.5.calls.dedup();
    if !cfg!(target_os = "macos") {
        original.2.clear();
    }
    drop_repeated_lookup(&mut original.2);
    let port = run(case, root, home);
    (port != original).then(|| {
        format!(
            "{}\n  original: {original:?}\n  port:     {port:?}",
            case.name
        )
    })
}

/// Claude Code's directory in the caches is a path of the system's own form, in a
/// JSON string or in one within another.
fn with_native_directories(text: &str, home: &Path) -> String {
    if !cfg!(windows) {
        return text.to_owned();
    }
    let directory = |separator: &str| {
        let home = home.to_str().unwrap().replace('/', separator);
        format!("{home}{separator}.claude")
    };
    let (once, twice) = (directory(r"\\"), directory(r"\\\\"));
    text.replace(r#"\"{home}/.claude\""#, &format!(r#"\"{twice}\""#))
        .replace(r#""{home}/.claude""#, &format!(r#""{once}""#))
        .replace(r##""{home}/.claude#"##, &format!(r##""{once}#"##))
}

/// Fills in what scripts/record_parity.rb left for each run.
fn at_run_time(text: &str, root: &Path, home: &Path) -> String {
    let exact_now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = exact_now.as_secs() as i64;
    let text = with_native_directories(text, home);
    let text = text
        .replace("{root}", root.to_str().unwrap())
        .replace("{home}", home.to_str().unwrap());
    // Names of Claude Code's directories are made of the system's own paths
    let native = |text: &str| match text.strip_prefix(home.to_str().unwrap()) {
        Some(_) if cfg!(windows) => text.replace('/', "\\"),
        _ => text.to_owned(),
    };
    let text = fill(&text, "{sha16:", "}", |text| sha256_hex(&native(text), 8));
    let text = fill(&text, "{sha8:", "}", |text| sha256_hex(text, 4));
    let time = |offset: &str| now + offset.parse::<i64>().unwrap();
    let text = fill(&text, "\"{now", "}\"", |offset| time(offset).to_string());
    let text = fill(&text, "{day", "}", |offset| {
        iso_8601(time(offset))[..10].to_owned()
    });
    let text = fill(&text, "{iso", "}", |offset| iso_8601(time(offset)));
    // Most of a second later, so that starting up doesn't change how many
    // whole seconds are left
    let later = exact_now + Duration::from_millis(900);
    let (seconds, ms) = (later.as_secs() as i64, later.subsec_millis());
    let time = |offset: &str| seconds + offset.parse::<i64>().unwrap();
    let text = fill(&text, "\"{until", "}\"", |offset| {
        format!("{}.{ms:03}", time(offset))
    });
    fill(&text, "{utc", "}", |offset| {
        iso_8601(time(offset)).replace('Z', &format!(".{ms:03}Z"))
    })
}

fn fill(text: &str, start: &str, end: &str, value: impl Fn(&str) -> String) -> String {
    let mut parts = text.split(start);
    let mut result = parts.next().unwrap().to_owned();
    for part in parts {
        let (argument, rest) = part.split_once(end).unwrap();
        result += &value(argument);
        result += rest;
    }
    result
}

fn sha256_hex(text: &str, bytes: usize) -> String {
    let digest = Sha256::digest(text);
    digest[..bytes].iter().map(|b| format!("{b:02x}")).collect()
}

fn iso_8601(seconds: i64) -> String {
    // Days counted from a January 1st, through whole years
    let mut days = seconds / 86_400;
    let mut year = 1970;
    let is_leap = |year: i64| year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    while days >= 365 + i64::from(is_leap(year)) {
        days -= 365 + i64::from(is_leap(year));
        year += 1;
    }
    let february = 28 + i64::from(is_leap(year));
    let mut month = 1;
    for length in [31, february, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31] {
        if days < length {
            break;
        }
        days -= length;
        month += 1;
    }
    let (hour, minute, second) = (seconds / 3600 % 24, seconds / 60 % 60, seconds % 60);
    format!(
        "{year}-{month:02}-{:02}T{hour:02}:{minute:02}:{second:02}Z",
        days + 1
    )
}

/// Keeps the user's own git config out.
fn isolated(command: &mut Command) -> &mut Command {
    command
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
}

/// A program that stands in for `security`, so that no test reads the user's
/// keychain, or for one that would use the network. It logs its arguments.
fn write_stub(directory: &Path, program: &str, script: &str) {
    if cfg!(windows) {
        return;
    }
    let path = directory.join(program);
    let log = format!(r#"echo "$*" >> "$HOME/{program}.log""#);
    fs::write(&path, format!("#!/bin/sh\n{log}\n{script}\n")).unwrap();
    let made_executable = Command::new("chmod").arg("+x").arg(&path).status().unwrap();
    assert!(made_executable.success());
}

fn username() -> String {
    let output = Command::new("id").arg("-un").output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn security_calls(home: &Path) -> Vec<String> {
    let Ok(log) = fs::read_to_string(home.join("security.log")) else {
        return Vec::new();
    };
    let account = format!(" -a {} ", username());
    log.lines()
        .map(|line| without_service_hash(&line.replace(&account, " -a {user} ")))
        .collect()
}

/// The original looks for the login again for a forecast. This port reuses what
/// it found.
fn drop_repeated_lookup(calls: &mut Vec<String>) {
    let (first, second) = calls.split_at(calls.len() / 2);
    if first == second {
        calls.truncate(first.len());
    }
}

/// Drops the hash that ends a keychain service, as it differs with the home
/// directory.
fn without_service_hash(text: &str) -> String {
    const SERVICE: &str = "Claude Code-credentials-";
    if let Some((before, after)) = text.split_once(SERVICE) {
        let rest = after.trim_start_matches(|c: char| c.is_ascii_hexdigit());
        if after.len() - rest.len() == 8 {
            return format!("{before}{SERVICE}H{rest}");
        }
    }
    text.to_owned()
}

fn locks(home: &Path) -> Vec<[String; 2]> {
    let Ok(entries) = fs::read_dir(home.join(".cache/ccstatusline")) else {
        return Vec::new();
    };
    let mut locks: Vec<_> = entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "lock")
        })
        .map(|path| {
            let content = fs::read_to_string(&path).unwrap();
            // Escaped twice on Windows, as JSON within JSON
            let content = match cfg!(windows) {
                true => content.replace(r"\\\\", "/"),
                false => content,
            };
            let content = content.replace(home.to_str().unwrap(), "{home}");
            let content = match content.split_once("\"blockedUntil\":") {
                Some((before, after)) => {
                    let rest = after.trim_start_matches(|c: char| c.is_ascii_digit());
                    format!("{before}\"blockedUntil\":N{rest}")
                }
                None => content,
            };
            let name = path.file_name().unwrap().to_str().unwrap();
            // usage-<hash>.lock or usage-<hash>.credentials.lock
            let extension = name.split_once('.').unwrap().1;
            [extension.to_owned(), without_service_hash(&content)]
        })
        .collect();
    locks.sort();
    locks
}

fn skills(home: &Path) -> Vec<[String; 2]> {
    let Ok(entries) = fs::read_dir(home.join(".cache/ccstatusline/skills")) else {
        return Vec::new();
    };
    let mut logs: Vec<_> = entries
        .map(|entry| {
            let path = entry.unwrap().path();
            let log = fs::read_to_string(&path).unwrap();
            let log = fill(&log, "\"timestamp\":\"", "\"", |time| {
                assert!(time.len() == 24 && time.ends_with('Z'), "{time}");
                "\"timestamp\":\"T\"".to_owned()
            });
            [path.file_name().unwrap().to_str().unwrap().to_owned(), log]
        })
        .collect();
    logs.sort();
    logs
}

fn review(case: &Case, home: &Path) -> Review {
    if case.tools.is_empty() {
        return Review::default();
    }
    let read = || {
        let entries = fs::read_dir(home.join(".cache/ccstatusline/git-review"));
        let mut files: Vec<_> = (entries.into_iter().flatten())
            .map(|entry| entry.unwrap().path())
            .map(|path| {
                let name = path.file_name().unwrap().to_str().unwrap();
                let extension = name.split_once('.').unwrap().1.to_owned();
                [extension, fs::read_to_string(&path).unwrap_or_default()]
            })
            .collect();
        files.sort();
        files
    };
    // The refresh goes on after the render. It removes its lock at the end
    let has_lock = |files: &[[String; 2]]| files.iter().any(|[name, _]| name == "json.lock");
    let is_held = |(path, file): (&String, &File)| path.ends_with(".lock") && file.age <= 30;
    let deadline = SystemTime::now() + Duration::from_secs(15);
    let mut files = read();
    while !case.files.iter().any(is_held) && has_lock(&files) && SystemTime::now() < deadline {
        thread::sleep(Duration::from_millis(5));
        files = read();
    }
    let calls = fs::read_to_string(home.join("tools.log")).unwrap_or_default();
    Review {
        calls: calls.lines().map(str::to_owned).collect(),
        files,
    }
}

fn saved(
    files_before: &BTreeMap<String, File>,
    settings: Option<&str>,
    root: &Path,
    home: &Path,
) -> Vec<[String; 2]> {
    let files = fs::read_dir(home).unwrap().map(|entry| entry.unwrap());
    let mut saved: Vec<_> = files
        .filter(|file| file.file_type().unwrap().is_file())
        .map(|file| (file.file_name().into_string().unwrap(), file.path()))
        .filter(|(name, _)| name.starts_with("settings.json"))
        .map(|(name, path)| [name, fs::read_to_string(path).unwrap()])
        .filter(|[name, content]| name != "settings.json" || Some(content.as_str()) != settings)
        .collect();
    for [_, content] in &mut saved {
        // Converting version 1 makes up IDs
        *content = fill(content, "\"id\": \"", "\"", |id| {
            let id = if is_uuid(id) { "{uuid}" } else { id };
            format!("\"id\": \"{id}\"")
        });
    }
    saved.sort();
    // Claude Code's settings, which saving ours changes too
    let before = files_before.get(".claude/settings.json");
    let before = before.map(|file| at_run_time(&file.content, root, home));
    for name in [".claude/settings.json", ".claude/settings.json.bak"] {
        let path = home.join(name);
        if !path.is_file() {
            continue;
        }
        let content = fs::read_to_string(path).unwrap();
        if Some(&content) != before.as_ref() || name.ends_with(".bak") {
            let content = content.replace(home.to_str().unwrap(), "{home}");
            saved.push([name.to_owned(), content]);
        }
    }
    saved
}

fn is_uuid(id: &str) -> bool {
    let groups = id.split('-').map(str::len);
    let is_hex = |c: char| c == '-' || c.is_ascii_digit() || ('a'..='f').contains(&c);
    groups.eq([8, 4, 4, 4, 12]) && id.chars().all(is_hex) && id.as_bytes()[14] == b'4'
}

fn run(case: &Case, root: &Path, home: &Path) -> Outcome {
    let config = home.join("settings.json");
    let settings = match &case.settings {
        Value::Null => None,
        Value::String(text) => Some(text.clone()),
        settings => Some(settings.to_string()),
    };
    if let Some(settings) = &settings {
        fs::write(&config, settings).unwrap();
    }
    if let Some(transcript) = &case.transcript {
        fs::write(
            home.join("transcript.jsonl"),
            at_run_time(transcript, root, home),
        )
        .unwrap();
    }
    for (path, file) in &case.files {
        let path = home.join(at_run_time(path, root, home));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, at_run_time(&file.content, root, home)).unwrap();
        let distance = Duration::from_secs(file.age.unsigned_abs());
        let modified = if file.age < 0 {
            SystemTime::now() + distance
        } else {
            SystemTime::now() - distance
        };
        let file = fs::File::options().write(true).open(&path).unwrap();
        file.set_modified(modified).unwrap();
    }
    let stubs = home.join("stubs");
    let script = case.security.as_deref().unwrap_or("exit 44");
    fs::create_dir(&stubs).unwrap();
    write_stub(&stubs, "security", &at_run_time(script, root, home));
    for program in ["gh", "glab", "ssh"] {
        let script = case.tools.get(program).map_or("exit 1", String::as_str);
        let log = format!(r#"echo "{program} $* [$GIT_CONFIG_COUNT]" >> "$HOME/tools.log""#);
        write_stub(&stubs, program, &format!("{log}\n{script}"));
    }
    if case.jj != "installed" {
        write_stub(&stubs, "jj", "exit 1");
    }
    let search_path = std::env::var_os("PATH").unwrap();
    let directories = (case.jj == true).then(|| root.join("bin")).into_iter();
    let directories = directories.chain([stubs]);
    let directories = directories.chain(std::env::split_paths(&search_path));
    let path = std::env::join_paths(directories).unwrap();

    let mut child = isolated(&mut Command::new(env!("CARGO_BIN_EXE_ccstatusline-rust")))
        .arg("--config")
        .arg(&config)
        .args(&case.args)
        // The width of the terminal the tests run in must not matter
        .env("COLUMNS", "500")
        .env_remove("CCSTATUSLINE_WIDTH")
        .env_remove("CCSTATUSLINE_CONTEXT_WINDOW_SIZE")
        .env_remove("CCSTATUSLINE_CONTEXT_SIZE_FALLBACK")
        .env_remove("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE")
        .env_remove("CLAUDE_CODE_AUTO_COMPACT_WINDOW")
        .env_remove("DISABLE_AUTO_COMPACT")
        .env_remove("DISABLE_COMPACT")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("CLAUDE_SECURESTORAGE_CONFIG_DIR")
        // Keeps every request off the real API: nothing listens there
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .env_remove("NO_PROXY")
        .env_remove("no_proxy")
        .env_remove("NODE_EXTRA_CA_CERTS")
        .envs(
            case.env
                .iter()
                .map(|(name, value)| (name, at_run_time(value, root, home))),
        )
        .env("HOME", home)
        // On Windows
        .env("USERPROFILE", home)
        .env("PATH", path)
        .env("JJ_CONFIG", root.join("jj.toml"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let input = at_run_time(&case.input, root, home);
    // A failing child may exit without reading its input
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let output = child.wait_with_output().unwrap();
    (
        String::from_utf8(output.stdout).unwrap(),
        output.status.success(),
        security_calls(home),
        locks(home),
        skills(home),
        review(case, home),
        saved(&case.files, settings.as_deref(), root, home),
    )
}
