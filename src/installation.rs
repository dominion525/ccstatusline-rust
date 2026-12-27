//! Registers this program as the status line of Claude Code, and removes it again.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::claude_hooks::{remove_our_hooks, split_words};
use crate::claude_settings::{self, config_dir};
use crate::system::System;
use crate::{cache_file, js, json, node, settings_file};

/// The name of the program that prints the status line.
const PROGRAM: &str = "ccstatusline-rust";

fn file_name() -> String {
    format!("{PROGRAM}{}", std::env::consts::EXE_SUFFIX)
}

/// In seconds. Unless one is set already.
const REFRESH_INTERVAL: u64 = 10;

/// The program that belongs to the configuration screen at that path. One in the
/// search path is preferred, as its path stays the same when it's updated.
pub fn find_program(screen: &Path, search_path: &OsStr) -> Option<PathBuf> {
    let name = file_name();
    let beside = |screen: &Path| Some(screen.parent()?.join(&name)).filter(|path| path.is_file());
    let program = beside(screen).or_else(|| beside(&fs::canonicalize(screen).ok()?))?;
    let real = fs::canonicalize(&program).ok()?;
    let mut candidates = std::env::split_paths(search_path)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&name));
    let found = candidates.find(|path| fs::canonicalize(path).is_ok_and(|path| path == real));
    Some(found.unwrap_or(program))
}

/// The command for the status line, with the settings file unless it's the default.
/// `None` for paths that can't be written into JSON.
pub fn command(
    program: &Path,
    settings_path: Option<&Path>,
    home: Option<&Path>,
) -> Option<String> {
    let word = |path: &Path| {
        let path = path.to_str()?;
        match cfg!(windows) {
            true => windows_word(path, home.and_then(Path::to_str)),
            false => Some(quoted(path)),
        }
    };
    let mut command = word(program)?;
    if let Some(path) = settings_path {
        command += &format!(" --config {}", word(path)?);
    }
    Some(command)
}

/// Claude Code runs the command in Git Bash, or in PowerShell without it. Both take
/// slashes and `~`. Only Git Bash runs a program in quotes, so the home directory,
/// where a space is likely, is left out of them. `None` for a path that they don't
/// read alike.
fn windows_word(path: &str, home: Option<&str>) -> Option<String> {
    let with_slashes = |path: &str| {
        let path = match path.strip_prefix(r"\\?\UNC\") {
            Some(share) => format!(r"\\{share}"),
            None => path.strip_prefix(r"\\?\").unwrap_or(path).to_owned(),
        };
        path.replace('\\', "/")
    };
    let path = with_slashes(path);
    // PowerShell takes the curly ones for quotes too
    let ends_quotes = |c: char| c == '\'' || ('\u{2018}'..='\u{201b}').contains(&c);
    let is_absolute = node::is_drive_path(&path) || path.starts_with("//");
    if !is_absolute || path.contains(|c: char| ends_quotes(c) || c.is_control()) {
        return None;
    }
    let quoted = |path: &str| {
        let is_plain = |c: char| c.is_alphanumeric() || "/:._-".contains(c);
        match path.chars().all(is_plain) {
            true => path.to_owned(),
            false => format!("'{path}'"),
        }
    };
    let in_home = home.and_then(|home| {
        let rest = path.strip_prefix(with_slashes(home).trim_end_matches('/'))?;
        rest.strip_prefix('/')
    });
    Some(match in_home {
        Some(rest) => format!("~/{}", quoted(rest)),
        None => quoted(&path),
    })
}

/// As a POSIX shell takes it.
fn quoted(path: &str) -> String {
    let is_special = |c: char| js::is_whitespace(c) || "()[]{};&#|'\"\\$`<>*?!~".contains(c);
    match path.contains(is_special) {
        true => format!("'{}'", path.replace('\'', r"'\''")),
        false => path.to_owned(),
    }
}

/// Whether the program that the command starts first is this one.
pub fn is_ours(command: &str) -> bool {
    let is_variable = |word: &String| {
        word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
    };
    let words = split_words(command, "");
    let program = words.iter().find(|word| !is_variable(word));
    let name = program.and_then(|program| Path::new(program).file_name()?.to_str());
    name.is_some_and(|name| name == PROGRAM || name == file_name())
}

/// The command of the status line in Claude Code's settings.
fn status_command(settings: &Value) -> Option<&str> {
    settings.get("statusLine")?.get("command")?.as_str()
}

/// Where Claude Code has its settings.
pub fn claude_settings_path(system: &dyn System) -> Option<PathBuf> {
    Some(config_dir(system)?.join("settings.json"))
}

/// Replaces the status line. Keeps the settings with the one before ours in `.orig`.
/// The error is a message for the user.
pub fn install(command: &str, can_refresh: bool, system: &dyn System) -> Result<(), String> {
    let (path, original, mut settings) = read("install", system)?;
    let replaces_other = status_command(&settings).is_some_and(|command| !is_ours(command));
    let interval = settings
        .get("statusLine")
        .and_then(|line| line.get("refreshInterval"));
    let interval = interval.filter(|interval| !interval.is_null()).cloned();
    let interval = interval.or_else(|| can_refresh.then(|| REFRESH_INTERVAL.into()));
    let mut line = json!({"type": "command", "command": command, "padding": 0});
    if let Some(interval) = interval {
        line["refreshInterval"] = interval;
    }
    settings["statusLine"] = line;
    let failed = |error: io::Error| format!("Could not write {}: {error}", path.display());
    if let Some(original) = &original {
        let backup = cache_file::with_suffix(&path, ".orig");
        // Without a line to replace, an earlier one there is worth more
        if replaces_other || !backup.exists() {
            settings_file::back_up(&path, &backup, original.as_bytes()).map_err(failed)?;
        }
    }
    claude_settings::save(&path, original.as_deref(), &settings).map_err(failed)
}

/// Removes the status line if it is ours, and our hooks.
pub fn uninstall(system: &dyn System) -> Result<(), String> {
    let (path, original, mut settings) = read("uninstall", system)?;
    let before = settings.clone();
    let is_ours = status_command(&settings).is_some_and(is_ours);
    if let Some(members) = settings.as_object_mut().filter(|_| is_ours) {
        members.shift_remove("statusLine");
        remove_our_hooks(members);
    }
    if settings == before {
        return Ok(());
    }
    claude_settings::save(&path, original.as_deref(), &settings)
        .map_err(|error| format!("Could not write {}: {error}", path.display()))
}

/// The path, the text if there is a file, and the settings in it.
fn read(action: &str, system: &dyn System) -> Result<(PathBuf, Option<String>, Value), String> {
    let path = claude_settings_path(system).ok_or("Could not determine the home directory")?;
    let unusable = |reason: &str| {
        format!(
            "Could not read existing Claude settings at {} ({reason}). The file was left \
             unchanged; fix or remove it, then {action} again.",
            path.display()
        )
    };
    if !path.exists() {
        return Ok((path, None, json!({})));
    }
    let original = node::read_text(&path).ok_or_else(|| unusable("it can't be read"))?;
    let settings = json::parse(&original).map_err(|error| unusable(&error.to_string()))?;
    if !settings.is_object() {
        return Err(unusable("it isn't an object"));
    }
    Ok((path, Some(original), settings))
}

/// The cases of src/utils/__tests__/claude-settings.test.ts for this, and more.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude_hooks;
    use crate::test_support::{FakeSystem, TempDir};

    struct Setup {
        directory: TempDir,
        system: FakeSystem,
    }

    impl Setup {
        fn new(settings: Option<&str>) -> Self {
            let directory = TempDir::new();
            let mut system = FakeSystem::new([]);
            system.set_env("CLAUDE_CONFIG_DIR", directory.str());
            if let Some(settings) = settings {
                fs::write(directory.join("settings.json"), settings).unwrap();
            }
            Setup { directory, system }
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.directory.join(name)).unwrap()
        }

        fn settings(&self) -> Value {
            serde_json::from_str(&self.read("settings.json")).unwrap()
        }
    }

    #[test]
    fn finds_the_program_beside_the_screen() {
        let directory = TempDir::new();
        let root = fs::canonicalize(&*directory).unwrap();
        for name in ["v1", "bin", "other"] {
            fs::create_dir(root.join(name)).unwrap();
        }
        let screen = root.join("v1/ccstatusline-rust-config");
        let program = root.join("v1").join(file_name());
        fs::write(&screen, "").unwrap();
        let find = |screen: &Path, directories: &[&str]| {
            let directories = directories.iter().map(|name| root.join(name));
            find_program(screen, &std::env::join_paths(directories).unwrap())
        };
        assert_eq!(find(&screen, &[]), None);
        fs::write(&program, "").unwrap();
        fs::write(root.join("other").join(file_name()), "").unwrap();
        assert_eq!(find(&screen, &["other"]), Some(program.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let link = root.join("bin/ccstatusline-rust");
            symlink(&program, &link).unwrap();
            assert_eq!(find(&screen, &["other", "bin"]), Some(link));
            // Only the screen is linked
            let linked_screen = root.join("other/ccstatusline-rust-config");
            symlink(&screen, &linked_screen).unwrap();
            fs::remove_file(root.join("other/ccstatusline-rust")).unwrap();
            assert_eq!(find(&linked_screen, &[]), Some(program));
        }
    }

    #[cfg(unix)]
    #[test]
    fn quotes_paths_in_the_command() {
        let command = |program: &str, settings: Option<&str>| {
            command(Path::new(program), settings.map(Path::new), None).unwrap()
        };
        assert_eq!(
            command("/a/ccstatusline-rust", None),
            "/a/ccstatusline-rust"
        );
        let quoted = command("/a b/ccstatusline-rust", Some("/it's/$x.json"));
        assert_eq!(
            quoted,
            r"'/a b/ccstatusline-rust' --config '/it'\''s/$x.json'"
        );
        assert!(is_ours(&quoted));
        assert_eq!(
            split_words(&quoted, "/home"),
            ["/a b/ccstatusline-rust", "--config", "/it's/$x.json"]
        );
    }

    #[test]
    fn writes_windows_paths_for_every_shell() {
        const HOME: &str = r"C:\Users\A B";
        for (path, expected) in [
            (r"C:\Users\A B\.cargo\bin\x.exe", "~/.cargo/bin/x.exe"),
            (r"C:\Users\A B\c d\x.json", "~/'c d/x.json'"),
            (r"C:\Users\A BC\x.exe", "'C:/Users/A BC/x.exe'"),
            (r"\\?\D:\bin\x.exe", "D:/bin/x.exe"),
            (r"\\?\UNC\server\share\x.exe", "//server/share/x.exe"),
            (r"D:\a,b\@$x.exe", "'D:/a,b/@$x.exe'"),
            (r"D:\日本\x.exe", "D:/日本/x.exe"),
        ] {
            let word = windows_word(path, Some(HOME));
            assert_eq!(word.as_deref(), Some(expected), "{path}");
        }
        assert_eq!(windows_word(r"C:\x.exe", None).unwrap(), "C:/x.exe");
        for path in [
            r"C:\it's\x.exe",
            "C:\\it\u{2019}s\\x.exe",
            "C:\\a\nb\\x.exe",
            r"C:\Users\A B\it's\x.exe",
            r"bin\x.exe",
            r"\\?\Volume{1}\x.exe",
        ] {
            assert_eq!(windows_word(path, Some(HOME)), None, "{path}");
        }
    }

    #[test]
    fn knows_its_own_command() {
        for command in [
            "ccstatusline-rust",
            "~/bin/ccstatusline-rust --config x",
            "TZ=UTC A= '/a b/ccstatusline-rust'",
        ] {
            assert!(is_ours(command), "{command}");
        }
        for command in [
            "",
            "npx -y ccstatusline@latest",
            "node /src/ccstatusline-rust/dist/ccstatusline.js",
            "ccstatusline-rust-config",
            "cd ~/src/ccstatusline-rust && ./my-line.sh",
            "cat /a=b/ccstatusline-rust",
        ] {
            assert!(!is_ours(command), "{command}");
        }
    }

    #[test]
    fn installs_and_uninstalls() {
        let setup = Setup::new(None);
        install("ccstatusline-rust", false, &setup.system).unwrap();
        let line = json!({"type": "command", "command": "ccstatusline-rust", "padding": 0});
        assert_eq!(setup.settings(), json!({"statusLine": line}));
        uninstall(&setup.system).unwrap();
        assert_eq!(setup.settings(), json!({}));
    }

    #[test]
    fn keeps_the_other_settings() {
        const ORIGINAL: &str = r#"{"a":1,"statusLine":{"command":"mine","x":2},"b":3}"#;
        let setup = Setup::new(Some(ORIGINAL));
        // One of another tool stays
        uninstall(&setup.system).unwrap();
        assert_eq!(setup.read("settings.json"), ORIGINAL);
        install("ccstatusline-rust", true, &setup.system).unwrap();
        assert_eq!(setup.read("settings.json.orig"), ORIGINAL);
        assert_eq!(setup.read("settings.json.bak"), ORIGINAL);
        let settings = setup.settings();
        assert_eq!(settings["statusLine"]["refreshInterval"], 10);
        let keys: Vec<_> = settings.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["a", "statusLine", "b"]);
        uninstall(&setup.system).unwrap();
        assert_eq!(setup.settings(), json!({"a": 1, "b": 3}));
        // The one from before the first time is still there
        for _ in 0..2 {
            install("ccstatusline-rust", true, &setup.system).unwrap();
            assert_eq!(setup.read("settings.json.orig"), ORIGINAL);
        }
        let other = r#"{"statusLine":{"command":"another"}}"#;
        fs::write(setup.directory.join("settings.json"), other).unwrap();
        install("ccstatusline-rust", true, &setup.system).unwrap();
        assert_eq!(setup.read("settings.json.orig"), other);
    }

    #[test]
    fn keeps_a_refresh_interval() {
        for can_refresh in [true, false] {
            let setup = Setup::new(Some(r#"{"statusLine":{"refreshInterval":3}}"#));
            install("x", can_refresh, &setup.system).unwrap();
            assert_eq!(setup.settings()["statusLine"]["refreshInterval"], 3);
        }
    }

    #[test]
    fn removes_its_hooks() {
        let other = json!({"hooks": [{"type": "command", "command": "other"}]});
        let original = json!({"hooks": {"PreToolUse": [other]}}).to_string();
        let setup = Setup::new(Some(&original));
        let home = setup.system.home_dir().unwrap();
        install("ccstatusline-rust", false, &setup.system).unwrap();
        let settings = json!({"lines": [[{"type": "skills"}]]});
        claude_hooks::sync(
            &settings,
            &settings_file::default_path(&home),
            &setup.system,
        )
        .unwrap();
        assert!(
            setup
                .read("settings.json")
                .contains("ccstatusline-rust --hook")
        );
        uninstall(&setup.system).unwrap();
        assert_eq!(setup.settings().to_string(), original);
    }

    #[test]
    fn leaves_what_it_cannot_read_alone() {
        for content in ["{ invalid", "[]", "null"] {
            let setup = Setup::new(Some(content));
            let error = install("x", false, &setup.system).unwrap_err();
            assert!(error.ends_with("fix or remove it, then install again."));
            assert!(uninstall(&setup.system).is_err());
            assert_eq!(setup.read("settings.json"), content);
            assert_eq!(fs::read_dir(&*setup.directory).unwrap().count(), 1);
        }
    }
}
