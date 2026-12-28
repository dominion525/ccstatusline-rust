//! Looks for fonts with the symbols of Powerline mode, and installs some.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ccstatusline_rust::system::{Invocation, RunError, System};

pub const URL: &str = "https://github.com/powerline/fonts";

const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Every font of a machine is listed.
const MAX_LIST_BYTES: usize = 16 * 1024 * 1024;

/// In the home directory.
pub fn directory(is_macos: bool) -> &'static str {
    match is_macos {
        true => "Library/Fonts",
        false if cfg!(windows) => "AppData/Local/Microsoft/Windows/Fonts",
        false => ".local/share/fonts",
    }
}

/// Whether fc-cache has to know about new fonts.
pub fn has_font_cache(is_macos: bool) -> bool {
    !is_macos && !cfg!(windows)
}

/// Whether the name of a font says that it has the symbols.
pub fn are_installed(system: &dyn System) -> bool {
    let is_macos = system.is_macos();
    let shared: &[&str] = match is_macos {
        true => &["/Library/Fonts", "/System/Library/Fonts"],
        false if cfg!(windows) => &[r"C:\Windows\Fonts"],
        false => &["/usr/share/fonts", "/usr/local/share/fonts"],
    };
    let mut directories: Vec<_> = shared.iter().map(PathBuf::from).collect();
    if let Some(home) = system.home_dir() {
        directories.push(home.join(directory(is_macos)));
        if !is_macos {
            directories.push(home.join(".fonts"));
        }
    }
    let files = directories.iter().flat_map(fs::read_dir).flatten();
    let mut names = files.flatten().map(|file| file.file_name());
    if names.any(|name| has_symbols(&name.to_string_lossy())) {
        return true;
    }
    let list = system.run(&Invocation {
        max_output_bytes: MAX_LIST_BYTES,
        ..Invocation::new("fc-list", &[])
    });
    list.is_ok_and(|list| list.to_lowercase().contains("powerline"))
}

fn has_symbols(name: &str) -> bool {
    let name = name.to_lowercase();
    // The parts in that order
    let has = |parts: &[&str]| {
        let mut rest = name.as_str();
        parts.iter().all(|part| {
            let after = rest.split_once(part).map(|(_, after)| after);
            rest = after.unwrap_or_default();
            after.is_some()
        })
    };
    has(&["powerline"])
        || has(&["nerd font"])
        || has(&["nerdfont"])
        || has(&["meslo", "lg"])
        || has(&["cascadia", "code", "pl"])
        || has(&["fira", "code", "nerd"])
}

/// Downloads the fonts and copies them to the user's. What to tell about it.
/// Takes a while.
pub fn install(system: &dyn System) -> Result<String, String> {
    match try_to_install(system) {
        Ok(count) => Ok(format!(
            "{count} Powerline fonts installed successfully! Please restart your terminal and \
             select a Powerline font (e.g., \"Source Code Pro for Powerline\", \"Meslo LG S for \
             Powerline\", etc.)"
        )),
        Err(Failure::NoGit) => Err(
            "Git is required to install Powerline fonts. Please install Git and try again.".into(),
        ),
        Err(Failure::Other(reason)) => Err(format!(
            "Failed to install Powerline fonts: {reason}\nYou can manually install fonts from: \
             {URL}"
        )),
    }
}

enum Failure {
    NoGit,
    Other(String),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Failure::Other(error.to_string())
    }
}

fn try_to_install(system: &dyn System) -> Result<usize, Failure> {
    let no_home = || Failure::Other("the home directory isn't known".into());
    let home = system.home_dir().ok_or_else(no_home)?;
    let cache = system.cache_dir().ok_or_else(no_home)?;
    fs::create_dir_all(&cache)?;
    let download = cache.join("powerline-fonts-download");
    // One that was interrupted
    remove(&download)?;
    let fonts = home.join(directory(system.is_macos()));
    let result = download_to(&download, system).and_then(|()| Ok(copy_fonts(&download, &fonts)?));
    let _ = remove(&download);
    let copied = result?;
    if copied.is_empty() {
        return Err(Failure::Other("the download has no fonts".into()));
    }
    #[cfg(windows)]
    ccstatusline_rust::windows::register_fonts(&copied)?;
    if has_font_cache(system.is_macos()) {
        // Not every machine has it
        let _ = system.run_bytes(&Invocation {
            timeout: Duration::from_secs(60),
            ..Invocation::new("fc-cache", &["-f", &fonts.to_string_lossy()])
        });
    }
    Ok(copied.len())
}

fn remove(directory: &Path) -> io::Result<()> {
    match fs::remove_dir_all(directory) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn download_to(directory: &Path, system: &dyn System) -> Result<(), Failure> {
    let directory = directory.to_string_lossy();
    let result = system.run_explained(&Invocation {
        env: &[("GIT_TERMINAL_PROMPT", "0")],
        timeout: DOWNLOAD_TIMEOUT,
        ..Invocation::new("git", &["clone", "--quiet", "--depth=1", URL, &directory])
    });
    match result {
        Ok(_) => Ok(()),
        Err((RunError::TimedOut, _)) => Err(Failure::Other("the download took too long".into())),
        Err((RunError::Failed, message)) if message.trim().is_empty() => Err(Failure::NoGit),
        Err((RunError::Failed, message)) => Err(Failure::Other(message.trim().into())),
    }
}

/// The copies. The original runs the install script of the download, which does
/// the same.
fn copy_fonts(from: &Path, to: &Path) -> io::Result<Vec<PathBuf>> {
    let kinds: &[&str] = match cfg!(windows) {
        true => &[".ttf", ".otf"],
        false => &[".ttf", ".otf", ".pcf.gz"],
    };
    fs::create_dir_all(to)?;
    let mut copies = Vec::new();
    let mut directories = vec![from.to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let name = entry.file_name();
            let text = name.to_string_lossy();
            if kind.is_dir() && text != ".git" {
                directories.push(entry.path());
            } else if kind.is_file() && kinds.iter().any(|end| text.ends_with(end)) {
                let copy = to.join(&name);
                // Windows doesn't let a font in use be replaced
                if !(cfg!(windows) && copy.exists()) {
                    fs::copy(entry.path(), &copy)?;
                }
                copies.push(copy);
            }
        }
    }
    Ok(copies)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::FakeSystem;

    #[test]
    fn knows_the_fonts_by_their_names() {
        for name in [
            "Meslo LG S Regular for Powerline.ttf",
            "Hack Nerd Font Mono.ttf",
            "HackNerdFont-Regular.ttf",
            "MesloLGS-Regular.ttf",
            "CascadiaCodePL.ttf",
        ] {
            assert!(has_symbols(name), "{name}");
        }
        for name in [
            "Menlo.ttc",
            "FiraCode-Regular.ttf",
            "CascadiaCode.ttf",
            "LG Meslo.ttf",
        ] {
            assert!(!has_symbols(name), "{name}");
        }
    }

    #[test]
    fn looks_for_fonts() {
        let system = FakeSystem::new("fonts");
        let list = "/a/x.ttf: X for Powerline:style=Book\n";
        system.will_return([Err(RunError::Failed), Ok("/a/y.ttf: Y"), Ok(list)]);
        assert!(!are_installed(system));
        assert!(!are_installed(system));
        assert!(are_installed(system));
        let directory = system.home.join(directory(false));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("a powerline font.otf"), "").unwrap();
        assert!(are_installed(system));
        system.remove();
    }

    #[test]
    fn copies_the_fonts() {
        let system = FakeSystem::new("copied-fonts");
        let from = system.home.join("from");
        for path in [
            "A/a.ttf",
            "A/B/b.otf",
            "c.pcf.gz",
            "install.sh",
            ".git/d.ttf",
        ] {
            let path = from.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let to = system.home.join("new/fonts");
        let expected: &[&str] = match cfg!(windows) {
            true => &["a.ttf", "b.otf"],
            false => &["a.ttf", "b.otf", "c.pcf.gz"],
        };
        // The second time they are there already
        for _ in 0..2 {
            let mut copies = copy_fonts(&from, &to).unwrap();
            copies.sort();
            assert_eq!(
                copies,
                expected
                    .iter()
                    .map(|name| to.join(name))
                    .collect::<Vec<_>>()
            );
            assert_eq!(fs::read_dir(&to).unwrap().count(), expected.len());
        }
        system.remove();
    }

    #[test]
    fn says_why_it_fails() {
        let system = FakeSystem::new("no-fonts");
        let interrupted = system.cache_dir().unwrap().join("powerline-fonts-download");
        fs::create_dir_all(&interrupted).unwrap();
        system.will_return([Err(RunError::Failed), Err(RunError::TimedOut)]);
        assert!(install(system).unwrap_err().starts_with("Git is required"));
        assert!(!interrupted.exists());
        let error = install(system).unwrap_err();
        assert!(error.contains("the download took too long\n") && error.ends_with(URL));
        system.remove();
    }
}
