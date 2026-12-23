//! Compares this port with what the original printed for the same settings and
//! input, recorded by scripts/record_parity.rb.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Recording {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    settings: Value,
    input: String,
    jj: bool,
    transcript: Option<String>,
    stdout: String,
    success: bool,
}

#[test]
fn matches_the_original() {
    let recording: Recording =
        serde_json::from_str(include_str!("fixtures/parity.json")).expect("valid fixture");
    assert!(!recording.cases.is_empty());

    let directory =
        std::env::temp_dir().join(format!("ccstatusline-rust-parity-{}", std::process::id()));
    let root = directory.join("root");
    fs::create_dir_all(&root).unwrap();
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/repositories.sh"
    );
    let built = isolated(Command::new("sh").arg(script).arg(&root))
        .status()
        .unwrap();
    assert!(built.success());

    let mut mismatches = Vec::new();
    for (index, case) in recording.cases.iter().enumerate() {
        // A home per case, so that none reads what another cached
        let home = directory.join(format!("home{index}"));
        fs::create_dir(&home).unwrap();
        let (stdout, success) = run(case, &root, &home);
        if stdout != case.stdout || success != case.success {
            mismatches.push(format!(
                "{}\n  original: {:?} (success: {})\n  port:     {stdout:?} (success: {success})",
                case.name, case.stdout, case.success
            ));
        }
    }
    fs::remove_dir_all(&directory).unwrap();

    println!("{} cases compared", recording.cases.len());
    assert!(
        mismatches.is_empty(),
        "{} of {} cases differ:\n{}",
        mismatches.len(),
        recording.cases.len(),
        mismatches.join("\n")
    );
}

/// Fills in what scripts/record_parity.rb left for each run.
fn at_run_time(text: &str, root: &Path) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let now = now.as_secs() as i64;
    let text = text.replace("{root}", root.to_str().unwrap());
    let text = fill(&text, "\"{now", "}\"", |offset| (now + offset).to_string());
    fill(&text, "{iso", "}", |offset| iso_8601(now + offset))
}

fn fill(text: &str, start: &str, end: &str, value: impl Fn(i64) -> String) -> String {
    let mut parts = text.split(start);
    let mut result = parts.next().unwrap().to_owned();
    for part in parts {
        let (offset, rest) = part.split_once(end).unwrap();
        result += &value(offset.parse().unwrap());
        result += rest;
    }
    result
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

fn run(case: &Case, root: &Path, home: &Path) -> (String, bool) {
    let config = home.join("settings.json");
    fs::write(&config, case.settings.to_string()).unwrap();
    if let Some(transcript) = &case.transcript {
        fs::write(root.join("transcript.jsonl"), at_run_time(transcript, root)).unwrap();
    }
    let mut path = std::env::var("PATH").unwrap();
    if case.jj {
        path = format!("{}:{path}", root.join("bin").display());
    }

    let mut child = isolated(&mut Command::new(env!("CARGO_BIN_EXE_ccstatusline-rust")))
        .arg("--config")
        .arg(&config)
        .env("HOME", home)
        .env("PATH", path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let input = at_run_time(&case.input, root);
    // A failing child may exit without reading its input
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let output = child.wait_with_output().unwrap();
    (
        String::from_utf8(output.stdout).unwrap(),
        output.status.success(),
    )
}
