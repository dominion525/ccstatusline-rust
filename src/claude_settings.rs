//! What Claude Code keeps in its settings files.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::status::StatusJson;
use crate::system::System;
use crate::{cache_file, json, node, repository_file, settings_file};

/// Claude Code's config directory.
pub fn config_dir(system: &dyn System) -> Option<PathBuf> {
    let current = std::env::current_dir().unwrap_or_default();
    if let Some(configured) = system.env("CLAUDE_CONFIG_DIR")
        && !configured.is_empty()
    {
        let resolved = node::resolve(&current, &configured);
        // One yet to be made counts, but not a file
        if resolved.is_dir() || !resolved.exists() {
            return Some(resolved);
        }
    }
    let home = system.home_dir()?;
    Some(node::resolve(&current, home.to_str()?).join(".claude"))
}

/// The settings files that can hold a setting, from the one that counts most:
/// the project's, then the user's.
fn paths(status: &StatusJson, system: &dyn System) -> Vec<PathBuf> {
    let current = std::env::current_dir().unwrap_or_default();
    let project = match status.settings_directory() {
        Some(directory) => node::resolve(&current, directory),
        None => current,
    };
    let directories = [Some(project.join(".claude")), config_dir(system)];
    directories
        .into_iter()
        .flatten()
        .flat_map(|directory| {
            ["settings.local.json", "settings.json"].map(|name| directory.join(name))
        })
        .collect()
}

/// A missing file is `None`, one that isn't JSON `null`.
fn read(path: &Path) -> Option<Value> {
    match repository_file::read(path) {
        Ok(content) => Some(json::parse(&String::from_utf8_lossy(&content)).unwrap_or_default()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => Some(Value::Null),
    }
}

/// The command that Claude Code runs for its status line.
#[derive(Debug, PartialEq)]
pub struct StatusLine {
    pub command: String,
    /// In seconds.
    pub refresh_interval: Option<Value>,
}

/// `None` without one, or if the settings can't be read.
pub fn status_line(system: &dyn System) -> Option<StatusLine> {
    let text = node::read_text(&config_dir(system)?.join("settings.json"))?;
    let settings = json::parse(&text).ok()?;
    let line = settings.get("statusLine")?;
    let interval = line.get("refreshInterval");
    Some(StatusLine {
        command: line.get("command")?.as_str()?.to_owned(),
        refresh_interval: interval.filter(|interval| !interval.is_null()).cloned(),
    })
}

/// Sets the seconds between two runs of the status line, or removes them. Fails
/// without a status line, and leaves a file that can't be read as it is.
pub fn set_refresh_interval(seconds: Option<u64>, system: &dyn System) -> io::Result<()> {
    let unusable = || io::Error::from(io::ErrorKind::InvalidData);
    let directory = config_dir(system).ok_or_else(unusable)?;
    let path = directory.join("settings.json");
    let original = node::read_text(&path).ok_or_else(unusable)?;
    let mut settings = json::parse(&original).map_err(|_| unusable())?;
    let line = settings
        .get_mut("statusLine")
        .and_then(Value::as_object_mut);
    let line = line.ok_or_else(unusable)?;
    match seconds {
        Some(seconds) => {
            line.insert("refreshInterval".into(), seconds.into());
        }
        None => {
            line.shift_remove("refreshInterval");
        }
    }
    save(&path, Some(&original), &settings)
}

/// Keeps a copy of the original beside it.
pub fn save(path: &Path, original: Option<&str>, settings: &Value) -> io::Result<()> {
    if let Some(original) = original {
        let backup = cache_file::with_suffix(path, ".bak");
        // The original goes on without a backup too
        if let Err(error) = settings_file::back_up(path, &backup, original.as_bytes()) {
            eprintln!("Failed to backup Claude settings: {error}");
        }
    }
    settings_file::replace(path, &json::stringify_pretty(settings))
}

/// Whether the feature with that key is on. `None` without any settings.
pub fn is_enabled(key: &str, status: &StatusJson, system: &dyn System) -> Option<bool> {
    let mut has_settings = false;
    for path in paths(status, system) {
        let Some(settings) = read(&path) else {
            continue;
        };
        has_settings = true;
        let enabled = settings.get(key).and_then(|feature| feature.get("enabled"));
        if let Some(enabled) = enabled.and_then(Value::as_bool) {
            return Some(enabled);
        }
    }
    has_settings.then_some(false)
}

/// The thinking effort the user chose for all sessions.
pub fn effort_level(system: &dyn System) -> Option<String> {
    let settings = read(&config_dir(system)?.join("settings.json"))?;
    Some(settings.get("effortLevel")?.as_str()?.to_owned())
}

/// When Claude Code compacts the context by itself.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AutoCompact {
    pub is_enabled: Option<bool>,
    /// The tokens it takes the context window to have.
    pub window: Option<f64>,
}

pub fn auto_compact(status: &StatusJson, system: &dyn System) -> AutoCompact {
    let enabled = |settings: &Value| settings.get("autoCompactEnabled")?.as_bool();
    let mut found = AutoCompact::default();
    for path in paths(status, system) {
        let settings = read(&path).unwrap_or_default();
        found.is_enabled = found.is_enabled.or_else(|| enabled(&settings));
        found.window = found.window.or_else(|| {
            let window = settings.get("autoCompactWindow")?.as_f64()?;
            let is_valid = window.fract() == 0.0 && (100_000.0..=1_000_000.0).contains(&window);
            is_valid.then_some(window)
        });
        if found.is_enabled.is_some() && found.window.is_some() {
            return found;
        }
    }
    // Where older versions kept it. Claude Code's own file has no limit in size.
    found.is_enabled = found
        .is_enabled
        .or_else(|| enabled(&json::read(&state_path(system)?)?));
    found
}

/// The email address of the account at the last login. It stays when the
/// credentials change underneath.
pub fn last_login_email(system: &dyn System) -> Option<String> {
    let state = json::read(&state_path(system)?)?;
    let email = state.get("oauthAccount")?.get("emailAddress")?.as_str()?;
    (!email.is_empty()).then(|| email.to_owned())
}

/// `.claude.json`, which is beside the default config directory but inside a
/// configured one.
fn state_path(system: &dyn System) -> Option<PathBuf> {
    let directory = config_dir(system)?;
    let configured = system.env("CLAUDE_CONFIG_DIR").unwrap_or_default();
    let current = std::env::current_dir().unwrap_or_default();
    let is_configured = !configured.is_empty() && directory == node::resolve(&current, &configured);
    let parent = if is_configured {
        &directory
    } else {
        directory.parent()?
    };
    Some(parent.join(".claude.json"))
}

/// Whether the session is controlled remotely. `None` if Claude Code has no
/// record of the session.
pub fn is_remote_controlled(session_id: &str, system: &dyn System) -> Option<bool> {
    if session_id.is_empty() {
        return None;
    }
    let entries = fs::read_dir(config_dir(system)?.join("sessions")).ok()?;
    let mut paths: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.as_os_str().as_encoded_bytes().ends_with(b".json"))
        .collect();
    // As Node lists them
    paths.sort();
    paths.iter().find_map(|path| {
        let session = json::read(path)?;
        if session.get("sessionId")? != session_id {
            return None;
        }
        match session.get("bridgeSessionId") {
            None | Some(Value::Null) => Some(false),
            Some(Value::String(bridge)) => Some(!bridge.is_empty()),
            Some(_) => None,
        }
    })
}

/// The cases of src/utils/__tests__/claude-settings.test.ts for what is here.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir};

    /// A user's config directory and a project, with these files in them.
    struct Setup {
        directory: TempDir,
        system: FakeSystem,
        status: StatusJson,
    }

    impl Setup {
        fn new(files: &[(&str, &str)]) -> Self {
            let directory = TempDir::new();
            for (path, content) in files {
                let path = directory.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, content).unwrap();
            }
            let mut system = FakeSystem::new([]);
            let user = directory.join("user");
            system.set_env("CLAUDE_CONFIG_DIR", user.to_str().unwrap());
            let project = directory.join("project");
            let status = serde_json::json!({ "workspace": { "project_dir": project } });
            Setup {
                status: StatusJson::parse(&status.to_string()).unwrap(),
                system,
                directory,
            }
        }

        fn is_enabled(&self) -> Option<bool> {
            is_enabled("voice", &self.status, &self.system)
        }

        fn auto_compact(&self) -> (Option<bool>, Option<f64>) {
            let found = auto_compact(&self.status, &self.system);
            (found.is_enabled, found.window)
        }
    }

    const USER: &str = "user/settings.json";
    const USER_LOCAL: &str = "user/settings.local.json";
    const PROJECT: &str = "project/.claude/settings.json";
    const PROJECT_LOCAL: &str = "project/.claude/settings.local.json";
    const ON: &str = r#"{"voice":{"enabled":true}}"#;
    const OFF: &str = r#"{"voice":{"enabled":false}}"#;

    #[test]
    fn reads_whether_a_feature_is_on() {
        assert_eq!(Setup::new(&[]).is_enabled(), None);
        for (settings, expected) in [
            (ON, true),
            (OFF, false),
            ("{}", false),
            (r#"{"voice":{"mode":"hold"}}"#, false),
            (r#"{"voice":"yes"}"#, false),
            (r#"{"voice":{"enabled":"yes"}}"#, false),
            ("{ invalid", false),
        ] {
            let setup = Setup::new(&[(USER, settings)]);
            assert_eq!(setup.is_enabled(), Some(expected), "{settings}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn does_not_read_without_end() {
        let setup = Setup::new(&[(USER, ON)]);
        let project = setup.directory.join("project/.claude");
        fs::create_dir_all(&project).unwrap();
        std::os::unix::fs::symlink("/dev/zero", project.join("settings.json")).unwrap();
        assert_eq!(setup.is_enabled(), Some(true));
    }

    #[test]
    fn prefers_the_project_and_local_settings() {
        for files in [
            [(USER, OFF), (USER_LOCAL, ON)],
            [(USER_LOCAL, OFF), (PROJECT, ON)],
            [(PROJECT, OFF), (PROJECT_LOCAL, ON)],
            [(USER, ON), (PROJECT_LOCAL, "{}")],
            [(USER, ON), (PROJECT, "{ invalid")],
        ] {
            assert_eq!(Setup::new(&files).is_enabled(), Some(true), "{files:?}");
        }
    }

    #[test]
    fn reads_the_compaction_settings_one_by_one() {
        assert_eq!(Setup::new(&[]).auto_compact(), (None, None));
        let files = [
            (
                USER,
                r#"{"autoCompactEnabled":false,"autoCompactWindow":500000}"#,
            ),
            (PROJECT, r#"{"autoCompactWindow":200000}"#),
            (
                PROJECT_LOCAL,
                r#"{"autoCompactEnabled":true,"autoCompactWindow":"x"}"#,
            ),
        ];
        let setup = Setup::new(&files);
        assert_eq!(setup.auto_compact(), (Some(true), Some(200_000.0)));
        for window in ["99999", "1000001", "200000.5", "null"] {
            let settings = format!(r#"{{"autoCompactWindow":{window}}}"#);
            let setup = Setup::new(&[(USER, &settings)]);
            assert_eq!(setup.auto_compact(), (None, None), "{window}");
        }
    }

    #[test]
    fn falls_back_to_the_older_compaction_setting() {
        const OLD: &str = "user/.claude.json";
        const DISABLED: &str = r#"{"autoCompactEnabled":false}"#;
        let setup = Setup::new(&[(OLD, DISABLED)]);
        assert_eq!(setup.auto_compact(), (Some(false), None));
        let setup = Setup::new(&[(OLD, DISABLED), (USER, r#"{"autoCompactEnabled":true}"#)]);
        assert_eq!(setup.auto_compact(), (Some(true), None));
        let padding = " ".repeat(repository_file::MAX_BYTES as usize);
        let setup = Setup::new(&[(OLD, &(DISABLED.to_owned() + &padding))]);
        assert_eq!(setup.auto_compact(), (Some(false), None));
    }

    #[test]
    fn finds_the_older_setting_beside_the_default_directory() {
        let directory = TempDir::new();
        let file = directory.join("file");
        fs::write(&file, "").unwrap();
        let mut system = FakeSystem::new([]);
        // Not a directory, so the default one is used
        system.set_env("CLAUDE_CONFIG_DIR", file.to_str().unwrap());
        let expected = system.home_dir().unwrap().join(".claude.json");
        assert_eq!(state_path(&system), Some(expected));
    }

    #[test]
    fn finds_the_session_among_the_running_ones() {
        let setup = Setup::new(&[
            ("user/sessions/1.json", "{ invalid"),
            (
                "user/sessions/2.json",
                r#"{"sessionId":"off","bridgeSessionId":null}"#,
            ),
            (
                "user/sessions/3.json",
                r#"{"sessionId":"on","bridgeSessionId":"b"}"#,
            ),
            (
                "user/sessions/4.json",
                r#"{"sessionId":"empty","bridgeSessionId":""}"#,
            ),
            ("user/sessions/5.json", r#"{"sessionId":"absent"}"#),
            (
                "user/sessions/6.json",
                r#"{"sessionId":"odd","bridgeSessionId":5}"#,
            ),
            ("user/sessions/7.txt", r#"{"sessionId":"text"}"#),
        ]);
        for (id, expected) in [
            ("on", Some(true)),
            ("off", Some(false)),
            ("empty", Some(false)),
            ("absent", Some(false)),
            ("odd", None),
            ("text", None),
            ("other", None),
            ("", None),
        ] {
            assert_eq!(is_remote_controlled(id, &setup.system), expected, "{id}");
        }
        drop(setup.directory);
        assert_eq!(is_remote_controlled("on", &setup.system), None);
    }

    #[test]
    fn sets_the_refresh_interval() {
        const LINE: &str = r#"{"a":1,"statusLine":{"command":"c","refreshInterval":10},"b":2}"#;
        let setup = Setup::new(&[(USER, LINE)]);
        let read = |name: &str| fs::read_to_string(setup.directory.join(name)).unwrap();
        let interval = || status_line(&setup.system).unwrap().refresh_interval;
        assert_eq!(status_line(&setup.system).unwrap().command, "c");
        assert_eq!(interval(), Some(10.into()));
        set_refresh_interval(Some(5), &setup.system).unwrap();
        let expected = LINE.replace("10", "5");
        let compact = json::parse(&read(USER)).unwrap().to_string();
        assert_eq!(compact, expected);
        assert_eq!(read("user/settings.json.bak"), LINE);
        set_refresh_interval(None, &setup.system).unwrap();
        assert_eq!(interval(), None);
    }

    #[test]
    fn leaves_settings_without_a_status_line_alone() {
        for content in ["{ invalid", "{}", r#"{"statusLine":"x"}"#] {
            let setup = Setup::new(&[(USER, content)]);
            assert_eq!(status_line(&setup.system), None);
            assert!(set_refresh_interval(Some(5), &setup.system).is_err());
            let path = setup.directory.join(USER);
            assert_eq!(fs::read_to_string(path).unwrap(), content);
        }
        let setup = Setup::new(&[]);
        assert!(set_refresh_interval(Some(5), &setup.system).is_err());
        assert!(!setup.directory.join(USER).exists());
    }

    #[test]
    fn finds_the_config_directory() {
        let mut system = FakeSystem::new([]);
        let home = system.home_dir().unwrap();
        let default = home.join(".claude");
        std::fs::write(home.join("file"), "").unwrap();
        for (configured, expected) in [
            (String::new(), default.clone()),
            (format!("{}/x/../new/", home.display()), home.join("new")),
            (home.display().to_string(), home.clone()),
            (home.join("file").display().to_string(), default.clone()),
        ] {
            system.set_env("CLAUDE_CONFIG_DIR", &configured);
            assert_eq!(config_dir(&system), Some(expected), "{configured}");
        }
    }
}
