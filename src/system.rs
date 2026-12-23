//! What rendering needs from the machine, behind a trait so tests can stand in
//! for it.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// A program that blocks (a slow network filesystem, a held lock) must not hold
/// up the status line.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

/// The output size at which Node's execFileSync, and so the original, gives up.
const MAX_OUTPUT_BYTES: usize = 1024 * 1024;

pub struct Invocation<'a> {
    pub program: &'a str,
    pub args: &'a [&'a str],
    pub env: &'a [(&'a str, &'a str)],
    /// The current directory when `None`.
    pub cwd: Option<&'a str>,
}

pub trait System {
    /// The program's standard output, or `None` when it can't be started,
    /// fails or takes too long.
    fn run(&self, invocation: &Invocation) -> Option<String>;
    /// Milliseconds since the Unix epoch.
    fn now_ms(&self) -> f64;
    /// ccstatusline's own cache directory, which this port shares.
    fn cache_dir(&self) -> Option<PathBuf>;
    fn has_env(&self, name: &str) -> bool;
}

pub struct RealSystem;

impl System for RealSystem {
    fn run(&self, invocation: &Invocation) -> Option<String> {
        let mut command = Command::new(invocation.program);
        command
            .args(invocation.args)
            .envs(invocation.env.iter().copied());
        if let Some(cwd) = invocation.cwd {
            command.current_dir(cwd);
        }
        let output = run_with_timeout(command, COMMAND_TIMEOUT)?;
        Some(String::from_utf8_lossy(&output).into_owned())
    }

    fn now_ms(&self) -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0.0, |elapsed| elapsed.as_millis() as f64)
    }

    fn cache_dir(&self) -> Option<PathBuf> {
        Some(std::env::home_dir()?.join(".cache").join("ccstatusline"))
    }

    fn has_env(&self, name: &str) -> bool {
        std::env::var_os(name).is_some()
    }
}

fn run_with_timeout(mut command: Command, timeout: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;

    // Read on a thread, which is left behind if the pipe never closes: the
    // process ends right after printing the line anyway
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let result = stdout
            .take(MAX_OUTPUT_BYTES as u64 + 1)
            .read_to_end(&mut output);
        let _ = sender.send(result.map(|_| output));
    });

    let output = match receiver.recv_timeout(timeout) {
        Ok(Ok(output)) if output.len() <= MAX_OUTPUT_BYTES => output,
        _ => {
            kill(&mut child);
            return None;
        }
    };
    // A program can close its output and keep running
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success().then_some(output),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_micros(100)),
            _ => {
                kill(&mut child);
                return None;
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

    fn sh(script: &str, timeout: Duration) -> Option<Vec<u8>> {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        run_with_timeout(command, timeout)
    }

    #[test]
    fn returns_output_only_on_success() {
        let timeout = Duration::from_secs(10);
        assert_eq!(sh("printf ok", timeout).as_deref(), Some(&b"ok"[..]));
        assert_eq!(sh("printf ok; exit 1", timeout), None);
        assert_eq!(
            run_with_timeout(Command::new("/nonexistent/program"), timeout),
            None
        );
    }

    #[test]
    fn gives_up_on_a_program_that_takes_too_long() {
        for script in ["sleep 5", "exec >&-; sleep 5"] {
            let started = Instant::now();
            assert_eq!(sh(script, Duration::from_millis(100)), None, "{script}");
            assert!(started.elapsed() < Duration::from_secs(4), "{script}");
        }
    }

    #[test]
    fn gives_up_on_output_over_the_limit() {
        let timeout = Duration::from_secs(10);
        let at_limit = sh("head -c 1048576 /dev/zero", timeout);
        assert_eq!(at_limit.map(|output| output.len()), Some(MAX_OUTPUT_BYTES));
        assert_eq!(sh("head -c 1048577 /dev/zero", timeout), None);
    }
}
