use std::io::{IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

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
    let settings_path = settings_path()?;

    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        return Err("The configuration TUI is not supported".into());
    }
    let mut input = Vec::new();
    stdin
        .read_to_end(&mut input)
        .map_err(|error| format!("Failed to read stdin: {error}"))?;
    let input = String::from_utf8_lossy(&input);

    let settings = std::fs::read_to_string(&settings_path)
        .map_err(|error| format!("Failed to read {}: {error}", settings_path.display()))?;

    let output = ccstatusline_rust::render(&input, &settings).map_err(|error| error.to_string())?;
    std::io::stdout()
        .write_all(output.as_bytes())
        .map_err(|error| format!("Failed to write output: {error}"))
}

/// `--config <path>`, or the settings file ccstatusline uses by default.
fn settings_path() -> Result<PathBuf, String> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--config" {
            return match args.next() {
                Some(path) if !path.is_empty() && !path.to_string_lossy().starts_with("--") => {
                    Ok(path.into())
                }
                _ => Err("--config requires a file path argument".into()),
            };
        }
    }
    let home = std::env::home_dir().ok_or("Could not determine the home directory")?;
    Ok(home.join(".config/ccstatusline/settings.json"))
}
