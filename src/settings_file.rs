//! Reads settings.json, or stands in for it when it is missing or invalid.

pub mod transfer;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::node;
use crate::settings::Settings;
use crate::{Error, cache_file, js, json, migrations};

/// What the original writes on its first run, byte for byte.
const DEFAULTS: &str = include_str!("default-settings.json");

#[derive(Debug)]
pub struct Loaded {
    pub settings: Settings,
    /// Whether the settings are the defaults because the user's can't be used.
    pub is_fallback: bool,
    pub update: Option<Update>,
}

impl Loaded {
    fn defaults(is_fallback: bool) -> Self {
        Loaded {
            settings: from_valid(default_values()).expect("valid defaults"),
            is_fallback,
            update: None,
        }
    }
}

/// A message about an update, to show below the status line a few times.
#[derive(Debug, PartialEq)]
pub struct Update {
    pub message: String,
    /// The settings to save once it was shown.
    counted_down: Value,
    /// What the file had when it was read.
    saved: Vec<u8>,
}

impl Update {
    fn of(settings: &Value, saved: &[u8]) -> Option<Self> {
        let update = settings.get("updatemessage")?;
        let message = update.get("message")?.as_str()?.to_owned();
        let remaining = update.get("remaining")?.as_f64()? - 1.0;
        if js::trim(&message).is_empty() || remaining <= -1.0 {
            return None;
        }
        let mut counted_down = as_saved(settings);
        if remaining > 0.0 {
            counted_down["updatemessage"]["remaining"] = json::number(remaining);
        } else if let Some(members) = counted_down.as_object_mut() {
            members.shift_remove("updatemessage");
        }
        Some(Update {
            message,
            counted_down,
            saved: saved.to_vec(),
        })
    }

    pub fn settings(&self) -> &Value {
        &self.counted_down
    }

    /// Whether it saved them. It doesn't once the file has changed, not to undo
    /// what the user saved during the render.
    pub fn count_down(&self, path: &Path) -> io::Result<bool> {
        if fs::read(path)? != self.saved {
            return Ok(false);
        }
        replace(path, &json::stringify_pretty(&self.counted_down))?;
        Ok(true)
    }
}

/// Settings to change, with the defaults filled in.
#[derive(Debug)]
pub struct Editable {
    pub settings: Value,
    pub problem: Option<Problem>,
}

/// Why the settings aren't what the file has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Problem {
    /// These are the defaults, as the file can't be used for this reason.
    Unusable(&'static str),
    /// These are converted from an older format, but the file isn't.
    NotConverted,
}

/// The file that ccstatusline uses unless it is told another.
pub fn default_path(home: &Path) -> PathBuf {
    // One name at a time, so that Windows shows no `/` among its `\`
    [".config", "ccstatusline", "settings.json"]
        .iter()
        .fold(home.to_owned(), |path, name| path.join(name))
}

/// `--config <path>`, or the settings file ccstatusline uses by default.
pub fn path_from_args() -> Result<PathBuf, String> {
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
    Ok(default_path(&home))
}

/// Writes the defaults when there is no file. One of an older format is replaced,
/// once there is a backup. Never changes one that is invalid.
pub fn load(path: &Path) -> Result<Loaded, Error> {
    if !path.exists() {
        write_defaults(path);
        return Ok(Loaded::defaults(false));
    }
    match read(path) {
        Err(error @ Error::InvalidSettings(_)) => {
            eprintln!("{error}, using defaults");
            Ok(Loaded::defaults(true))
        }
        result => result,
    }
}

/// The same for a program that changes the settings.
pub fn load_to_edit(path: &Path) -> Editable {
    if !path.exists() {
        write_defaults(path);
        return Editable {
            settings: default_values(),
            problem: None,
        };
    }
    let ValidFile {
        original,
        mut settings,
        replaced_version,
    } = match ValidFile::read(path) {
        Ok(file) => file,
        Err(rejection) => {
            return Editable {
                settings: default_values(),
                problem: Some(Problem::Unusable(rejection.summary)),
            };
        }
    };
    let mut problem = None;
    if let Some(version) = replaced_version {
        let content = json::stringify_pretty(&settings);
        if convert(path, version, &original, &content).is_err() {
            problem = Some(Problem::NotConverted);
            // Counting it down would save them
            if let Some(members) = settings.as_object_mut() {
                members.shift_remove("updatemessage");
            }
        }
    }
    Editable {
        settings: normalized(&settings),
        problem,
    }
}

/// Saves settings from `load_to_edit`, which had that problem.
pub fn save(path: &Path, settings: &Value, problem: Option<Problem>) -> io::Result<()> {
    // The file may have changed since: edited, or converted by another program
    if problem == Some(Problem::NotConverted)
        && let Some(original) = read_if_exists(path)?
        && let Ok(mut value) = json::parse(&String::from_utf8_lossy(&original))
        && let Some(version) = migrations::migrate(&mut value)
    {
        back_up(path, &backup_path(path, version), &original)?;
    }
    replace(path, &json::stringify_pretty(&as_saved(settings)))
}

fn read_if_exists(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn write_defaults(path: &Path) {
    match replace(path, DEFAULTS) {
        Ok(()) => eprintln!("Default settings written to {}", path.display()),
        Err(error) => eprintln!("Failed to write default settings: {error}"),
    }
}

/// A settings file that the original takes.
struct ValidFile {
    original: Vec<u8>,
    /// In the current format.
    settings: Value,
    /// The version of the file, if it is to be replaced with the settings.
    replaced_version: Option<f64>,
}

struct Rejection {
    /// In the words of the original.
    summary: &'static str,
    detail: String,
}

impl ValidFile {
    fn read(path: &Path) -> Result<Self, Rejection> {
        let reject = |summary, detail| Rejection { summary, detail };
        let original = fs::read(path)
            .map_err(|error| reject("settings.json could not be read", error.to_string()))?;
        let mut settings = json::parse(&String::from_utf8_lossy(&original))
            .map_err(|error| reject("settings.json is not valid JSON", error.to_string()))?;
        // Converting the first version drops what isn't valid
        let is_valid_before = !migrations::is_version_1(&settings) || is_valid(&settings);
        let replaced_version = migrations::migrate(&mut settings);
        if !is_valid_before || !is_valid(&settings) {
            return Err(reject(
                "settings.json is not in a valid format",
                "not in a valid format".into(),
            ));
        }
        Ok(ValidFile {
            original,
            settings,
            replaced_version,
        })
    }
}

/// Replaces a file of an older format, once there is a backup.
fn convert(path: &Path, version: f64, original: &[u8], content: &str) -> io::Result<()> {
    back_up(path, &backup_path(path, version), original)?;
    replace(path, content)
}

fn backup_path(path: &Path, version: f64) -> PathBuf {
    cache_file::with_suffix(path, &format!(".v{}.bak", json::number(version)))
}

fn read(path: &Path) -> Result<Loaded, Error> {
    let ValidFile {
        original,
        settings: value,
        replaced_version,
    } = ValidFile::read(path).map_err(|rejection| Error::InvalidSettings(rejection.detail))?;
    let content = replaced_version.map(|_| json::stringify_pretty(&value));
    let saved = (content.as_ref()).map_or(original.as_slice(), |content| content.as_bytes());
    let mut update = Update::of(&value, saved);
    let settings = from_valid(value)?;
    if let (Some(version), Some(content)) = (replaced_version, content)
        && convert(path, version, &original, &content).is_err()
    {
        // The converted settings are for this render only, so nothing is saved
        update = None;
    }
    Ok(Loaded {
        settings,
        is_fallback: false,
        update,
    })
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
pub fn back_up(path: &Path, backup: &Path, original: &[u8]) -> io::Result<()> {
    // A file that exists would keep its own permissions
    match fs::remove_file(backup) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => write_with_permissions_of(&[path], backup, original),
    }
}

/// Goes through a temporary file, so that no other render reads half of it.
pub fn replace(path: &Path, content: &str) -> io::Result<()> {
    replace_with_permissions_of(None, path, content)
}

/// The same, readable by no more users than the other file is.
fn replace_with_permissions_of(other: Option<&Path>, path: &Path, content: &str) -> io::Result<()> {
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
    cache_file::replace_through(&temporary, &target, |temporary| {
        let like: Vec<_> = other.into_iter().chain([&*target]).collect();
        write_with_permissions_of(&like, temporary, content.as_bytes())
    })
}

/// Custom commands can hold credentials, so a private file must stay private.
fn write_with_permissions_of(like: &[&Path], path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = fs::File::options();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        // What all of them allow
        let files = like.iter().flat_map(fs::metadata);
        let modes = files.map(|file| file.permissions().mode() & 0o777);
        let mode = modes.reduce(|all, mode| all & mode).unwrap_or(0o666);
        options.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = like;
    options.open(path)?.write_all(content)
}

type Check = fn(&Value) -> bool;
/// The members of an object that the original knows, in the order it saves them.
type Members = [(&'static str, Check)];

const SETTINGS: &Members = &[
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
        has_valid_members(formats, NUMBER_FORMATS)
    }),
    ("gitCacheTtlSeconds", |ttl| is_up_to(ttl, 60.0)),
    ("terminalWidthCacheTtlSeconds", |ttl| is_up_to(ttl, 300.0)),
    ("customCommandCacheTtlSeconds", |ttl| is_up_to(ttl, 60.0)),
    ("minimalistMode", Value::is_boolean),
    ("powerline", |powerline| {
        has_valid_members(powerline, POWERLINE)
    }),
    ("updatemessage", |update| {
        has_valid_members(update, UPDATE_MESSAGE)
    }),
    ("installation", is_installation),
];

const WIDGET: &Members = &[
    ("id", Value::is_string),
    ("type", Value::is_string),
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
];

const NUMBER_FORMATS: &Members = &[
    ("token", is_number_format),
    ("speed", is_number_format),
    ("percent", is_number_format),
    ("memory", is_number_format),
    ("cost", is_number_format),
];

const NUMBER_FORMAT: &Members = &[
    ("style", |style| {
        is_one_of(style, &["precise", "compact", "whole"])
    }),
    ("decimals", |count| {
        is_up_to(count, 6.0) && count.as_f64().is_some_and(|count| count.fract() == 0.0)
    }),
];

const POWERLINE: &Members = &[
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
];

const UPDATE_MESSAGE: &Members = &[
    ("message", |text| text.is_string() || text.is_null()),
    ("remaining", |count| count.is_number() || count.is_null()),
];

/// Whether the original takes the settings. It rejects all of them for one wrong
/// value, even one that has no effect.
fn is_valid(settings: &Value) -> bool {
    has_valid_members(settings, SETTINGS)
}

fn is_widget(widget: &Value) -> bool {
    widget.get("id").is_some() && widget.get("type").is_some() && has_valid_members(widget, WIDGET)
}

fn is_number_format(format: &Value) -> bool {
    has_valid_members(format, NUMBER_FORMAT)
}

fn is_texts(texts: &Value) -> bool {
    is_list(texts, Value::is_string)
}

/// Valid settings as the original saves them: with its defaults, and without
/// members it doesn't know.
fn as_saved(settings: &Value) -> Value {
    let known = |value: &mut Value, members: &Members, defaults: &Value| {
        let known = members.iter().filter_map(|(name, _)| {
            let member = value.get(*name).or_else(|| defaults.get(*name))?;
            Some(((*name).to_owned(), member.clone()))
        });
        *value = known.collect();
    };
    let none = Value::Null;
    let defaults = default_values();
    let mut settings = settings.clone();
    known(&mut settings, SETTINGS, &defaults);
    settings["version"] = defaults["version"].clone();
    let lines = settings["lines"].as_array_mut().into_iter().flatten();
    for item in lines.filter_map(Value::as_array_mut).flatten() {
        known(item, WIDGET, &none);
        if item["type"] == "git-pr" {
            item["type"] = "git-review".into();
        }
        if let Some(format) = item.get_mut("numberFormat") {
            known(format, NUMBER_FORMAT, &none);
        }
    }
    known(
        &mut settings["powerline"],
        POWERLINE,
        &defaults["powerline"],
    );
    if let Some(formats) = settings.get_mut("numberFormat") {
        known(formats, NUMBER_FORMATS, &none);
        for format in formats
            .as_object_mut()
            .into_iter()
            .flat_map(|all| all.values_mut())
        {
            known(format, NUMBER_FORMAT, &none);
        }
    }
    if let Some(update) = settings.get_mut("updatemessage") {
        known(update, UPDATE_MESSAGE, &none);
    }
    if let Some(installation) = settings.get_mut("installation") {
        let (members, defaults): (&Members, _) = match installation["method"].as_str() {
            Some("pinned") => (
                &[
                    ("method", Value::is_string),
                    ("installedVersion", Value::is_string),
                ],
                none,
            ),
            _ => (
                &[
                    ("method", Value::is_string),
                    ("packageManager", Value::is_string),
                ],
                json!({"packageManager": "unknown"}),
            ),
        };
        known(installation, members, &defaults);
    }
    settings
}

/// The same, with numbers as they are saved, so that 3.0 doesn't count as a change
/// from 3.
fn normalized(settings: &Value) -> Value {
    json::parse(&json::stringify_pretty(&as_saved(settings))).expect("valid JSON")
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
fn has_valid_members(value: &Value, known: &Members) -> bool {
    value.as_object().is_some_and(|members| {
        let mut known = known.iter();
        known.all(|(name, is_valid)| members.get(*name).is_none_or(is_valid))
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
    fn separates_names_as_the_system_does() {
        let path = default_path(Path::new("home"));
        let expected = ["home", ".config", "ccstatusline", "settings.json"];
        assert_eq!(
            path.to_str().unwrap(),
            expected.join(std::path::MAIN_SEPARATOR_STR)
        );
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

    #[test]
    fn edits_with_the_defaults_filled_in() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        let new = load_to_edit(&path);
        assert_eq!((new.settings, new.problem), (default_values(), None));
        assert_eq!(fs::read_to_string(&path).unwrap(), DEFAULTS);

        fs::write(&path, OLD).unwrap();
        let mut old = load_to_edit(&path);
        assert_eq!(old.problem, None);
        assert_eq!(old.settings["lines"][0][0]["metadata"]["hide"], "no-git");
        assert_eq!(old.settings["powerline"]["enabled"], false);
        assert_eq!(old.settings.get("x"), None);
        let backup = fs::read_to_string(directory.join("settings.json.v3.bak"));
        assert_eq!(backup.unwrap(), OLD);

        old.settings["colorLevel"] = 1.into();
        save(&path, &old.settings, old.problem).unwrap();
        assert_eq!(load_to_edit(&path).settings, old.settings);
    }

    #[test]
    fn says_why_it_edits_the_defaults() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        for (content, reason) in [
            ("{", "settings.json is not valid JSON"),
            ("[]", "settings.json is not in a valid format"),
        ] {
            fs::write(&path, content).unwrap();
            let edited = load_to_edit(&path);
            assert_eq!(edited.settings, default_values());
            assert_eq!(edited.problem, Some(Problem::Unusable(reason)));
            assert_eq!(fs::read_to_string(&path).unwrap(), content);
        }
        let unreadable = Problem::Unusable("settings.json could not be read");
        assert_eq!(load_to_edit(&directory).problem, Some(unreadable));
    }

    #[test]
    fn saves_over_an_older_file_only_with_a_backup() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        let content = OLD.replace(
            "3,",
            r#"3,"updatemessage":{"message":"new","remaining":2},"#,
        );
        fs::write(&path, &content).unwrap();
        let backup = directory.join("settings.json.v3.bak");
        fs::create_dir(&backup).unwrap();
        let edited = load_to_edit(&path);
        assert_eq!(edited.problem, Some(Problem::NotConverted));
        assert_eq!(edited.settings.get("updatemessage"), None);
        assert!(save(&path, &edited.settings, edited.problem).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), content);

        fs::remove_dir(&backup).unwrap();
        save(&path, &edited.settings, edited.problem).unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), content);
        assert_eq!(load_to_edit(&path).settings, edited.settings);
        // By now another program can have converted it
        fs::write(&backup, "kept").unwrap();
        save(&path, &edited.settings, edited.problem).unwrap();
        assert_eq!(fs::read_to_string(&backup).unwrap(), "kept");
    }

    fn update_of(update: Value) -> Option<Update> {
        Update::of(&json!({"updatemessage": update, "lines": [[]]}), &[])
    }

    #[test]
    fn counts_down_the_message_about_an_update() {
        let shown = |remaining: Value| {
            let update = update_of(json!({"remaining": remaining, "message": "new", "x": 1}));
            update.map(|update| update.counted_down.get("updatemessage").cloned())
        };
        let left = |count: Value| Some(Some(json!({"message": "new", "remaining": count})));
        assert_eq!(shown(json!(12)), left(json!(11)));
        assert_eq!(shown(json!(1.5)), left(json!(0.5)));
        assert_eq!(shown(json!(1)), Some(None));
        assert_eq!(shown(json!(0.5)), Some(None));
        for count in [json!(0), json!(-1), json!(null)] {
            assert_eq!(shown(count), None);
        }
        for message in [json!(""), json!(" \n"), json!(null)] {
            assert_eq!(update_of(json!({"message": message, "remaining": 2})), None);
        }
        assert_eq!(update_of(json!({"remaining": 2})), None);
        assert_eq!(update_of(json!({"message": "new"})), None);
    }

    #[test]
    fn saves_what_the_original_knows_with_its_defaults() {
        let defaults = default_values();
        assert_eq!(as_saved(&json!({"unknown": 1})), defaults);
        let settings = json!({
            "powerline": {"theme": "nord", "x": 1},
            "lines": [[{"x": 1, "type": "git-pr", "id": "a", "metadata": {"z": "1", "a": "2"}}]],
            "installation": {"packageManager": "npm", "method": "pinned"},
            "version": 5,
        });
        let saved = as_saved(&settings);
        assert_eq!(saved["version"], 4);
        assert_eq!(
            saved["lines"].to_string(),
            r#"[[{"id":"a","type":"git-review","metadata":{"z":"1","a":"2"}}]]"#
        );
        assert_eq!(saved["powerline"]["theme"], "nord");
        assert_eq!(saved["powerline"]["separators"], json!(["\u{e0b0}"]));
        assert_eq!(saved["powerline"].get("x"), None);
        assert_eq!(saved["installation"], json!({"method": "pinned"}));
    }

    #[test]
    fn keeps_the_message_until_an_older_file_has_a_backup() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        let content = r#"{"version":3,"updatemessage":{"message":"new","remaining":2}}"#;
        fs::write(&path, content).unwrap();
        let backup = directory.join("settings.json.v3.bak");
        fs::create_dir(&backup).unwrap();
        assert_eq!(load(&path).unwrap().update, None);
        fs::remove_dir(&backup).unwrap();
        let update = load(&path).unwrap().update.unwrap();
        assert_eq!(update.message, "new");
        assert!(update.count_down(&path).unwrap());
        assert!(load(&path).unwrap().update.is_some());
        assert_eq!(fs::read_to_string(&backup).unwrap(), content);
    }

    #[test]
    fn keeps_what_was_saved_during_the_render() {
        let directory = TempDir::new();
        let path = directory.join("settings.json");
        let content = r#"{"version":4,"updatemessage":{"message":"new","remaining":2}}"#;
        fs::write(&path, content).unwrap();
        let update = load(&path).unwrap().update.unwrap();
        let edited = content.replace("4,", r#"4,"colorLevel":3,"#);
        fs::write(&path, &edited).unwrap();
        assert!(!update.count_down(&path).unwrap());
        assert_eq!(fs::read_to_string(&path).unwrap(), edited);
        fs::remove_file(&path).unwrap();
        assert!(update.count_down(&path).is_err());
        assert!(!path.exists());
    }

    #[cfg(unix)]
    #[test]
    fn uses_an_older_file_that_cannot_be_replaced() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = TempDir::new();
        let store = directory.join("store");
        fs::create_dir(&store).unwrap();
        fs::write(store.join("real.json"), OLD).unwrap();
        let path = directory.join("settings.json");
        symlink("store/real.json", &path).unwrap();
        let set_mode = |mode| fs::set_permissions(&store, fs::Permissions::from_mode(mode));
        set_mode(0o500).unwrap();
        // The superuser can write there all the same
        let is_replaceable = fs::write(store.join("probe"), "").is_ok();
        let loaded = load(&path).unwrap();
        set_mode(0o700).unwrap();
        assert!(!loaded.is_fallback);
        assert_eq!(loaded.settings.lines[0][0].metadata["hide"], "no-git");
        let left = fs::read_to_string(&path).unwrap();
        assert!(is_replaceable || left == OLD);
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
