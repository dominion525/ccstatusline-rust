//! JSON as the original reads it.

use std::fmt;
use std::marker::PhantomData;

use serde::de::value::MapAccessDeserializer;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Parses JSON, reading half of a surrogate pair (`"\ud83d"`) as U+FFFD.
///
/// JavaScript leaves such halves behind when it cuts a string in the middle of
/// an emoji, and JSON.stringify and JSON.parse pass them on. The original's
/// output turns them into U+FFFD, while serde_json rejects the whole text.
pub fn parse(text: &str) -> serde_json::Result<Value> {
    serde_json::from_str(text).or_else(|error| match replace_lone_surrogates(text) {
        Some(replaced) => serde_json::from_str(&replaced),
        None => Err(error),
    })
}

/// A number as JavaScript writes it, without the `.0` of a whole one.
pub fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

/// A struct from an object only. Serde alone would also read it from an array.
pub fn object<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct ObjectVisitor<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("an object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(ObjectVisitor(PhantomData))
}

/// The text with `\ufffd` for every escape of an unpaired surrogate, or `None`
/// when it has none.
fn replace_lone_surrogates(text: &str) -> Option<String> {
    let mut result = String::new();
    let mut copied = 0;
    let mut index = 0;
    while let Some(offset) = text[index..].find('\\') {
        index += offset;
        index += match escaped_unit(&text[index..]) {
            Some(0xd800..=0xdbff)
                if matches!(escaped_unit(&text[index + 6..]), Some(0xdc00..=0xdfff)) =>
            {
                12
            }
            Some(0xd800..=0xdfff) => {
                result.push_str(&text[copied..index]);
                result.push_str("\\ufffd");
                copied = index + 6;
                6
            }
            Some(_) => 6,
            // A backslash and the character it escapes
            None => 1 + text[index + 1..].chars().next().map_or(0, char::len_utf8),
        };
    }
    if copied == 0 {
        return None;
    }
    result.push_str(&text[copied..]);
    Some(result)
}

/// The UTF-16 unit that a `\uXXXX` at the start of the text stands for.
fn escaped_unit(text: &str) -> Option<u16> {
    let digits = text.strip_prefix("\\u")?.get(..4)?;
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u16::from_str_radix(digits, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_unpaired_surrogates_as_replacement_characters() {
        for (json, expected) in [
            (r#""\ud83d""#, "\u{fffd}"),
            (r#""\uDE00""#, "\u{fffd}"),
            (r#""a\ud83dbc""#, "a\u{fffd}bc"),
            (r#""\ud83d\n""#, "\u{fffd}\n"),
            (r#""\ud83d\u0041""#, "\u{fffd}A"),
            (r#""\ude00\ud83d""#, "\u{fffd}\u{fffd}"),
            (r#""\ud83d\ud83d\ude00""#, "\u{fffd}😀"),
            // Not surrogates by themselves, next to one that is
            (r#""\ud83d \uD83D\uDE00""#, "\u{fffd} 😀"),
            (r#""\ud83d \\ud83d \"é""#, "\u{fffd} \\ud83d \"é"),
        ] {
            assert_eq!(parse(json).unwrap(), expected, "{json}");
        }
    }

    #[test]
    fn still_rejects_malformed_json() {
        for json in [
            r#"{"a":1,}"#,
            r#"{"a":"\ud83d",}"#,
            r#""\ud83"#,
            r#""\ud83é""#,
            r#""\u+123""#,
            "\"\\",
        ] {
            assert!(parse(json).is_err(), "{json}");
        }
    }
}
