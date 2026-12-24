//! Converts settings of older formats.

use serde_json::{Map, Value, json};

use crate::{js, node};

const CURRENT_VERSION: f64 = 4.0;

/// Settings that came after version 1. Those with any of them but without a
/// version only leave it out, while others are of version 1.
const LATER_SETTINGS: [&str; 9] = [
    "defaultPaddingSide",
    "numberFormat",
    "gitCacheTtlSeconds",
    "terminalWidthCacheTtlSeconds",
    "customCommandCacheTtlSeconds",
    "minimalistMode",
    "powerline",
    "updatemessage",
    "installation",
];

/// The metadata that said when to hide a widget before version 4.
const HIDE_FLAGS: [&str; 9] = [
    "hideNoGit",
    "hideNoJj",
    "hideNoRemote",
    "hideZero",
    "hideWhenEmpty",
    "hideIfDisabled",
    "hideStatus",
    "hideTitle",
    "hideWhenNotFork",
];

/// Converts settings to the current format. Returns the version of the file
/// if it is to be replaced with them.
pub fn migrate(settings: &mut Value) -> Option<f64> {
    let is_version_1 = is_version_1(settings);
    let members = settings.as_object_mut()?;
    let version = match members.get("version") {
        Some(version) => version.as_f64()?,
        None if is_version_1 => 1.0,
        None => {
            replace_hide_flags(members);
            return None;
        }
    };
    if version >= CURRENT_VERSION {
        return None;
    }
    if version == 1.0 {
        *members = from_version_1(members);
    }
    if version == 1.0 || version == 2.0 {
        let update = json!({
            "message": "ccstatusline updated to v2.0.2, 5hr block timer widget added",
            "remaining": 12,
        });
        members.insert("updatemessage".into(), update);
    }
    if [1.0, 2.0, 3.0].contains(&version) {
        replace_hide_flags(members);
        members.insert("version".into(), 4.into());
    }
    // The original also replaces a file of a version that never was, with the same
    Some(version)
}

/// Whether settings without a version are of the first one.
pub fn is_version_1(settings: &Value) -> bool {
    settings.as_object().is_some_and(|members| {
        let mut later = LATER_SETTINGS.iter();
        !members.contains_key("version") && !later.any(|name| members.contains_key(*name))
    })
}

/// Keeps what version 1 had, and gives each widget an ID.
fn from_version_1(settings: &Map<String, Value>) -> Map<String, Value> {
    let mut converted = Map::new();
    if let Some(lines) = settings.get("lines").and_then(Value::as_array) {
        // The default one took the place of all separators
        let has_default = match settings.get("defaultSeparator") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(value)) => *value,
            Some(Value::Number(value)) => value.as_f64() != Some(0.0),
            Some(Value::String(value)) => !value.is_empty(),
            Some(_) => true,
        };
        let convert_line = |line: &Vec<Value>| -> Value {
            let items = line.iter().filter_map(Value::as_object);
            let kept = items.filter(|item| {
                let kind = item.get("type").and_then(Value::as_str);
                kind.is_some_and(|kind| !has_default || kind != "separator")
            });
            let with_ids = kept.map(|item| {
                let mut item = item.clone();
                item.insert("id".into(), node::random_uuid().into());
                Value::Object(item)
            });
            with_ids.collect()
        };
        let lines = lines.iter().filter_map(Value::as_array).map(convert_line);
        converted.insert("lines".into(), lines.collect());
    }
    type Check = fn(&Value) -> bool;
    let known: [(&str, Check); 7] = [
        ("colorLevel", Value::is_number),
        ("defaultSeparator", Value::is_string),
        ("defaultPadding", Value::is_string),
        ("inheritSeparatorColors", Value::is_boolean),
        ("overrideBackgroundColor", Value::is_string),
        ("overrideForegroundColor", Value::is_string),
        ("globalBold", Value::is_boolean),
    ];
    for (name, is_valid) in known {
        if let Some(value) = settings.get(name).filter(|value| is_valid(value)) {
            converted.insert(name.into(), value.clone());
        }
    }
    // Replaced below, but this is where the original puts it
    converted.insert("version".into(), 2.into());
    converted
}

/// Version 4 has one list of the states in which a widget is hidden.
fn replace_hide_flags(settings: &mut Map<String, Value>) {
    let lines = settings.get_mut("lines").and_then(Value::as_array_mut);
    let items = lines.into_iter().flatten().filter_map(Value::as_array_mut);
    for item in items.flatten().filter_map(Value::as_object_mut) {
        replace_item_hide_flags(item);
    }
}

fn replace_item_hide_flags(item: &mut Map<String, Value>) {
    let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
    let Some(rule) = HideRule::of(kind) else {
        return;
    };
    let is_conflicts = kind == "git-conflicts";
    let Some(metadata) = item.get_mut("metadata").and_then(Value::as_object_mut) else {
        return;
    };
    // An early form of hiding zero conflicts
    let hides_zero_display = is_conflicts
        && metadata
            .get("zeroDisplay")
            .is_some_and(|display| display == "hidden");
    if !hides_zero_display && !HIDE_FLAGS.iter().any(|flag| metadata.contains_key(*flag)) {
        return;
    }

    // A list that is there already replaces what is hidden by default
    let mut states: Vec<&str> = match metadata.get("hide").and_then(Value::as_str) {
        Some(list) => list.split(',').map(js::trim).collect(),
        None => rule.by_default.to_vec(),
    };
    for (flag, hidden) in rule.flags {
        if metadata.get(*flag).is_some_and(|value| value == "true") {
            states.extend(*hidden);
        }
    }
    if hides_zero_display {
        states.push("zero");
    }
    let known = rule.states.iter().copied();
    let states: Vec<_> = known.filter(|state| states.contains(state)).collect();

    metadata.retain(|key, _| {
        !HIDE_FLAGS.contains(&key.as_str())
            && key != "hide"
            && !(hides_zero_display && key == "zeroDisplay")
    });
    if states != rule.by_default {
        metadata.insert("hide".into(), states.join(",").into());
    }
    if metadata.is_empty() {
        item.shift_remove("metadata");
    }
}

/// What version 3 had for a kind of widget.
struct HideRule {
    /// The states that each flag hid.
    flags: &'static [(&'static str, &'static [&'static str])],
    /// All states of the widget, in the order of the list.
    states: &'static [&'static str],
    by_default: &'static [&'static str],
}

impl HideRule {
    fn of(kind: &str) -> Option<Self> {
        const NO_GIT: &[(&str, &[&str])] = &[("hideNoGit", &["no-git"])];
        const EMPTY: &[(&str, &[&str])] = &[("hideWhenEmpty", &["empty"])];
        let (flags, states): (&'static [_], &'static [_]) = match kind {
            "git-branch" | "git-clean-status" | "git-root-dir" | "git-worktree" | "git-status"
            | "git-staged" | "git-unstaged" | "git-untracked" | "git-sha" => (NO_GIT, &["no-git"]),
            "git-changes"
            | "git-insertions"
            | "git-deletions"
            | "git-staged-files"
            | "git-unstaged-files"
            | "git-untracked-files"
            | "git-conflicts" => (NO_GIT, &["no-git", "zero"]),
            "git-ci-status" => (NO_GIT, &["no-git", "no-data"]),
            "git-ahead-behind" => {
                return Some(HideRule {
                    flags: &[("hideNoGit", &["no-git", "no-upstream"])],
                    states: &["no-git", "no-upstream", "zero"],
                    by_default: &["zero"],
                });
            }
            "git-review" | "git-pr" => (
                &[
                    ("hideNoGit", &["no-git", "no-data"]),
                    ("hideStatus", &["status"]),
                    ("hideTitle", &["title"]),
                ],
                &["no-git", "no-data", "status", "title"],
            ),
            "git-origin-owner" | "git-origin-repo" | "git-origin-owner-repo" => {
                (&[("hideNoRemote", &["no-remote"])], &["no-remote"])
            }
            "git-upstream-owner" | "git-upstream-repo" | "git-upstream-owner-repo" => {
                (&[("hideNoRemote", &["no-upstream"])], &["no-upstream"])
            }
            "git-is-fork" => (&[("hideWhenNotFork", &["not-fork"])], &["not-fork"]),
            "jj-bookmarks" | "jj-workspace" | "jj-root-dir" | "jj-changes" | "jj-insertions"
            | "jj-deletions" | "jj-description" | "jj-revision" => {
                (&[("hideNoJj", &["no-jj"])], &["no-jj"])
            }
            "compaction-counter" => (&[("hideZero", &["zero"])], &["zero"]),
            "skills" | "cache-read" | "cache-write" | "cache-hit-rate" | "cache-timer" => {
                (EMPTY, &["empty"])
            }
            "extra-usage-utilization" | "extra-usage-remaining" | "extra-usage-used" => (
                &[("hideIfDisabled", &["disabled"])],
                &["disabled", "no-data"],
            ),
            _ => return None,
        };
        Some(HideRule {
            flags,
            states,
            by_default: &[],
        })
    }
}

/// Ported from src/utils/__tests__/migrations.test.ts. Every kind of widget is
/// compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;

    fn migrated(kind: &str, metadata: Value) -> Option<Value> {
        let item = json!({"id": "1", "type": kind, "metadata": metadata});
        let mut settings = json!({"version": 3, "lines": [[item]]});
        assert_eq!(migrate(&mut settings), Some(3.0));
        assert_eq!(settings["version"], 4);
        settings["lines"][0][0].get("metadata").cloned()
    }

    #[test]
    fn joins_hide_flags_in_one_list() {
        for (kind, metadata, expected) in [
            (
                "git-branch",
                json!({"hideNoGit": "true"}),
                json!({"hide": "no-git"}),
            ),
            (
                "git-ahead-behind",
                json!({"hideNoGit": "true"}),
                json!({"hide": "no-git,no-upstream,zero"}),
            ),
            (
                "git-pr",
                json!({"hideStatus": "true", "hideNoGit": "true"}),
                json!({"hide": "no-git,no-data,status"}),
            ),
            (
                "git-conflicts",
                json!({"hideNoGit": "true", "zeroDisplay": "hidden"}),
                json!({"hide": "no-git,zero"}),
            ),
            (
                "git-conflicts",
                json!({"hideNoGit": "true", "zeroDisplay": "clean"}),
                json!({"zeroDisplay": "clean", "hide": "no-git"}),
            ),
            // A list that was there, even an empty one, over the default
            (
                "git-ahead-behind",
                json!({"hide": "", "hideNoGit": "false"}),
                json!({"hide": ""}),
            ),
            (
                "git-ahead-behind",
                json!({"hide": " no-git,other", "hideNoGit": "false"}),
                json!({"hide": "no-git"}),
            ),
            // Nothing to convert
            (
                "model",
                json!({"hideNoGit": "true"}),
                json!({"hideNoGit": "true"}),
            ),
            ("git-branch", json!({"hide": "x"}), json!({"hide": "x"})),
        ] {
            assert_eq!(
                migrated(kind, metadata.clone()),
                Some(expected),
                "{kind} {metadata}"
            );
        }
        for kind in ["git-branch", "git-ahead-behind"] {
            assert_eq!(migrated(kind, json!({"hideNoGit": "false"})), None);
        }
    }

    #[test]
    fn tells_old_settings_from_those_without_a_version() {
        let line = json!([[{"type": "skills", "metadata": {"hideWhenEmpty": "true"}}]]);
        let mut settings = json!({"lines": line, "powerline": {}});
        assert_eq!(migrate(&mut settings), None);
        assert_eq!(
            settings["lines"][0][0]["metadata"],
            json!({"hide": "empty"})
        );
        assert_eq!(settings.get("version"), None);

        assert!(is_version_1(&json!({"lines": line, "x": 1})));
        assert!(!is_version_1(&settings));
        for version in [json!(4), json!(5), json!("3"), Value::Null] {
            let mut settings = json!({"version": version, "lines": line});
            assert_eq!(migrate(&mut settings), None);
            assert_eq!(settings["lines"], line);
        }
    }

    #[test]
    fn keeps_what_version_1_had() {
        let mut settings = json!({
            "globalBold": true, "colorLevel": 3, "defaultSeparator": "|", "flexMode": "full",
            "defaultPadding": 1,
            "lines": [
                [{"type": "model", "color": "cyan"}, {"type": "separator"}, {"id": 1, "type": "git-branch"}],
                "x", [5, {"type": 5}, []],
            ],
        });
        assert_eq!(migrate(&mut settings), Some(1.0));
        let names: Vec<_> = settings.as_object().unwrap().keys().collect();
        let expected = [
            "lines",
            "colorLevel",
            "defaultSeparator",
            "globalBold",
            "version",
            "updatemessage",
        ];
        assert_eq!(names, expected);
        assert_eq!(settings["version"], 4);
        assert_eq!(settings["updatemessage"]["remaining"], 12);
        let ids = [0, 1].map(|index| settings["lines"][0][index]["id"].take());
        assert_ne!(ids[0], ids[1]);
        assert!(ids.iter().all(Value::is_string));
        let expected = json!([
            [{"type": "model", "color": "cyan", "id": null}, {"id": null, "type": "git-branch"}],
            [],
        ]);
        assert_eq!(settings["lines"], expected);
    }

    #[test]
    fn keeps_separators_of_version_1_without_a_default() {
        for (default, count) in [
            (json!(""), 1),
            (json!(null), 1),
            (json!(0), 1),
            (json!("|"), 0),
            (json!(1), 0),
        ] {
            let mut settings = json!({"version": 1, "lines": [[{"type": "separator"}]], "defaultSeparator": default});
            assert_eq!(migrate(&mut settings), Some(1.0));
            assert_eq!(
                settings["lines"][0].as_array().unwrap().len(),
                count,
                "{default}"
            );
        }
    }

    #[test]
    fn keeps_all_that_version_2_had() {
        let mut settings =
            json!({"updatemessage": {}, "version": 2, "x": 1, "powerline": {"enabled": true}});
        assert_eq!(migrate(&mut settings), Some(2.0));
        let update = &settings["updatemessage"];
        assert!(update["message"].as_str().unwrap().contains("v2.0.2"));
        let names: Vec<_> = settings.as_object().unwrap().keys().collect();
        assert_eq!(names, ["updatemessage", "version", "x", "powerline"]);
    }
}
