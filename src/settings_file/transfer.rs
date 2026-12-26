//! Settings in files to keep or share.

use std::fs;
use std::io;
use std::path::Path;

use serde_json::Value;

use super::{as_saved, is_valid, normalized, replace_with_permissions_of};
use crate::{json, migrations};

/// What stays on its machine.
const OWN_MEMBERS: [&str; 3] = ["version", "installation", "updatemessage"];

/// Writes the settings, also over a file that exists. They come from the settings
/// file, and can be read by no more users than that.
pub fn export(path: &Path, settings: &Value, settings_path: &Path) -> io::Result<()> {
    let mut exported = as_saved(settings);
    exported["exportedBy"] = concat!("ccstatusline-rust ", env!("CARGO_PKG_VERSION")).into();
    let content = json::stringify_pretty(&exported);
    replace_with_permissions_of(Some(settings_path), path, &content)
}

/// Settings from another file.
#[derive(Debug)]
pub struct Import {
    /// With the defaults for what the file doesn't have.
    settings: Value,
    /// The names of what it does have.
    present: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// Goes back to the default for what the file doesn't have.
    Replace,
    /// Keeps the current settings for that.
    Merge,
}

impl Import {
    /// Never changes the file. The error is a message for the user.
    pub fn read(path: &Path) -> Result<Self, String> {
        let content =
            fs::read(path).map_err(|_| format!("Cannot read file: {}", path.display()))?;
        let mut settings = json::parse(&String::from_utf8_lossy(&content))
            .map_err(|_| "File is not valid JSON".to_owned())?;
        let current = migrations::CURRENT_VERSION;
        let version = settings.get("version").and_then(Value::as_f64);
        if let Some(version) = version.filter(|version| *version > current) {
            return Err(format!(
                "Config version {version} is newer than supported version {current}"
            ));
        }
        let members = settings.as_object().into_iter().flatten();
        let mut present: Vec<_> = members.map(|(name, _)| name.clone()).collect();
        migrations::migrate(&mut settings);
        if !is_valid(&settings) {
            return Err("Invalid config format".into());
        }
        // Converting the first version drops what isn't valid
        present.retain(|name| settings.get(name).is_some());
        Ok(Import {
            settings: normalized(&settings),
            present,
        })
    }

    /// The current settings once these are imported.
    pub fn applied_to(&self, current: &Value, mode: Mode) -> Value {
        let mut settings = match mode {
            Mode::Replace => {
                let own = current.get("installation").cloned();
                own.map(|own| ("installation".to_owned(), own))
                    .into_iter()
                    .collect()
            }
            Mode::Merge => current.clone(),
        };
        for (name, value) in self.settings.as_object().into_iter().flatten() {
            let is_wanted = mode == Mode::Replace || self.present.contains(name);
            if is_wanted && !OWN_MEMBERS.contains(&name.as_str()) {
                settings[name] = value.clone();
            }
        }
        match mode {
            Mode::Replace => normalized(&settings),
            Mode::Merge => settings,
        }
    }
}

/// The cases of src/utils/__tests__/config.test.ts about these, and more.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_file::default_values;
    use crate::test_support::TempDir;
    use serde_json::json;

    fn read(content: &str) -> Result<Import, String> {
        let directory = TempDir::new();
        let path = directory.join("import.json");
        fs::write(&path, content).unwrap();
        let import = Import::read(&path);
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
        assert_eq!(fs::read_dir(&*directory).unwrap().count(), 1);
        import
    }

    fn import(settings: Value) -> Import {
        read(&settings.to_string()).unwrap()
    }

    fn current(changes: Value) -> Value {
        let mut settings = default_values();
        for (name, value) in changes.as_object().unwrap() {
            settings[name] = value.clone();
        }
        settings
    }

    #[test]
    fn exports_what_it_can_import() {
        let directory = TempDir::new();
        let path = directory.join("new/export.json");
        let settings = current(json!({"globalBold": true, "installation": {"method": "pinned"}}));
        export(&path, &settings, Path::new("/nonexistent")).unwrap();
        let exported: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(exported["globalBold"], true);
        assert!(
            exported["exportedBy"]
                .as_str()
                .unwrap()
                .starts_with("ccstatusline-rust ")
        );
        let import = Import::read(&path).unwrap();
        for mode in [Mode::Replace, Mode::Merge] {
            assert_eq!(
                import.applied_to(&default_values(), mode),
                current(json!({"globalBold": true}))
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn exports_no_less_privately() {
        use std::os::unix::fs::PermissionsExt;
        let directory = TempDir::new();
        let (own, path) = (
            directory.join("settings.json"),
            directory.join("export.json"),
        );
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        let set = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        fs::write(&own, "").unwrap();
        set(&own, 0o600);
        // A new file, and one that others could read
        for _ in 0..2 {
            export(&path, &default_values(), &own).unwrap();
            assert_eq!(mode(&path), 0o600);
            set(&path, 0o644);
        }
        set(&own, 0o644);
        set(&path, 0o600);
        export(&path, &default_values(), &own).unwrap();
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn merges_only_what_the_file_has() {
        let import = import(json!({"version": 4, "globalBold": true}));
        let current = current(json!({"colorLevel": 3, "lines": [[{"id": "a", "type": "model"}]]}));
        let merged = import.applied_to(&current, Mode::Merge);
        assert_eq!(merged["globalBold"], true);
        assert_eq!(merged["colorLevel"], 3);
        assert_eq!(merged["lines"], current["lines"]);
        let replaced = import.applied_to(&current, Mode::Replace);
        assert_eq!(replaced["colorLevel"], default_values()["colorLevel"]);
        assert_eq!(replaced["lines"], default_values()["lines"]);
    }

    #[test]
    fn keeps_what_belongs_to_the_machine() {
        let own = json!({"method": "self-managed", "packageManager": "npm"});
        let other = json!({"method": "pinned", "installedVersion": "1.0.0"});
        let import = import(json!({
            "version": 4, "installation": other, "updatemessage": {"message": "x", "remaining": 1}
        }));
        for mode in [Mode::Replace, Mode::Merge] {
            let applied = import.applied_to(&current(json!({"installation": own})), mode);
            assert_eq!(applied["installation"], own);
            let applied = import.applied_to(&current(json!({})), mode);
            assert!(applied.get("installation").is_none());
            assert!(applied.get("updatemessage").is_none());
        }
    }

    #[test]
    fn rejects_what_it_cannot_use() {
        let error = |content: &str| read(content).unwrap_err();
        assert_eq!(error("{"), "File is not valid JSON");
        let newer = r#"{"version":5,"lines":[[]]}"#;
        assert_eq!(
            error(newer),
            "Config version 5 is newer than supported version 4"
        );
        for content in [
            "[]",
            "1",
            r#"{"version":"4"}"#,
            r#"{"version":4,"lines":[]}"#,
        ] {
            assert_eq!(error(content), "Invalid config format", "{content}");
        }
        let error = Import::read(Path::new("/nonexistent/a.json")).unwrap_err();
        assert_eq!(error, "Cannot read file: /nonexistent/a.json");
    }

    #[test]
    fn converts_an_older_format() {
        let import = import(json!({
            "lines": [[{"type": "model"}, {"type": "separator"}, {"type": "git-branch"}]],
            "defaultSeparator": "|", "colorLevel": "high", "defaultPadding": 7,
        }));
        assert_eq!(import.present, ["lines", "defaultSeparator"]);
        let current = current(json!({"colorLevel": 3, "defaultPadding": "  "}));
        let merged = import.applied_to(&current, Mode::Merge);
        assert_eq!(merged["lines"][0].as_array().unwrap().len(), 2);
        assert_eq!(merged["defaultSeparator"], "|");
        assert_eq!(merged["colorLevel"], 3);
        assert_eq!(merged["defaultPadding"], "  ");
        assert!(merged.get("updatemessage").is_none());
    }

    #[test]
    fn takes_later_settings_without_a_version() {
        let item = json!({"id": "a", "type": "git-branch", "metadata": {"hideNoGit": "true"}});
        let import = import(json!({"lines": [[item]], "powerline": {"enabled": true}}));
        assert_eq!(import.present, ["lines", "powerline"]);
        for mode in [Mode::Replace, Mode::Merge] {
            let applied = import.applied_to(&default_values(), mode);
            assert_eq!(
                applied["lines"][0][0]["metadata"],
                json!({"hide": "no-git"})
            );
            assert_eq!(applied["powerline"]["enabled"], true);
            assert_eq!(applied["powerline"]["separators"], json!(["\u{e0b0}"]));
        }
    }
}
