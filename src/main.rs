use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use ccstatusline_rust::git_review;
use ccstatusline_rust::node;
use ccstatusline_rust::settings_file;
use ccstatusline_rust::skills;
use ccstatusline_rust::system::RealSystem;

/// The release of ccstatusline that this one is equivalent to.
const VERSION: &str = "2.2.34";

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
    // Started by an earlier render
    let mut args = std::env::args_os().map(|arg| arg.to_string_lossy().into_owned());
    if args.any(|arg| arg == git_review::REFRESH_FLAG) {
        git_review::refresh(&args.collect::<Vec<_>>(), &RealSystem);
        return Ok(());
    }

    let has_option = |option| std::env::args_os().skip(1).any(|arg| arg == option);
    if has_option("--version") {
        return writeln!(std::io::stdout(), "{VERSION}")
            .map_err(|error| format!("Failed to write output: {error}"));
    }

    let settings_path = settings_path()?;
    let is_hook = has_option("--hook");

    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        if is_hook {
            return Ok(());
        }
        return Err("The configuration TUI is not supported".into());
    }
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

/// `--config <path>`, or the settings file ccstatusline uses by default.
fn settings_path() -> Result<PathBuf, String> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--config" {
            return match args.next() {
                Some(path) if !path.is_empty() && !path.to_string_lossy().starts_with("--") => {
                    // Without the `..` that would lead elsewhere once a missing
                    // directory before it is made
                    let current = std::env::current_dir().unwrap_or_default();
                    Ok(node::resolve(&current, path))
                }
                _ => Err("--config requires a file path argument".into()),
            };
        }
    }
    let home = std::env::home_dir().ok_or("Could not determine the home directory")?;
    Ok(settings_file::default_path(&home))
}
