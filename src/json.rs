//! JSON as the original reads it.

use std::fmt;
use std::marker::PhantomData;
use std::path::Path;

use serde::de::value::MapAccessDeserializer;
use serde::de::{DeserializeSeed, Error, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

use crate::{js, node};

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

/// The JSON in a file, or `None` when it can't be read.
pub fn read(path: &Path) -> Option<Value> {
    parse(&node::read_text(path)?).ok()
}

/// `Some(None)` for a value that is missing or null, `None` for one that can't
/// be read.
pub fn optional<'a, T>(
    object: &'a Map<String, Value>,
    key: &str,
    read: impl Fn(&'a Value) -> Option<T>,
) -> Option<Option<T>> {
    match object.get(key) {
        None | Some(Value::Null) => Some(None),
        Some(value) => read(value).map(Some),
    }
}

/// A number as JavaScript writes it, without the `.0` of a whole one.
pub fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

/// The JSON as JSON.stringify writes it with an indent of 2.
pub fn stringify_pretty(value: &Value) -> String {
    fn with_plain_numbers(value: &Value) -> Value {
        match value {
            Value::Number(number) => number.as_f64().map_or(value.clone(), self::number),
            Value::Array(items) => items.iter().map(with_plain_numbers).collect(),
            Value::Object(members) => {
                let members = members.iter();
                members
                    .map(|(key, value)| (key.clone(), with_plain_numbers(value)))
                    .collect()
            }
            _ => value.clone(),
        }
    }
    format!("{:#}", with_plain_numbers(value))
}

/// The JSON as JSON.stringify writes what JSON.parse read: its members in their
/// order, without whitespace. A member can be given another value, or is added at
/// the end.
pub fn stringify_again(text: &str, member: Option<(&str, String)>) -> serde_json::Result<String> {
    let write = |text: &str| {
        let mut out = String::with_capacity(text.len() + 32);
        let mut json = serde_json::Deserializer::from_str(text);
        let member = member.as_ref().map(|(key, value)| (*key, value.as_str()));
        let writer = Writer {
            out: &mut out,
            member,
        };
        writer.deserialize(&mut json)?;
        Ok(out)
    };
    write(text).or_else(|error| match replace_lone_surrogates(text) {
        Some(replaced) => write(&replaced),
        None => Err(error),
    })
}

struct Writer<'a> {
    out: &'a mut String,
    member: Option<(&'a str, &'a str)>,
}

impl Writer<'_> {
    fn write_string(&mut self, text: &str) {
        self.out.push_str(&Value::from(text).to_string());
    }
}

impl<'de> DeserializeSeed<'de> for Writer<'_> {
    type Value = ();

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Writer<'_> {
    type Value = ();

    fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        formatter.write_str("JSON")
    }

    fn visit_unit<E>(self) -> Result<(), E> {
        self.out.push_str("null");
        Ok(())
    }

    fn visit_bool<E>(self, value: bool) -> Result<(), E> {
        self.out.push_str(if value { "true" } else { "false" });
        Ok(())
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<(), E> {
        self.visit_f64(value as f64)
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<(), E> {
        self.visit_f64(value as f64)
    }

    fn visit_f64<E>(self, value: f64) -> Result<(), E> {
        if value < 0.0 {
            self.out.push('-');
        }
        let value = value.abs();
        self.out.push_str(&if value < 1e21 {
            js::number_to_string(value)
        } else {
            format!("{value:e}").replace('e', "e+")
        });
        Ok(())
    }

    fn visit_str<E>(mut self, value: &str) -> Result<(), E> {
        self.write_string(value);
        Ok(())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<(), A::Error> {
        self.out.push('[');
        let start = self.out.len();
        loop {
            let end = self.out.len();
            if end > start {
                self.out.push(',');
            }
            let writer = Writer {
                out: &mut *self.out,
                member: None,
            };
            if items.next_element_seed(writer)?.is_none() {
                self.out.truncate(end);
                break;
            }
        }
        self.out.push(']');
        Ok(())
    }

    fn visit_map<A: MapAccess<'de>>(mut self, mut members: A) -> Result<(), A::Error> {
        self.out.push('{');
        let mut separator = "";
        while let Some(key) = members.next_key::<String>()? {
            self.out.push_str(separator);
            separator = ",";
            self.write_string(&key);
            self.out.push(':');
            let start = self.out.len();
            let writer = Writer {
                out: &mut *self.out,
                member: None,
            };
            members.next_value_seed(writer)?;
            if let Some((_, value)) = self.member.take_if(|(name, _)| *name == key) {
                self.out.replace_range(start.., value);
            }
        }
        if let Some((key, value)) = self.member {
            self.out.push_str(separator);
            self.write_string(key);
            self.out.push(':');
            self.out.push_str(value);
        }
        self.out.push('}');
        Ok(())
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
