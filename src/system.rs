//! What rendering needs from the machine, behind a trait so tests can stand in
//! for it.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::http::{self, Request, Response};

/// A program that blocks (a slow network filesystem, a held lock) must not hold
/// up the status line.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// The output size at which Node's execFileSync, and so the original, gives up
/// unless told otherwise.
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

pub struct Invocation<'a> {
    pub program: &'a str,
    pub args: &'a [&'a str],
    pub env: &'a [(&'a str, &'a str)],
    /// The current directory when `None`.
    pub cwd: Option<&'a str>,
    pub max_output_bytes: usize,
    /// The exit code by which the program says it found nothing, which is no failure.
    pub empty_exit_code: Option<i32>,
}

impl<'a> Invocation<'a> {
    pub fn new(program: &'a str, args: &'a [&'a str]) -> Self {
        Invocation {
            program,
            args,
            env: &[],
            cwd: None,
            max_output_bytes: MAX_OUTPUT_BYTES,
            empty_exit_code: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunError {
    /// It can't be started, reports a failure or prints too much.
    Failed,
    TimedOut,
}

pub trait System {
    /// The program's standard output.
    fn run(&self, invocation: &Invocation) -> Result<String, RunError>;
    /// `None` when no response came.
    fn http_get(&self, request: &Request) -> Option<Response>;
    /// Milliseconds since the Unix epoch.
    fn now_ms(&self) -> f64;
    fn home_dir(&self) -> Option<PathBuf>;
    /// The name of the user's account, whatever the environment says.
    fn username(&self) -> Option<String>;
    fn is_macos(&self) -> bool;
    fn env(&self, name: &str) -> Option<String>;

    fn has_env(&self, name: &str) -> bool {
        self.env(name).is_some()
    }

    /// ccstatusline's own cache directory, which this port shares.
    fn cache_dir(&self) -> Option<PathBuf> {
        Some(self.home_dir()?.join(".cache").join("ccstatusline"))
    }
}

pub struct RealSystem;

impl System for RealSystem {
    fn run(&self, invocation: &Invocation) -> Result<String, RunError> {
        let mut command = Command::new(invocation.program);
        command
            .args(invocation.args)
            .envs(invocation.env.iter().copied());
        if let Some(cwd) = invocation.cwd {
            command.current_dir(cwd);
        }
        let output = run_with_timeout(
            command,
            COMMAND_TIMEOUT,
            invocation.max_output_bytes,
            invocation.empty_exit_code,
        )?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    fn http_get(&self, request: &Request) -> Option<Response> {
        http::get(request)
    }

    fn now_ms(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_millis() as f64)
    }

    fn home_dir(&self) -> Option<PathBuf> {
        std::env::home_dir()
    }

    fn username(&self) -> Option<String> {
        let name = self.run(&Invocation::new("/usr/bin/id", &["-un"])).ok()?;
        Some(name.trim_end_matches('\n').to_owned()).filter(|name| !name.is_empty())
    }

    fn is_macos(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn env(&self, name: &str) -> Option<String> {
        Some(std::env::var_os(name)?.to_string_lossy().into_owned())
    }
}

fn run_with_timeout(
    mut command: Command,
    timeout: Duration,
    max_output_bytes: usize,
    empty_exit_code: Option<i32>,
) -> Result<Vec<u8>, RunError> {
    let deadline = Instant::now() + timeout;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| RunError::Failed)?;
    let stdout = child.stdout.take().ok_or(RunError::Failed)?;

    // Read on a thread, which is left behind if the pipe never closes: the
    // process ends right after printing the line anyway
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout
            .take(max_output_bytes as u64 + 1)
            .read_to_end(&mut output);
        let _ = sender.send(result.map(|_| output));
    });

    let output = match receiver.recv_timeout(timeout) {
        Ok(Ok(output)) if output.len() <= max_output_bytes => output,
        result => {
            kill(&mut child);
            return Err(match result {
                Err(mpsc::RecvTimeoutError::Timeout) => RunError::TimedOut,
                _ => RunError::Failed,
            });
        }
    };
    // A program can close its output and keep running
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(output),
            Ok(Some(status)) if empty_exit_code.is_some_and(|code| status.code() == Some(code)) => {
                return Ok(Vec::new());
            }
            Ok(Some(_)) => return Err(RunError::Failed),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_micros(100)),
            result => {
                kill(&mut child);
                return Err(match result {
                    Ok(_) => RunError::TimedOut,
                    Err(_) => RunError::Failed,
                });
            }
        }
    }
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, timeout: Duration) -> Result<Vec<u8>, RunError> {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        run_with_timeout(command, timeout, MAX_OUTPUT_BYTES, Some(9))
    }

    #[test]
    fn returns_output_only_on_success() {
        let timeout = Duration::from_secs(10);
        assert_eq!(sh("printf ok", timeout).as_deref(), Ok(&b"ok"[..]));
        assert_eq!(sh("printf ok; exit 9", timeout).as_deref(), Ok(&b""[..]));
        assert_eq!(sh("printf ok; exit 1", timeout), Err(RunError::Failed));
        assert_eq!(
            run_with_timeout(Command::new("/nonexistent/program"), timeout, 1, None),
            Err(RunError::Failed)
        );
    }

    #[test]
    fn gives_up_on_a_program_that_takes_too_long() {
        for script in ["sleep 5", "exec >&-; sleep 5"] {
            let started = Instant::now();
            let result = sh(script, Duration::from_millis(100));
            assert_eq!(result, Err(RunError::TimedOut), "{script}");
            assert!(started.elapsed() < Duration::from_secs(4), "{script}");
        }
    }

    #[test]
    fn gives_up_on_output_over_the_limit() {
        let timeout = Duration::from_secs(10);
        let at_limit = sh("head -c 1048576 /dev/zero", timeout);
        assert_eq!(at_limit.map(|output| output.len()), Ok(MAX_OUTPUT_BYTES));
        let over_limit = sh("head -c 1048577 /dev/zero", timeout);
        assert_eq!(over_limit, Err(RunError::Failed));
    }
}
