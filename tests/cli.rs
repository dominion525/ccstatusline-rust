//! How the command line picks the settings file and reports errors.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn run(args: &[&str], home: &Path) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_ccstatusline-rust"))
        .args(args)
        .env("HOME", home)
        // On Windows
        .env("USERPROFILE", home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A failing child may exit without reading its input
    let _ = child.stdin.take().unwrap().write_all(br#"{"version":"1"}"#);
    child.wait_with_output().unwrap()
}

#[test]
fn reads_the_default_settings_file() {
    let home = std::env::temp_dir().join(format!("ccstatusline-rust-cli-{}", std::process::id()));
    let config = home.join(".config/ccstatusline");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.json"),
        r#"{"version":4,"lines":[[{"id":"1","type":"version"}]]}"#,
    )
    .unwrap();

    let output = run(&[], &home);
    fs::remove_dir_all(&home).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"\x1b[0m\x1b[38;5;59mv1\x1b[39m\n");
}

#[test]
fn keeps_the_settings_behind_a_missing_directory() {
    let home = std::env::temp_dir().join(format!("ccstatusline-rust-dots-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let settings = r#"{"version":4,"lines":[[{"id":"1","type":"version"}]]}"#;
    fs::write(home.join("settings.json"), settings).unwrap();
    let path = home.join("missing/../settings.json");

    let output = run(&["--config", path.to_str().unwrap()], &home);
    let left = fs::read_to_string(home.join("settings.json")).unwrap();
    fs::remove_dir_all(&home).unwrap();
    assert_eq!(left, settings);
    assert_eq!(output.stdout, b"\x1b[0m\x1b[38;5;59mv1\x1b[39m\n");
}

#[cfg(unix)]
#[test]
fn shows_the_status_line_though_it_cannot_save() {
    use std::os::unix::fs::PermissionsExt;
    let home = std::env::temp_dir().join(format!("ccstatusline-rust-ro-{}", std::process::id()));
    fs::create_dir_all(&home).unwrap();
    let path = home.join("settings.json");
    let settings = r#"{"version":4,"lines":[[{"id":"1","type":"version"}]],"updatemessage":{"message":"new","remaining":2}}"#;
    fs::write(&path, settings).unwrap();
    fs::set_permissions(&home, fs::Permissions::from_mode(0o500)).unwrap();

    let output = run(&["--config", path.to_str().unwrap()], &home);
    fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_dir_all(&home).unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, b"\x1b[0m\x1b[38;5;59mv1\x1b[39m\nnew\n");
}

#[test]
fn shows_help_without_touching_the_settings() {
    let missing = Path::new("/nonexistent");
    for program in [
        env!("CARGO_BIN_EXE_ccstatusline-rust"),
        env!("CARGO_BIN_EXE_ccstatusline-rust-config"),
    ] {
        for args in [&["--help"][..], &["-h"], &["--config", "x", "--help"]] {
            let output = Command::new(program)
                .args(args)
                .env("HOME", missing)
                .env("USERPROFILE", missing)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert!(output.status.success(), "{program} {args:?}");
            assert!(output.stderr.is_empty(), "{program} {args:?}");
            let help = String::from_utf8(output.stdout).unwrap();
            assert!(help.contains("Usage: ccstatusline-rust"), "{help}");
        }
    }
}

#[test]
fn shows_its_own_version_and_the_one_it_follows() {
    for (name, program) in [
        ("ccstatusline-rust", env!("CARGO_BIN_EXE_ccstatusline-rust")),
        (
            "ccstatusline-rust-config",
            env!("CARGO_BIN_EXE_ccstatusline-rust-config"),
        ),
    ] {
        for option in ["--version", "-V"] {
            let output = Command::new(program)
                .arg(option)
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert!(output.status.success(), "{name} {option}");
            let expected = format!(
                "{name} {} (compatible with ccstatusline 2.2.34)\n",
                env!("CARGO_PKG_VERSION")
            );
            assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
        }
    }
}

#[test]
fn reports_errors_on_stderr_only() {
    let missing = Path::new("/nonexistent");
    for (args, message) in [
        (&["--config"][..], "--config requires a file path argument"),
        (
            &["--config", "--hook"],
            "--config requires a file path argument",
        ),
    ] {
        let output = run(args, missing);
        assert!(!output.status.success(), "{args:?}");
        assert!(output.stdout.is_empty(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).starts_with(message),
            "{args:?}"
        );
    }
}
