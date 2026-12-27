//! Runs the shell commands that the user wrote into the settings.

use std::collections::HashMap;
use std::fs;
use std::io::{self, ErrorKind, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::system::{self, System};
use crate::{cache_file, js, json, node};

const MAX_OUTPUT_BYTES: usize = 1024 * 1024;
/// A status line shows no more than this, in UTF-16 units.
const MAX_OUTPUT_UNITS: usize = 16_384;
/// The longest time that settings can have results reused.
const MAX_CACHE_MS: f64 = 60.0 * 1000.0;

pub struct Request<'a> {
    pub command: &'a str,
    /// What the command reads from its standard input.
    pub input: String,
    /// Without a limit when it isn't positive.
    pub timeout_ms: f64,
    pub session_id: Option<&'a str>,
    pub terminal_columns: Option<usize>,
}

/// What a command printed, or what to show for its failure.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "lowercase")]
pub enum Outcome {
    Ok { stdout: String },
    Failed { marker: String },
}

impl Outcome {
    fn failed(marker: impl Into<String>) -> Self {
        Outcome::Failed {
            marker: marker.into(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    result: Outcome,
    created_at: f64,
}

impl Entry {
    fn is_fresh(&self, max_age_ms: f64, now_ms: f64) -> bool {
        (0.0..=max_age_ms).contains(&(now_ms - self.created_at))
    }
}

/// The results of this render.
#[derive(Default)]
pub struct Results(HashMap<String, Entry>);

impl Results {
    /// Runs the command, or reuses a result that is at most as old as given. Those
    /// of a session are shared with later renders, and with the original.
    pub fn run(&mut self, request: &Request, max_age_ms: f64, system: &dyn System) -> Outcome {
        if max_age_ms <= 0.0 {
            return execute(request);
        }
        let key = [
            request.command,
            &js::number_to_string(request.timeout_ms),
            request.session_id.unwrap_or_default(),
            &(request.terminal_columns).map_or_else(String::new, |columns| columns.to_string()),
        ]
        .join("\0");
        let now_ms = system.now_ms();
        let known = self.0.get(&key);
        if let Some(entry) = known.filter(|entry| entry.is_fresh(max_age_ms, now_ms)) {
            return entry.result.clone();
        }

        // Without a session, nothing would tell the results of two apart
        let session = request.session_id.filter(|id| !id.is_empty());
        let cache = session.and_then(|_| Cache::find(system));
        let cached = cache.as_ref().and_then(|cache| {
            let entry = cache.read().remove(&key)?;
            let entry: Entry = serde_json::from_value(entry).ok()?;
            entry.is_fresh(max_age_ms, now_ms).then_some(entry)
        });
        let entry = cached.unwrap_or_else(|| {
            let result = execute(request);
            // From when it's done, or a slow command's result would be old at once
            let created_at = system.now_ms();
            let entry = Entry { result, created_at };
            if let Some(cache) = &cache {
                cache.add(&key, &entry);
            }
            entry
        });
        let result = entry.result.clone();
        self.0.insert(key, entry);
        result
    }
}

/// The file with the results of commands that ran in one directory.
struct Cache {
    path: PathBuf,
    cwd: String,
}

impl Cache {
    fn find(system: &dyn System) -> Option<Self> {
        let cwd = std::env::current_dir().ok()?.to_str()?.to_owned();
        let hash = node::sha256_hex(&cwd, 16);
        let directory = system.cache_dir()?.join("custom-command-cache");
        Some(Cache {
            path: directory.join(format!("cmd-{hash}.json")),
            cwd,
        })
    }

    fn read(&self) -> Map<String, Value> {
        let read = || {
            let cache = json::parse(&fs::read_to_string(&self.path).ok()?).ok()?;
            let Value::Object(mut cache) = cache else {
                return None;
            };
            let is_ours = cache.get("version")? == 1 && cache.get("cwd")? == self.cwd.as_str();
            match cache.remove("entries")? {
                Value::Object(entries) if is_ours => Some(entries),
                _ => None,
            }
        };
        read().unwrap_or_default()
    }

    /// Failing to only costs another run.
    fn add(&self, key: &str, entry: &Entry) {
        let mut entries = self.read();
        entries.retain(|_, value| {
            Entry::deserialize(&*value)
                .is_ok_and(|other| other.is_fresh(MAX_CACHE_MS, entry.created_at))
        });
        let value = json!({ "result": entry.result, "createdAt": json::number(entry.created_at) });
        entries.insert(key.to_owned(), value);
        let cache = json!({ "version": 1, "cwd": self.cwd, "entries": entries });
        cache_file::replace_private(&self.path, &cache.to_string(), entry.created_at);
    }
}

fn execute(request: &Request) -> Outcome {
    let mut command = shell(request.command);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return Outcome::failed(match error.kind() {
                ErrorKind::NotFound => "[Cmd not found]",
                ErrorKind::PermissionDenied => "[Permission denied]",
                _ => "[Error]",
            });
        }
    };
    let result = capture(&mut child, request);
    match result {
        Ok((output, status)) => match failure_marker(status) {
            Some(marker) => Outcome::failed(marker),
            None => Outcome::Ok {
                stdout: shown_part(&output),
            },
        },
        Err(marker) => {
            kill(&mut child);
            Outcome::failed(marker)
        }
    }
}

fn shell(command: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Like Node. `/s` takes just the outer quotes away, so those in the command
        // must not be escaped.
        let program = std::env::var_os("ComSpec").unwrap_or_else(|| "cmd.exe".into());
        let mut shell = Command::new(program);
        shell.raw_arg(format!("/d /s /c \"{command}\""));
        system::hide_window(&mut shell);
        shell
    }
    #[cfg(not(windows))]
    {
        let mut shell = Command::new("/bin/sh");
        shell.args(["-c", command]);
        // To stop everything it starts along with it
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut shell, 0);
        shell
    }
}

/// The output and how the command ended, or what to show when it has to be
/// stopped.
fn capture(child: &mut Child, request: &Request) -> Result<(Vec<u8>, ExitStatus), &'static str> {
    // More than any render waits
    const LONGEST_MS: f64 = 1e12;
    let deadline = (request.timeout_ms > 0.0).then(|| {
        Instant::now() + Duration::from_secs_f64(request.timeout_ms.min(LONGEST_MS) / 1000.0)
    });
    if let Some(mut stdin) = child.stdin.take() {
        let input = request.input.clone();
        // Commands need not read it, and may block before they do
        thread::spawn(move || stdin.write_all(input.as_bytes()));
    }
    let mut stdout = child.stdout.take().ok_or("[Error]")?;
    let (sender, chunks) = mpsc::channel::<io::Result<Vec<u8>>>();
    // Left behind if something the command started keeps the output open
    thread::spawn(move || {
        loop {
            let mut chunk = vec![0; 64 * 1024];
            let result = stdout.read(&mut chunk).map(|length| {
                chunk.truncate(length);
                chunk
            });
            let is_last = !matches!(&result, Ok(chunk) if !chunk.is_empty());
            if sender.send(result).is_err() || is_last {
                break;
            }
        }
    });

    let mut output = Vec::new();
    loop {
        let received = match deadline {
            Some(deadline) => {
                chunks.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            }
            None => chunks.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match received {
            Ok(Ok(chunk)) if chunk.is_empty() => break,
            Ok(Ok(chunk)) if chunk.len() <= MAX_OUTPUT_BYTES - output.len() => output.extend(chunk),
            // It may have ended and left something behind that holds the output
            Err(RecvTimeoutError::Timeout) => break,
            _ => return Err("[Error]"),
        }
    }
    let status = match deadline {
        Some(deadline) => system::wait_until(child, deadline),
        None => child.wait().map(Some),
    };
    match status {
        Ok(Some(status)) => Ok((output, status)),
        Ok(None) => Err("[Timeout]"),
        Err(_) => Err("[Error]"),
    }
}

/// Ends the command and what it started.
fn kill(child: &mut Child) {
    if cfg!(unix) {
        // The standard library can only kill the shell
        let _ = Command::new("/bin/sh")
            .args(["-c", &format!("kill -9 -{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn failure_marker(status: ExitStatus) -> Option<String> {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return Some(format!("[Signal: {}]", signal_name(signal)));
    }
    match status.code() {
        Some(0) => None,
        Some(code) => Some(format!("[Exit: {code}]")),
        None => Some("[Error]".to_owned()),
    }
}

#[cfg(unix)]
fn signal_name(signal: i32) -> String {
    let is_linux = cfg!(target_os = "linux");
    let name = match signal {
        1 => "HUP",
        2 => "INT",
        3 => "QUIT",
        4 => "ILL",
        5 => "TRAP",
        6 => "ABRT",
        7 if is_linux => "BUS",
        7 => "EMT",
        8 => "FPE",
        9 => "KILL",
        10 if is_linux => "USR1",
        10 => "BUS",
        11 => "SEGV",
        12 if is_linux => "USR2",
        12 => "SYS",
        13 => "PIPE",
        14 => "ALRM",
        15 => "TERM",
        24 => "XCPU",
        25 => "XFSZ",
        26 => "VTALRM",
        27 => "PROF",
        30 if is_linux => "PWR",
        30 => "USR1",
        31 if is_linux => "SYS",
        31 => "USR2",
        other => return other.to_string(),
    };
    format!("SIG{name}")
}

fn shown_part(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let mut units = 0;
    let mut shown = String::new();
    for c in text.chars() {
        units += c.len_utf16();
        if units > MAX_OUTPUT_UNITS {
            // The original cuts such a character in half
            if units - c.len_utf16() < MAX_OUTPUT_UNITS {
                shown.push(char::REPLACEMENT_CHARACTER);
            }
            break;
        }
        shown.push(c);
    }
    js::trim(&shown).to_owned()
}

/// Ported from src/utils/__tests__/custom-command.test.ts and
/// custom-command-capture.test.ts.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::test_support::FakeSystem;

    fn request(command: &str) -> Request<'_> {
        Request {
            command,
            input: "{}".into(),
            timeout_ms: 5000.0,
            session_id: Some("s"),
            terminal_columns: Some(80),
        }
    }

    fn ok(stdout: impl Into<String>) -> Outcome {
        Outcome::Ok {
            stdout: stdout.into(),
        }
    }

    #[test]
    fn reports_how_a_command_ends() {
        for (command, expected) in [
            ("echo ' a b '; echo c >&2", ok("a b")),
            ("cat", ok("{}")),
            ("true", ok("")),
            ("echo a; exit 7", Outcome::failed("[Exit: 7]")),
            ("/nonexistent/command", Outcome::failed("[Exit: 127]")),
            ("kill -9 $$", Outcome::failed("[Signal: SIGKILL]")),
        ] {
            assert_eq!(execute(&request(command)), expected, "{command}");
        }
    }

    #[test]
    fn stops_a_command_at_its_time_limit() {
        let started = Instant::now();
        for (command, expected) in [
            ("echo a; sleep 9", Outcome::failed("[Timeout]")),
            ("exec >&-; sleep 9", Outcome::failed("[Timeout]")),
            // Something else holds the output
            ("echo a; sleep 9 &", ok("a")),
            ("sleep 9 & exit 3", Outcome::failed("[Exit: 3]")),
        ] {
            let request = Request {
                timeout_ms: 200.0,
                ..request(command)
            };
            assert_eq!(execute(&request), expected, "{command}");
        }
        assert!(started.elapsed() < Duration::from_secs(8));
        let unlimited = Request {
            timeout_ms: 0.0,
            ..request("sleep 0.1; echo a")
        };
        assert_eq!(execute(&unlimited), ok("a"));
    }

    #[test]
    fn stops_what_the_command_started() {
        let system = FakeSystem::new([]);
        let file = system.home_dir().unwrap().join("late");
        let command = format!("(sleep 1; touch '{}') & sleep 9", file.display());
        let request = Request {
            timeout_ms: 100.0,
            ..request(&command)
        };
        assert_eq!(execute(&request), Outcome::failed("[Timeout]"));
        thread::sleep(Duration::from_millis(1300));
        assert!(!file.exists());
    }

    #[test]
    fn limits_the_output() {
        let print = |bytes: usize| format!("head -c {bytes} /dev/zero | tr '\\0' x");
        let shown = ok("x".repeat(MAX_OUTPUT_UNITS));
        assert_eq!(execute(&request(&print(MAX_OUTPUT_BYTES))), shown);
        assert_eq!(
            execute(&request(&print(MAX_OUTPUT_BYTES + 1))),
            Outcome::failed("[Error]")
        );
        let halved = "x".repeat(MAX_OUTPUT_UNITS - 1);
        assert_eq!(
            shown_part(format!("{halved}😀").as_bytes()),
            halved + "\u{fffd}"
        );
    }

    /// Prints how often it ran.
    fn counter(system: &FakeSystem) -> String {
        let file = system.home_dir().unwrap().join("runs");
        format!("echo >> '{0}'; wc -l < '{0}' | tr -d ' '", file.display())
    }

    #[test]
    fn reuses_recent_results() {
        let system = FakeSystem::new([]);
        let command = counter(&system);
        let run = |request: &Request, max_age_ms: f64| {
            Results::default().run(request, max_age_ms, &system)
        };
        let request = || request(&command);
        assert_eq!(run(&request(), 5000.0), ok("1"));
        assert_eq!(run(&request(), 5000.0), ok("1"));
        // Not another's
        let other = Request {
            session_id: Some("t"),
            ..request()
        };
        assert_eq!(run(&other, 5000.0), ok("2"));
        let other = Request {
            terminal_columns: None,
            ..request()
        };
        assert_eq!(run(&other, 5000.0), ok("3"));
        let other = Request {
            timeout_ms: 4000.0,
            ..request()
        };
        assert_eq!(run(&other, 5000.0), ok("4"));
        assert_eq!(run(&request(), 0.0), ok("5"));
        system.set_now(7000.0);
        assert_eq!(run(&request(), 5000.0), ok("6"));
        system.set_now(6999.0);
        assert_eq!(run(&request(), 5000.0), ok("7"));
    }

    #[test]
    fn shares_only_the_results_of_a_session() {
        let system = FakeSystem::new([]);
        let command = counter(&system);
        let request = Request {
            session_id: None,
            ..request(&command)
        };
        let mut results = Results::default();
        assert_eq!(results.run(&request, 5000.0, &system), ok("1"));
        assert_eq!(results.run(&request, 5000.0, &system), ok("1"));
        assert_eq!(Results::default().run(&request, 5000.0, &system), ok("2"));
    }

    #[test]
    fn keeps_the_cache_small_and_private() {
        use std::os::unix::fs::PermissionsExt;

        let system = FakeSystem::new([]);
        let run = |command: &str| Results::default().run(&request(command), 5000.0, &system);
        run("echo a");
        system.set_now(62_000.0);
        run("exit 1");
        let cache = Cache::find(&system).unwrap();
        let entries = cache.read();
        assert_eq!(
            entries.keys().collect::<Vec<_>>(),
            ["exit 1\x005000\0s\x0080"]
        );
        assert_eq!(
            entries.values().next().unwrap(),
            &json!({ "result": { "status": "failed", "marker": "[Exit: 1]" }, "createdAt": 62000 })
        );
        let mode = |path: &std::path::Path| fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode(&cache.path) & 0o777, 0o600);
        assert_eq!(mode(cache.path.parent().unwrap()) & 0o777, 0o700);

        for malformed in [
            "[]",
            "{}",
            "1",
            "{",
            r#"{"version":1,"cwd":"/","entries":{"a":1}}"#,
        ] {
            fs::write(&cache.path, malformed).unwrap();
            assert!(cache.read().is_empty());
        }
        assert_eq!(run("echo b"), ok("b"));
        assert_eq!(cache.read().len(), 1);
    }
}
