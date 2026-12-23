//! Compares this port with what the original printed for the same settings and
//! input, recorded by scripts/record_parity.rb.

use std::io::Write;
use std::process::{Command, Stdio};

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
    stdout: String,
    success: bool,
}

#[test]
fn matches_the_original() {
    let recording: Recording =
        serde_json::from_str(include_str!("fixtures/parity.json")).expect("valid fixture");
    assert!(!recording.cases.is_empty());

    let config = std::env::temp_dir().join(format!(
        "ccstatusline-rust-parity-{}.json",
        std::process::id()
    ));
    let mut mismatches = Vec::new();
    for case in &recording.cases {
        std::fs::write(&config, case.settings.to_string()).unwrap();
        let (stdout, success) = run(&["--config", config.to_str().unwrap()], &case.input);
        if stdout != case.stdout || success != case.success {
            mismatches.push(format!(
                "{}\n  original: {:?} (success: {})\n  port:     {stdout:?} (success: {success})",
                case.name, case.stdout, case.success
            ));
        }
    }
    std::fs::remove_file(&config).unwrap();

    println!("{} cases compared", recording.cases.len());
    assert!(
        mismatches.is_empty(),
        "{} of {} cases differ:\n{}",
        mismatches.len(),
        recording.cases.len(),
        mismatches.join("\n")
    );
}

fn run(args: &[&str], input: &str) -> (String, bool) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ccstatusline-rust"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    // A failing child may exit without reading its input
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    let output = child.wait_with_output().unwrap();
    (
        String::from_utf8(output.stdout).unwrap(),
        output.status.success(),
    )
}
