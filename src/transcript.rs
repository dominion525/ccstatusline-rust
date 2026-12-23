//! Token totals from the transcript Claude Code keeps of a session: one JSON
//! record a line.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

use memchr::memmem::Finder;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::json;

const READ_BUFFER_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenTotals {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_creation: f64,
}

/// The session's totals. A transcript that is missing or can't be read to its
/// end counts as empty.
pub fn read_token_totals(path: &Path) -> TokenTotals {
    File::open(path)
        .and_then(|file| count_tokens(BufReader::with_capacity(READ_BUFFER_BYTES, file)))
        .unwrap_or_default()
}

fn count_tokens(mut reader: impl BufRead) -> io::Result<TokenTotals> {
    // Most records have no usage. Looking for the key costs less than parsing
    // them; a key can also be written with \u escapes
    let usage_key = Finder::new("\"usage\"");
    let escape = Finder::new("\\u");

    let mut counter = Counter::default();
    let mut line = Vec::new();
    let mut is_first = true;
    while reader.read_until(b'\n', &mut line)? > 0 {
        let mut record = line.as_slice();
        if is_first {
            record = record.strip_prefix(b"\xef\xbb\xbf").unwrap_or(record);
            is_first = false;
        }
        if (usage_key.find(record).is_some() || escape.find(record).is_some())
            && let Some(message) = parse_message(record)
        {
            counter.add(message);
        }
        line.clear();
    }
    Ok(counter.finish())
}

#[derive(Deserialize)]
struct Record {
    #[serde(default, deserialize_with = "json::object")]
    message: Message,
}

/// The parts of a message that count. Absent and `null` differ in all of them.
#[derive(Default, Deserialize)]
struct Message {
    #[serde(default, deserialize_with = "present")]
    id: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    stop_reason: Option<Value>,
    #[serde(default, deserialize_with = "present")]
    usage: Option<Value>,
}

fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

/// The record's message, if the line is a record that has one.
fn parse_message(line: &[u8]) -> Option<Message> {
    let mut deserializer = serde_json::Deserializer::from_slice(line);
    let record: Result<Record, _> = json::object(&mut deserializer);
    if let Ok(record) = record
        && deserializer.end().is_ok()
    {
        return Some(record.message);
    }

    // Reading only the fields above fails on some records the original accepts,
    // such as ones that repeat a key or have a message of another type
    let mut record = json::parse(&String::from_utf8_lossy(line)).ok()?;
    let message = record.get_mut("message")?;
    let mut take = |key| message.get_mut(key).map(Value::take);
    Some(Message {
        id: take("id"),
        stop_reason: take("stop_reason"),
        usage: take("usage"),
    })
}

/// One usage record of a response.
struct Entry {
    message_id: Option<String>,
    /// Whether the record says the response is still being written.
    is_unfinished: bool,
    tokens: TokenTotals,
}

/// Adds up responses. Claude Code writes a response as several records, which
/// share its id and repeat its usage.
#[derive(Default)]
struct Counter {
    totals: TokenTotals,
    has_stop_reasons: bool,
    counted_output: HashMap<String, f64>,
    last: Option<Entry>,
}

impl Counter {
    fn add(&mut self, message: Message) {
        let Some(usage) = message.usage.filter(is_truthy) else {
            return;
        };
        let has_stop_reason = message.stop_reason.is_some();
        let is_finished = message.stop_reason.as_ref().is_some_and(is_truthy);
        let entry = Entry {
            message_id: match message.id {
                Some(Value::String(id)) if !id.is_empty() => Some(id),
                _ => None,
            },
            is_unfinished: message.stop_reason == Some(Value::Null),
            tokens: parse_usage(&usage),
        };

        // Until a record has the field, every record counts. From then on only
        // finished ones do, so what was counted before is dropped
        if has_stop_reason && !self.has_stop_reasons {
            self.has_stop_reasons = true;
            self.totals = TokenTotals::default();
            self.counted_output.clear();
        }
        if !self.has_stop_reasons || is_finished {
            self.count(&entry);
        }
        self.last = Some(entry);
    }

    /// Counts a response once, with the largest output any of its records has.
    fn count(&mut self, entry: &Entry) {
        let tokens = entry.tokens;
        if let Some(id) = &entry.message_id {
            if let Some(counted) = self.counted_output.get_mut(id) {
                if tokens.output > *counted {
                    self.totals.output += tokens.output - *counted;
                    *counted = tokens.output;
                }
                return;
            }
            self.counted_output.insert(id.clone(), tokens.output);
        }
        self.totals.input += tokens.input;
        self.totals.output += tokens.output;
        self.totals.cache_read += tokens.cache_read;
        self.totals.cache_creation += tokens.cache_creation;
    }

    fn finish(mut self) -> TokenTotals {
        // The response being written right now counts too
        if let Some(entry) = self.last.take_if(|entry| entry.is_unfinished) {
            self.count(&entry);
        }
        self.totals
    }
}

fn parse_usage(usage: &Value) -> TokenTotals {
    let count = |key| {
        usage
            .get(key)
            .and_then(Value::as_f64)
            .map_or(0.0, |count| count.max(0.0))
    };
    TokenTotals {
        input: count("input_tokens"),
        output: count("output_tokens"),
        cache_read: count("cache_read_input_tokens"),
        cache_creation: count("cache_creation_input_tokens"),
    }
}

/// Whether JavaScript takes the value for true in a condition.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// The token cases of src/utils/__tests__/jsonl-metrics.test.ts and the forward
/// reading cases of jsonl-lines.test.ts, without the context length, which this
/// port doesn't have yet.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn totals(input: f64, output: f64, cache_read: f64, cache_creation: f64) -> TokenTotals {
        TokenTotals {
            input,
            output,
            cache_read,
            cache_creation,
        }
    }

    fn count(transcript: impl AsRef<[u8]>) -> TokenTotals {
        count_tokens(transcript.as_ref()).unwrap()
    }

    /// A record with `id` and `stop_reason` as JSON, left out when empty.
    fn usage(id: &str, stop_reason: &str, tokens: [u32; 4]) -> String {
        let field = |key: &str, value: &str| match value {
            "" => String::new(),
            value => format!(r#""{key}":{value},"#),
        };
        let [input, output, read, creation] = tokens;
        format!(
            r#"{{"message":{{{}{}"usage":{{"input_tokens":{input},"output_tokens":{output},"cache_read_input_tokens":{read},"cache_creation_input_tokens":{creation}}}}}}}"#,
            field("id", id),
            field("stop_reason", stop_reason),
        )
    }

    const NULL: &str = "null";
    const END: &str = r#""end_turn""#;
    const TOOL: &str = r#""tool_use""#;
    const A: &str = r#""msg_a""#;
    const B: &str = r#""msg_b""#;

    #[test]
    fn reads_malformed_counts_as_zero() {
        let line = r#"{"message":{"stop_reason":"end_turn","usage":{"input_tokens":"12","output_tokens":-7,"cache_read_input_tokens":5000}}}"#;
        assert_eq!(count(line), totals(0.0, 0.0, 5000.0, 0.0));
    }

    #[test]
    fn counts_every_record_without_stop_reasons() {
        let lines = [
            usage("", "", [100, 50, 20, 10]),
            usage("", "", [200, 80, 30, 20]),
        ];
        assert_eq!(count(lines.join("\n")), totals(300.0, 130.0, 50.0, 30.0));
    }

    #[test]
    fn counts_sidechains_and_api_errors() {
        let sidechain = usage("", "", [500, 10, 5, 5]).replacen('{', r#"{"isSidechain":true,"#, 1);
        let error = usage("", "", [999, 1, 1, 1]).replacen('{', r#"{"isApiErrorMessage":true,"#, 1);
        let lines = [usage("", "", [100, 50, 20, 10]), sidechain, error];
        assert_eq!(count(lines.join("\n")), totals(1599.0, 61.0, 26.0, 16.0));
    }

    #[test]
    fn skips_unfinished_records_of_finished_responses() {
        let lines = [
            usage("", NULL, [1, 30, 12000, 11000]),
            usage("", NULL, [1, 30, 12000, 11000]),
            usage("", TOOL, [1, 150, 12000, 11000]),
            usage("", NULL, [1, 25, 23000, 500]),
            usage("", END, [1, 400, 23000, 500]),
        ];
        assert_eq!(
            count(lines.join("\n")),
            totals(2.0, 550.0, 35000.0, 11500.0)
        );
    }

    #[test]
    fn counts_a_response_split_over_records_once() {
        let line = usage(A, TOOL, [1, 150, 12000, 11000]);
        let lines = [line.clone(), line.clone(), line];
        assert_eq!(
            count(lines.join("\n")),
            totals(1.0, 150.0, 12000.0, 11000.0)
        );
    }

    #[test]
    fn counts_the_largest_output_of_a_response() {
        for outputs in [[0, 150], [150, 0]] {
            let lines = outputs.map(|output| usage(A, TOOL, [1, output, 0, 0]));
            assert_eq!(count(lines.join("\n")), totals(1.0, 150.0, 0.0, 0.0));
        }
    }

    #[test]
    fn counts_a_response_once_when_another_separates_its_records() {
        let lines = [
            usage(A, END, [10, 5, 100, 0]),
            usage(B, TOOL, [2, 1, 3978, 12278]),
            usage(A, END, [10, 50, 100, 0]),
            usage(B, TOOL, [2, 287, 3978, 12278]),
        ];
        assert_eq!(
            count(lines.join("\n")),
            totals(12.0, 337.0, 4078.0, 12278.0)
        );
    }

    #[test]
    fn replaces_a_counted_response_with_its_unfinished_last_record() {
        let lines = [
            usage(A, TOOL, [1, 150, 0, 0]),
            usage(A, NULL, [1, 300, 0, 0]),
        ];
        assert_eq!(count(lines.join("\n")), totals(1.0, 300.0, 0.0, 0.0));
    }

    #[test]
    fn starts_over_when_stop_reasons_start() {
        let lines = [usage(A, "", [5, 50, 0, 0]), usage(A, TOOL, [1, 150, 0, 0])];
        assert_eq!(count(lines.join("\n")), totals(1.0, 150.0, 0.0, 0.0));
    }

    #[test]
    fn counts_only_the_latest_unfinished_record() {
        let unfinished = [40, 90, 140].map(|output| usage("", NULL, [4, output, 1000, 200]));
        assert_eq!(
            count(unfinished.join("\n")),
            totals(4.0, 140.0, 1000.0, 200.0)
        );

        for (a, b) in [("", ""), (A, B)] {
            let lines = [
                usage(a, NULL, [2, 25, 100, 50]),
                usage(a, END, [2, 80, 100, 50]),
                usage(b, NULL, [3, 30, 200, 25]),
                usage(b, NULL, [3, 120, 200, 25]),
            ];
            assert_eq!(count(lines.join("\n")), totals(5.0, 200.0, 300.0, 75.0));
        }
    }

    #[test]
    fn tells_absent_null_and_empty_stop_reasons_apart() {
        // Neither finished nor being written
        for stop_reason in [r#""""#, "false", "0"] {
            let line = usage("", stop_reason, [1, 1, 1, 1]);
            assert_eq!(count(line), TokenTotals::default(), "{stop_reason}");
        }
        let lines = [usage("", END, [1, 1, 0, 0]), usage("", "", [5, 5, 0, 0])];
        assert_eq!(count(lines.join("\n")), totals(1.0, 1.0, 0.0, 0.0));
    }

    #[test]
    fn counts_records_without_a_usable_id_separately() {
        for id in [r#""""#, "1", "null"] {
            let line = usage(id, END, [1, 2, 3, 4]);
            assert_eq!(
                count(format!("{line}\n{line}")),
                totals(2.0, 4.0, 6.0, 8.0),
                "{id}"
            );
        }
    }

    #[test]
    fn accepts_the_records_json_parse_accepts() {
        let message = r#""message":{"usage":{"input_tokens":5}}"#;
        let nested = format!("{}{}", "[".repeat(200), "]".repeat(200));
        for record in [
            format!("{{{message}}}"),
            format!(r#"{{"x":"\ud83d",{message}}}"#),
            format!(r#"{{"\ud83d":1,{message}}}"#),
            format!(r#"{{"x":1e999,{message}}}"#),
            format!(r#"{{"x":{nested},{message}}}"#),
            format!(r#"{{"message":1,{message}}}"#),
            format!(r#"{{"message":{{"usage":1}},{message}}}"#),
            r#"{"message":{"id":"\ud83d","usage":{"input_tokens":5}}}"#.into(),
            r#"{"message":{"usage":1,"usage":{"input_tokens":5}}}"#.into(),
            r#"{"message":{"\u0075sage":{"input_tokens":5}}}"#.into(),
            r#"{"\u006dessage":{"usage":{"input_tokens":5}}}"#.into(),
        ] {
            assert_eq!(count(&record).input, 5.0, "{record}");
        }

        let mut invalid_utf8 = b"{\"x\":\"\xff\",\"\xff\":1,".to_vec();
        invalid_utf8.extend_from_slice(message.as_bytes());
        invalid_utf8.push(b'}');
        assert_eq!(count(invalid_utf8).input, 5.0);
    }

    #[test]
    fn ignores_lines_that_are_not_usage_records() {
        let record = usage("", "", [5, 0, 0, 0]);
        for line in [
            "not json",
            r#""usage""#,
            r#"{"usage":{"input_tokens":1}}"#,
            r#"[{"usage":{"input_tokens":1}}]"#,
            r#"{"message":"usage","x":"usage"}"#,
            r#"{"message":null,"x":"usage"}"#,
            r#"{"message":["a",null,{"input_tokens":1}],"x":"usage"}"#,
            r#"{"message":{"usage":null}}"#,
            r#"{"message":{"usage":0,"stop_reason":"end_turn"}}"#,
            r#"{"message":{"usage":{"input_tokens":1}}} x"#,
            r#"{"message":{"usage":{"input_tokens":1}}"#,
        ] {
            assert_eq!(count(format!("{line}\n{record}")).input, 5.0, "{line}");
        }
    }

    #[test]
    fn splits_records_at_line_feeds_only() {
        let record = usage("", "", [1, 0, 0, 0]);
        // Without a final line feed, with CRLF, and with empty lines
        assert_eq!(count(format!("\n{record}\r\n\n{record}")).input, 2.0);
        // Line separators inside a string
        let separators = record.replacen('{', "{\"x\":\"\u{2028}\u{2029}\",", 1);
        assert_eq!(count(format!("{separators}\n{record}\n")).input, 2.0);
        // A lone carriage return joins two records into a malformed one
        assert_eq!(count(format!("{record}\r{record}\n{record}")).input, 1.0);
    }

    #[test]
    fn ignores_a_byte_order_mark_on_the_first_line_only() {
        let record = usage("", "", [1, 0, 0, 0]);
        let transcript = format!("\u{feff}{record}\n\u{feff}{record}\n{record}");
        assert_eq!(count(transcript).input, 2.0);
    }

    #[test]
    fn reads_records_longer_than_the_buffer() {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        // Puts the emoji across the end of the first read
        let padding = "x".repeat(READ_BUFFER_BYTES - 8);
        let long = usage("", END, [2, 3, 4, 1]).replacen(
            '{',
            &format!(r#"{{"x":"{padding}😀{padding}","#),
            1,
        );
        std::fs::write(&path, format!("{long}\n{}", usage("", END, [5, 6, 7, 2]))).unwrap();
        assert_eq!(read_token_totals(&path), totals(7.0, 9.0, 11.0, 3.0));
    }

    #[test]
    fn counts_an_unreadable_transcript_as_empty() {
        struct Failing;
        impl io::Read for Failing {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("disk"))
            }
        }
        let record = usage("", "", [1, 0, 0, 0]) + "\n";
        let reader = BufReader::new(io::Read::chain(record.as_bytes(), Failing));
        assert!(count_tokens(reader).is_err());

        let directory = TempDir::new();
        assert_eq!(read_token_totals(&directory), TokenTotals::default());
        assert_eq!(
            read_token_totals(&directory.join("missing")),
            TokenTotals::default()
        );
    }
}
