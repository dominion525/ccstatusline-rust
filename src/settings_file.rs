//! Reads settings.json, or stands in for it when it is missing or invalid.

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::settings::Settings;
use crate::{Error, cache_file, json, migrations};

/// What the original writes on its first run, byte for byte.
const DEFAULTS: &str = include_str!("default-settings.json");

#[derive(Debug)]
pub struct Loaded {
    pub settings: Settings,
    /// Whether the settings are the defaults because the user's can't be used.
    pub is_fallback: bool,
}

/// Writes the defaults when there is no file. One of an older format is replaced,
/// once there is a backup. Never changes one that is invalid.
pub fn load(path: &Path) -> Result<Loaded, Error> {
    if !path.exists() {
        match replace(path, DEFAULTS) {
            Ok(()) => eprintln!("Default settings written to {}", path.display()),
            Err(error) => eprintln!("Failed to write default settings: {error}"),
        }
        return Ok(Loaded {
            settings: defaults(),
            is_fallback: false,
        });
    }
    match read(path) {
        Ok(settings) => Ok(Loaded {
            settings,
            is_fallback: false,
        }),
        Err(error @ Error::InvalidSettings(_)) => {
            eprintln!("{error}, using defaults");
            Ok(Loaded {
                settings: defaults(),
                is_fallback: true,
            })
        }
        Err(error) => Err(error),
    }
}

fn read(path: &Path) -> Result<Settings, Error> {
    let original = fs::read(path).map_err(invalid)?;
    let mut value = json::parse(&String::from_utf8_lossy(&original)).map_err(invalid)?;
    let replaced_version = migrations::migrate(&mut value)?;
    if !is_valid(&value) {
        return Err(invalid("not in a valid format"));
    }
    let content = replaced_version.map(|_| json::stringify_pretty(&value));
    let settings = from_valid(value)?;
    if let (Some(version), Some(content)) = (replaced_version, content) {
        let backup = cache_file::with_suffix(path, &format!(".v{}.bak", json::number(version)));
        // Without a backup, the converted settings are for this render only
        if back_up(path, &backup, &original).is_ok() {
            replace(path, &content).map_err(invalid)?;
        }
    }
    Ok(settings)
}

fn invalid(reason: impl ToString) -> Error {
    Error::InvalidSettings(reason.to_string())
}

fn defaults() -> Settings {
    from_valid(default_values()).expect("valid defaults")
}

fn default_values() -> Value {
    serde_json::from_str(DEFAULTS).expect("valid defaults")
}

fn from_valid(mut settings: Value) -> Result<Settings, Error> {
    if settings.get("lines").is_none() {
        settings["lines"] = default_values()["lines"].take();
    }
    Settings::from_value(settings)
}

/// Copies the settings byte for byte, readable by no more users than they are.
fn back_up(path: &Path, backup: &Path, original: &[u8]) -> io::Result<()> {
    // A file that exists would keep its own permissions
    match fs::remove_file(backup) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => write_with_permissions_of(path, backup, original),
    }
}

/// Goes through a temporary file, so that no other render reads half of it.
fn replace(path: &Path, content: &str) -> io::Result<()> {
    let directory = path.parent().unwrap_or(path);
    fs::create_dir_all(directory)?;
    // A link stays a link, also one that leads nowhere yet
    let target = match fs::read_link(path) {
        Ok(link) => fs::canonicalize(path).unwrap_or_else(|_| directory.join(link)),
        Err(_) => path.to_owned(),
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let now_ms = now.unwrap_or_default().as_millis();
    let suffix = format!(".{}.{now_ms}.tmp", std::process::id());
    let temporary = cache_file::with_suffix(&target, &suffix);
    let written = write_with_permissions_of(&target, &temporary, content.as_bytes())
        .and_then(|()| fs::rename(&temporary, &target));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Custom commands can hold credentials, so a private file must stay private.
fn write_with_permissions_of(like: &Path, path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mode = fs::metadata(like).map_or(0o666, |file| file.permissions().mode() & 0o777);
        options.mode(mode);
    }
    options.open(path)?.write_all(content)
}

type Check = fn(&Value) -> bool;

/// Whether the original takes the settings. It rejects all of them for one wrong
/// value, even one that has no effect.
fn is_valid(settings: &Value) -> bool {
    has_valid_members(
        settings,
        &[
            ("version", Value::is_number),
            ("lines", |lines| {
                let is_line: Check = |line| is_list(line, is_widget);
                is_list(lines, is_line) && lines != &Value::Array(Vec::new())
            }),
            ("colorLevel", |level| {
                [0.0, 1.0, 2.0, 3.0].map(Some).contains(&level.as_f64())
            }),
            ("defaultSeparator", Value::is_string),
            ("defaultPadding", Value::is_string),
            ("defaultPaddingSide", |side| {
                is_one_of(side, &["both", "left", "right"])
            }),
            ("inheritSeparatorColors", Value::is_boolean),
            ("overrideBackgroundColor", Value::is_string),
            ("overrideForegroundColor", Value::is_string),
            ("globalBold", Value::is_boolean),
            ("numberFormat", |formats| {
                let kinds = ["token", "speed", "percent", "memory", "cost"];
                has_valid_members(
                    formats,
                    &kinds.map(|kind| (kind, is_number_format as Check)),
                )
            }),
            ("gitCacheTtlSeconds", |ttl| is_up_to(ttl, 60.0)),
            ("terminalWidthCacheTtlSeconds", |ttl| is_up_to(ttl, 300.0)),
            ("customCommandCacheTtlSeconds", |ttl| is_up_to(ttl, 60.0)),
            ("minimalistMode", Value::is_boolean),
            ("powerline", is_powerline),
            ("updatemessage", |message| {
                has_valid_members(
                    message,
                    &[
                        ("message", |text| text.is_string() || text.is_null()),
                        ("remaining", |count| count.is_number() || count.is_null()),
                    ],
                )
            }),
            ("installation", is_installation),
        ],
    )
}

fn is_widget(widget: &Value) -> bool {
    widget["id"].is_string()
        && widget["type"].is_string()
        && has_valid_members(
            widget,
            &[
                ("color", Value::is_string),
                ("backgroundColor", Value::is_string),
                ("bold", Value::is_boolean),
                ("dim", |dim| dim.is_boolean() || dim == "parens"),
                ("numberFormat", is_number_format),
                ("character", Value::is_string),
                ("rawValue", Value::is_boolean),
                ("customText", Value::is_string),
                ("customSymbol", Value::is_string),
                ("commandPath", Value::is_string),
                ("maxWidth", Value::is_number),
                ("preserveColors", Value::is_boolean),
                ("timeout", Value::is_number),
                ("merge", |merge| merge.is_boolean() || merge == "no-padding"),
                ("excludeFromAutoAlign", Value::is_boolean),
                ("metadata", |metadata| {
                    let members = metadata.as_object();
                    members.is_some_and(|members| members.values().all(Value::is_string))
                }),
            ],
        )
}

fn is_number_format(format: &Value) -> bool {
    has_valid_members(
        format,
        &[
            ("style", |style| {
                is_one_of(style, &["precise", "compact", "whole"])
            }),
            ("decimals", |count| {
                is_up_to(count, 6.0) && count.as_f64().is_some_and(|count| count.fract() == 0.0)
            }),
        ],
    )
}

fn is_powerline(powerline: &Value) -> bool {
    let is_texts: Check = |texts| is_list(texts, Value::is_string);
    has_valid_members(
        powerline,
        &[
            ("enabled", Value::is_boolean),
            ("separators", is_texts),
            ("separatorInvertBackground", |flags| {
                is_list(flags, Value::is_boolean)
            }),
            ("startCaps", is_texts),
            ("endCaps", is_texts),
            ("theme", Value::is_string),
            ("autoAlign", Value::is_boolean),
            ("continueThemeAcrossLines", Value::is_boolean),
        ],
    )
}

/// How the original was installed, which only its TUI uses.
fn is_installation(installation: &Value) -> bool {
    let manager = &installation["packageManager"];
    let is_known = is_one_of(manager, &["npm", "bun"]);
    match installation["method"].as_str() {
        Some("auto-update") => is_known,
        Some("pinned") => {
            has_valid_members(installation, &[("installedVersion", Value::is_string)])
        }
        Some("self-managed" | "unknown") => {
            is_known || manager == "unknown" || installation.get("packageManager").is_none()
        }
        _ => false,
    }
}

/// Whether it is an object whose members, where it has them, pass their checks.
fn has_valid_members(value: &Value, checks: &[(&str, Check)]) -> bool {
    value.as_object().is_some_and(|members| {
        let mut checks = checks.iter();
        checks.all(|(name, is_valid)| members.get(*name).is_none_or(is_valid))
    })
}

fn is_list(value: &Value, is_valid: Check) -> bool {
    (value.as_array()).is_some_and(|items| items.iter().all(is_valid))
}

fn is_one_of(value: &Value, texts: &[&str]) -> bool {
    value.as_str().is_some_and(|text| texts.contains(&text))
}

fn is_up_to(value: &Value, max: f64) -> bool {
    (value.as_f64()).is_some_and(|number| (0.0..=max).contains(&number))
}

/// Ported from src/utils/__tests__/config.test.ts, except what the TUI
/// needs. More values are compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn names(directory: &Path) -> Vec<String> {
        let entries = fs::read_dir(directory).unwrap();
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<_> = names.collect();
        names.sort();
        names
    }

    #[test]
    fn writes_the_defaults_when_there_is_no_file() {
        let directory = TempDir::new();
        let path = directory.join("new/ccstatusline/settings.json");
        let loaded = load(&path).unwrap();
        assert!(!loaded.is_fallback);
        assert_eq!(loaded.settings.lines.len(), 3);
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULTS);
        assert_eq!(names(path.parent().unwrap()), ["settings.json"]);
        assert!(!load(&path).unwrap().is_fallback);
    }

    #[test]
    fn uses_the_defaults_when_it_cannot_write_them() {
        let directory = TempDir::new();
        fs::write(directory.join("file"), "").unwrap();
        let loaded = load(&directory.join("file/settings.json")).unwrap();
        assert!(!loaded.is_fallback);
        assert_eq!(loaded.settings.lines.len(), 3);
        assert_eq!(names(&directory), ["file"]);
    }

    #[cfg(unix)]
    #[test]
    fn writes_the_defaults_through_a_link() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        std::os::unix::fs::symlink("real.json", &path).unwrap();
        load(&path).unwrap();
        assert_eq!(names(&directory), ["real.json", "settings.json"]);
        assert!(path.is_symlink());
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULTS);
    }

    #[test]
    fn leaves_an_invalid_file_as_it_is() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        for content in ["{ invalid json", "[]", r#"{"version":4,"lines":[]}"#] {
            fs::write(&path, content).unwrap();
            let loaded = load(&path).unwrap();
            assert!(loaded.is_fallback, "{content}");
            assert_eq!(loaded.settings.lines.len(), 3);
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
        }
        assert_eq!(names(&directory), ["settings.json"]);
    }

    #[test]
    fn falls_back_when_the_file_cannot_be_read() {
        assert!(load(&TempDir::new()).unwrap().is_fallback);
    }

    const OLD: &str = r#"{"version":3,"lines":[[{"type":"git-branch","id":"b","metadata":{"hideNoGit":"true"}}]],"colorLevel":3.0,"x":[]}"#;

    #[test]
    fn converts_an_older_file_and_keeps_the_original() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        // Not all UTF-8, as an editor with another encoding leaves it
        let original = [OLD.as_bytes(), b"\n"].concat();
        let original = [&original[..OLD.len() - 1], b",\"y\":\"\xe9\"}\n"].concat();
        fs::write(&path, &original).unwrap();
        fs::write(directory.join("settings.json.v3.bak"), "older").unwrap();
        let loaded = load(&path).unwrap();
        assert!(!loaded.is_fallback);
        assert_eq!(loaded.settings.lines[0][0].metadata["hide"], "no-git");
        assert_eq!(names(&directory), ["settings.json", "settings.json.v3.bak"]);
        let backup = fs::read(directory.join("settings.json.v3.bak")).unwrap();
        assert_eq!(backup, original);
        let saved = fs::read_to_string(&path).unwrap();
        // In the order of the original
        let expected = [
            "{",
            "  \"version\": 4,",
            "  \"lines\": [",
            "    [",
            "      {",
            "        \"type\": \"git-branch\",",
            "        \"id\": \"b\",",
            "        \"metadata\": {",
            "          \"hide\": \"no-git\"",
            "        }",
            "      }",
            "    ]",
            "  ],",
            "  \"colorLevel\": 3,",
            "  \"x\": [],",
            "  \"y\": \"\u{fffd}\"",
            "}",
        ];
        assert_eq!(saved.lines().collect::<Vec<_>>(), expected);
    }

    #[test]
    fn leaves_an_older_file_as_it_is_without_a_backup() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        fs::write(&path, OLD).unwrap();
        fs::create_dir(directory.join("settings.json.v3.bak")).unwrap();
        let loaded = load(&path).unwrap();
        assert!(!loaded.is_fallback);
        assert_eq!(loaded.settings.lines[0][0].metadata["hide"], "no-git");
        assert_eq!(fs::read_to_string(&path).unwrap(), OLD);
        assert_eq!(names(&directory), ["settings.json", "settings.json.v3.bak"]);
    }

    #[test]
    fn leaves_an_older_file_as_it_is_when_it_stays_invalid() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        let content = r#"{"version":3,"lines":42}"#;
        fs::write(&path, content).unwrap();
        assert!(load(&path).unwrap().is_fallback);
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
        assert_eq!(names(&directory), ["settings.json"]);
    }

    #[cfg(unix)]
    #[test]
    fn keeps_a_link_and_private_permissions() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = TempDir::new();
        fs::create_dir(directory.join("dotfiles")).unwrap();
        let target = directory.join("dotfiles/real.json");
        fs::write(&target, OLD).unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o600)).unwrap();
        let path = directory.join("settings.json");
        symlink("dotfiles/real.json", &path).unwrap();
        let backup = directory.join("settings.json.v3.bak");
        fs::write(&backup, "").unwrap();
        load(&path).unwrap();
        assert!(path.is_symlink());
        assert_ne!(fs::read_to_string(&target).unwrap(), OLD);
        assert_eq!(names(&directory.join("dotfiles")), ["real.json"]);
        for file in [target, backup] {
            let mode = fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "{}", file.display());
        }
    }
}
