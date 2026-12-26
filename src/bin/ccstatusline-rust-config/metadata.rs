//! The metadata of an item in the settings being edited: what is set of the
//! widget besides what all of them have. All its values are text.

use serde_json::{Value, json};

pub fn get<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    item["metadata"][key].as_str()
}

pub fn is_on(item: &Value, key: &str) -> bool {
    get(item, key) == Some("true")
}

pub fn set(item: &mut Value, key: &str, value: &str) {
    if !item["metadata"].is_object() {
        item["metadata"] = json!({});
    }
    item["metadata"][key] = value.into();
}

/// Metadata that is left without values goes too.
pub fn remove(item: &mut Value, keys: &[&str]) {
    let Some(item) = item.as_object_mut() else {
        return;
    };
    let metadata = item.get_mut("metadata").and_then(Value::as_object_mut);
    let is_empty = metadata.is_none_or(|metadata| {
        metadata.retain(|key, _| !keys.contains(&key.as_str()));
        metadata.is_empty()
    });
    if is_empty {
        item.shift_remove("metadata");
    }
}

pub fn toggle(item: &mut Value, key: &str) {
    let toggled = if is_on(item, key) { "false" } else { "true" };
    set(item, key, toggled);
}

/// Like `toggle`, but off is that there is no value.
pub fn toggle_present(item: &mut Value, key: &str) {
    if is_on(item, key) {
        remove(item, &[key]);
    } else {
        set(item, key, "true");
    }
}

/// The value, or the first of the known ones if it isn't one of them.
pub fn one_of(item: &Value, key: &str, known: &[&'static str]) -> &'static str {
    let value = get(item, key);
    let known_value = known.iter().find(|known| Some(**known) == value);
    known_value.unwrap_or(&known[0])
}

/// The known value after the current one.
pub fn next_of(item: &Value, key: &str, known: &[&'static str]) -> &'static str {
    let current = one_of(item, key, known);
    let index = known.iter().position(|value| *value == current);
    known[index.map_or(0, |index| index + 1) % known.len()]
}

/// Goes to the next known value. The first is that there is none.
pub fn cycle(item: &mut Value, key: &str, known: &[&'static str]) {
    let next = next_of(item, key, known);
    if next == known[0] {
        remove(item, &[key]);
    } else {
        set(item, key, next);
    }
}
