use std::io::{IsTerminal, Read, Write};
use std::process::ExitCode;

use ccstatusline_rust::VERSION;
use ccstatusline_rust::git_review;
use ccstatusline_rust::latest_version;
use ccstatusline_rust::settings_file;
use ccstatusline_rust::skills;
use ccstatusline_rust::system::RealSystem;
#[cfg(windows)]
use ccstatusline_rust::windows;

const HELP: &str = "\
Customizable status line for Claude Code

Claude Code runs this command and passes it the session as JSON.
To set up your status line, run ccstatusline-rust-config.

Usage: ccstatusline-rust [OPTIONS]

Options:
      --config <PATH>  Use another settings file
  -h, --help           Show this help
  -V, --version        Show the version";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    #[cfg(windows)]
    windows::keep_standard_handles();
    // Started by an earlier render
    let mut args = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned());
    if args.any(|arg| arg == git_review::REFRESH_FLAG) {
        git_review::refresh(&args.collect::<Vec<_>>(), &RealSystem);
        return Ok(());
    }

    let has_option = |option| std::env::args_os().skip(1).any(|arg| arg == option);
    if has_option(latest_version::REFRESH_FLAG) {
        latest_version::refresh(&RealSystem);
        return Ok(());
    }
    let print = |text: &str| {
        writeln!(std::io::stdout(), "{text}")
            .map_err(|error| format!("Failed to write output: {error}"))
    };
    if has_option("--help") || has_option("-h") {
        return print(HELP);
    }
    if has_option("--version") || has_option("-V") {
        return print(&format!("ccstatusline-rust {VERSION}"));
    }

    let settings_path = settings_file::path_from_args()?;
    let is_hook = has_option("--hook");

    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        if is_hook {
            return Ok(());
        }
        return Err(HELP.into());
    }
    #[cfg(windows)]
    windows::use_utf8();
    let mut input = Vec::new();
    stdin
        .read_to_end(&mut input)
        .map_err(|error| format!("Failed to read stdin: {error}"))?;
    let input = String::from_utf8_lossy(&input);

    if is_hook || skills::is_hook_input(&input) {
        skills::record(&input, &RealSystem);
        return Ok(());
    }

    let rendered =
        ccstatusline_rust::render(&input, &settings_path).map_err(|error| error.to_string())?;
    std::io::stdout()
        .write_all(rendered.text.as_bytes())
        .map_err(|error| format!("Failed to write output: {error}"))?;
    // Claude Code shows nothing when this fails, though the status line is fine
    if let Err(error) = rendered.finish(&settings_path) {
        eprintln!("Failed to save settings: {error}");
    }
    Ok(())
}
