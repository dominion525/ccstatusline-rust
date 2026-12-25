//! Keeps the hooks in Claude Code's settings that widgets need.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::claude_settings::config_dir;
use crate::system::System;
use crate::{cache_file, js, json, node, settings_file};

/// Marks the hooks that are ours.
const TAG: &str = "ccstatusline-managed";

/// The events and matchers that the skills widget needs, the only one with hooks.
const SKILLS_HOOKS: [(&str, Option<&str>); 2] =
    [("PreToolUse", Some("Skill")), ("UserPromptSubmit", None)];

#[derive(Debug, PartialEq)]
pub enum Synced {
    UpToDate,
    /// Widgets need hooks, but this status line command may be another tool.
    LeftOut {
        status_command: String,
    },
}

/// Points our hooks at the status line command, for the widgets that need them.
/// Leaves settings that aren't as Claude Code has them alone.
pub fn sync(settings: &Value, settings_path: &Path, system: &dyn System) -> Option<Synced> {
    let path = config_dir(system)?.join("settings.json");
    let original = match path.exists() {
        true => Some(node::read_text(&path)?),
        false => None,
    };
    let mut claude = json::parse(original.as_deref().unwrap_or("{}")).ok()?;
    let members = claude.as_object_mut()?;
    let mut hooks = match members.get("hooks") {
        None | Some(Value::Null) => Map::new(),
        Some(hooks) => hooks.as_object()?.clone(),
    };
    remove_ours(&mut hooks);

    let command = match members
        .get("statusLine")
        .and_then(|line| line.get("command"))
    {
        None | Some(Value::Null) => "",
        Some(command) => command.as_str()?,
    };
    let mut synced = Synced::UpToDate;
    let mut lines = settings["lines"].as_array()?.iter();
    let has_skills = lines.any(|line| {
        let mut items = line.as_array().into_iter().flatten();
        items.any(|item| item["type"] == "skills")
    });
    // Another tool's command would run on each event, and could add to the prompt
    if command.contains("ccstatusline") {
        let current = std::env::current_dir().ok()?;
        let used = settings_path_of(command, &current, &system.home_dir()?)?;
        let saved = node::resolve(&current, settings_path.to_str()?);
        // The hooks go with the settings that the command uses
        if fs::canonicalize(&used).unwrap_or(used) != fs::canonicalize(&saved).unwrap_or(saved) {
            return None;
        }
        for (event, matcher) in SKILLS_HOOKS.iter().filter(|_| has_skills) {
            let mut hook = json!({
                "_tag": TAG,
                "hooks": [{"type": "command", "command": format!("{command} --hook")}],
            });
            if let Some(matcher) = matcher {
                hook["matcher"] = (*matcher).into();
            }
            let entries = hooks.entry(*event).or_insert(Value::Null);
            if entries.is_null() {
                *entries = json!([]);
            }
            entries.as_array_mut()?.push(hook);
        }
    } else if has_skills && !command.is_empty() {
        synced = Synced::LeftOut {
            status_command: command.to_owned(),
        };
    }

    if hooks.is_empty() {
        members.shift_remove("hooks");
    } else {
        members.insert("hooks".into(), hooks.into());
    }
    save(&path, original.as_deref(), &claude).ok()?;
    Some(synced)
}

fn save(path: &Path, original: Option<&str>, settings: &Value) -> io::Result<()> {
    if let Some(original) = original {
        let backup = cache_file::with_suffix(path, ".bak");
        // The original goes on without a backup too
        if let Err(error) = settings_file::back_up(path, &backup, original.as_bytes()) {
            eprintln!("Failed to backup Claude settings: {error}");
        }
    }
    settings_file::replace(path, &json::stringify_pretty(settings))
}

/// Removes the hooks with our tag, and those that older versions added without.
fn remove_ours(hooks: &mut Map<String, Value>) {
    hooks.retain(|_, entries| {
        let Some(entries) = entries.as_array_mut() else {
            return true;
        };
        entries.retain_mut(|entry| {
            if entry.get("_tag").is_some_and(|tag| tag == TAG) {
                return false;
            }
            let Some(commands) = entry.get_mut("hooks").and_then(Value::as_array_mut) else {
                return true;
            };
            let count = commands.len();
            commands.retain(|hook| {
                let command = hook.get("command").and_then(Value::as_str);
                !command.is_some_and(is_our_hook)
            });
            commands.len() == count || !commands.is_empty()
        });
        !entries.is_empty()
    });
}

/// `/ccstatusline.* --hook(?:\s|$)/`
fn is_our_hook(command: &str) -> bool {
    command.split(js::is_line_terminator).any(|line| {
        let after_name = line.split_once("ccstatusline").map_or("", |(_, rest)| rest);
        let mut after_flags = after_name.split(" --hook").skip(1);
        after_flags.any(|rest| rest.is_empty() || rest.starts_with(js::is_whitespace))
    })
}

/// The settings file that a status line command uses. `None` when it stops for
/// want of a path.
fn settings_path_of(command: &str, current: &Path, home: &Path) -> Option<PathBuf> {
    let mut words = split_words(command, home.to_str()?).into_iter();
    if !words.any(|word| word == "--config") {
        return Some(settings_file::default_path(home));
    }
    let path = words.next()?;
    let is_path = !path.is_empty() && !path.starts_with("--");
    is_path.then(|| node::resolve(current, &path))
}

/// The words of a command as a POSIX shell passes them on, with the home
/// directory filled in.
fn split_words(command: &str, home: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut rest = command;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let next = rest.chars().next();
        if quote.is_none() && js::is_whitespace(c) {
            words.extend(word.take());
            continue;
        }
        let starts_word = word.is_none();
        let word = word.get_or_insert_default();
        if quote == Some(c) {
            quote = None;
        } else if quote.is_none() && matches!(c, '"' | '\'') {
            quote = Some(c);
        } else if c == '\\'
            && let Some(next) = next
            && (quote.is_none() || quote == Some('"') && "\"\\$`".contains(next))
        {
            word.push(next);
            rest = &rest[next.len_utf8()..];
        } else if c == '~'
            && quote.is_none()
            && starts_word
            && next.is_none_or(|next| next == '/' || js::is_whitespace(next))
        {
            word.push_str(home);
        } else if c == '$'
            && quote != Some('\'')
            && let Some(after) = after_home_variable(rest)
        {
            word.push_str(home);
            rest = after;
        } else {
            word.push(c);
        }
    }
    words.extend(word);
    words
}

/// What follows `HOME` or `{HOME}`.
fn after_home_variable(text: &str) -> Option<&str> {
    text.strip_prefix("{HOME}").or_else(|| {
        let goes_on = |c: char| c.is_ascii_alphanumeric() || c == '_';
        (text.strip_prefix("HOME")).filter(|after| !after.starts_with(goes_on))
    })
}

/// Ported from src/utils/__tests__/hooks.test.ts. More settings are compared with
/// the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir};

    #[test]
    fn splits_a_command_as_a_shell_does() {
        for (command, expected) in [
            ("a  b\tc", vec!["a", "b", "c"]),
            (r#"'a b' "c d"e '' """#, vec!["a b", "c de", "", ""]),
            (r#"a\ b "\$x\y" '\' \"#, vec!["a b", r"$x\y", r"\", r"\"]),
            (
                "~ ~/a ~b a~ '~'/a \"~\"",
                vec!["/h", "/h/a", "~b", "a~", "~/a", "~"],
            ),
            (
                r#"$HOME/a "${HOME}b" $HOMES '$HOME' \$HOME $"#,
                vec!["/h/a", "/hb", "$HOMES", "$HOME", "$HOME", "$"],
            ),
            (" 'open", vec!["open"]),
        ] {
            assert_eq!(split_words(command, "/h"), expected, "{command}");
        }
    }

    #[test]
    fn finds_the_settings_of_a_command() {
        let path = |command| settings_path_of(command, Path::new("/now"), Path::new("/h"));
        let default = Some("/h/.config/ccstatusline/settings.json".into());
        assert_eq!(path("ccstatusline"), default);
        assert_eq!(path("bash -c 'ccstatusline --config x'"), default);
        assert_eq!(
            path("ccstatusline --config a.json"),
            Some("/now/a.json".into())
        );
        assert_eq!(path("ccstatusline --config ~/'a b'"), Some("/h/a b".into()));
        for command in ["x --config", "x --config ''", "x --config --hook"] {
            assert_eq!(path(command), None, "{command}");
        }
    }

    #[test]
    fn recognizes_hooks_of_older_versions() {
        for command in [
            "bunx -y ccstatusline@latest --hook",
            "ccstatusline --hooks --hook x",
            "x\nccstatusline --hook\ny",
        ] {
            assert!(is_our_hook(command), "{command}");
        }
        for command in [
            "ccstatusline --hooks",
            "ccstatusline\n --hook",
            "x --hook",
            " --hook ccstatusline",
        ] {
            assert!(!is_our_hook(command), "{command}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn follows_links_and_keeps_the_settings_private() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = TempDir::new();
        let mut system = FakeSystem::new([]);
        system.set_env("CLAUDE_CONFIG_DIR", directory.to_str().unwrap());
        let target = directory.join("target.json");
        fs::write(&target, "{}").unwrap();
        for name in ["alias.json", "other.json"] {
            symlink(&target, directory.join(name)).unwrap();
        }
        let path = directory.join("settings.json");
        let command = format!(
            "ccstatusline --config '{}'",
            directory.join("alias.json").display()
        );
        let content = json!({"statusLine": {"command": command}}).to_string();
        fs::write(&path, &content).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();

        let skills = json!({"lines": [[], [{"type": "skills"}]]});
        for name in ["target.json", "other.json", "alias.json"] {
            let synced = sync(&skills, &directory.join(name), &system);
            assert_eq!(synced, Some(Synced::UpToDate));
            let saved: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            assert_eq!(saved["hooks"]["PreToolUse"].as_array().unwrap().len(), 1);
            assert_eq!(
                saved["hooks"]["UserPromptSubmit"].as_array().unwrap().len(),
                1
            );
        }
        for file in [&path, &directory.join("settings.json.bak")] {
            let mode = fs::metadata(file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", file.display());
        }
        let before = fs::read_to_string(&path).unwrap();
        assert_eq!(sync(&skills, &directory.join("else.json"), &system), None);
        assert_eq!(fs::read_to_string(&path).unwrap(), before);
        let synced = sync(&json!({"lines": [[]]}), &target, &system);
        assert_eq!(synced, Some(Synced::UpToDate));
        let saved = fs::read_to_string(&path).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&saved).unwrap().to_string(),
            content
        );
    }

    #[test]
    fn names_a_command_that_may_be_another_tool() {
        let directory = TempDir::new();
        let mut system = FakeSystem::new([]);
        system.set_env("CLAUDE_CONFIG_DIR", directory.to_str().unwrap());
        let sync_with = |claude: Value, kind: &str| {
            fs::write(directory.join("settings.json"), claude.to_string()).unwrap();
            let settings = json!({"lines": [[{"type": kind}]]});
            sync(&settings, &directory.join("ours.json"), &system)
        };
        let other = || json!({"statusLine": {"command": "~/line.sh"}});
        let status_command = "~/line.sh".to_owned();
        assert_eq!(
            sync_with(other(), "skills"),
            Some(Synced::LeftOut { status_command })
        );
        assert_eq!(sync_with(other(), "model"), Some(Synced::UpToDate));
        assert_eq!(sync_with(json!({}), "skills"), Some(Synced::UpToDate));
    }
}
