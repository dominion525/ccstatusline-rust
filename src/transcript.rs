//! What the transcript Claude Code keeps of a session tells: one JSON record a
//! line.

mod cache;
mod effort;
mod speed;
mod title;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use memchr::memmem::Finder;
use memchr::memrchr;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::js;
use crate::json;

pub use cache::{CacheUse, last_cache_use};
pub use effort::last_chosen_effort;
use speed::{Collector, collect_agent_ids, subagent_transcripts};
pub use speed::{SpeedLog, SpeedMetrics};
pub use title::session_title;

const READ_BUFFER_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenTotals {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_creation: f64,
}

impl TokenTotals {
    pub fn cached(&self) -> f64 {
        self.cache_read + self.cache_creation
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TokenMetrics {
    pub totals: TokenTotals,
    /// The tokens in the context, as far as the transcript tells.
    pub context_length: f64,
}

/// What to read besides the token counts.
#[derive(Debug, Clone, Copy, Default)]
pub struct Wanted {
    pub speed: bool,
    /// The speed of the last seconds too.
    pub speed_windows: bool,
}

#[derive(Debug, Default)]
pub struct Transcript {
    pub tokens: TokenMetrics,
    pub compactions: Compactions,
    /// Only if wanted.
    pub speed: Option<SpeedLog>,
}

/// The compactions of the main conversation, by what triggered them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Compactions {
    pub auto: u32,
    pub manual: u32,
    pub unknown: u32,
    /// How much smaller they made the context, as far as they tell.
    pub reclaimed_tokens: f64,
}

impl Compactions {
    pub fn count(&self) -> u32 {
        self.auto + self.manual + self.unknown
    }

    fn add(&mut self, metadata: Option<&Value>) {
        let get = |key| metadata.and_then(|metadata| metadata.get(key));
        match get("trigger").and_then(Value::as_str) {
            Some("auto") => self.auto += 1,
            Some("manual") => self.manual += 1,
            _ => self.unknown += 1,
        }
        let tokens = |key| get(key).and_then(Value::as_f64);
        if let (Some(before), Some(after)) = (tokens("preTokens"), tokens("postTokens")) {
            self.reclaimed_tokens += (before - after).max(0.0);
        }
    }
}

/// Reads a session's transcript once for all that is wanted. One that is
/// missing or can't be read to its end counts as empty.
pub fn read(path: &Path, wanted: Wanted) -> Transcript {
    if !wanted.speed {
        return open(path).and_then(count_tokens).unwrap_or_default();
    }
    read_with_speed(path, wanted.speed_windows).unwrap_or_else(|_| Transcript {
        speed: Some(SpeedLog::default()),
        ..Default::default()
    })
}

fn open(path: &Path) -> io::Result<impl BufRead + use<>> {
    let file = File::open(path)?;
    Ok(BufReader::with_capacity(READ_BUFFER_BYTES, file))
}

fn count_tokens(reader: impl BufRead) -> io::Result<Transcript> {
    let mut counter = Counter::default();
    let is_relevant = has_any(&["\"usage\"", COMPACT_BOUNDARY, ESCAPE]);
    for_each_line(reader, |line| {
        if is_relevant(line)
            && let Some(record) = parse_record(line)
        {
            counter.add(record);
        }
    })?;
    Ok(counter.finish(None))
}

/// What a line of a user record or a response has.
const SPEED_MARKS: [&str; 3] = ["\"usage\"", "\"user\"", ESCAPE];

fn read_with_speed(path: &Path, windows: bool) -> io::Result<Transcript> {
    let mut counter = Counter::default();
    let mut collector = Collector::of_session();
    let mut agent_ids = HashSet::new();
    let is_relevant = has_any(&[SPEED_MARKS.as_slice(), &[COMPACT_BOUNDARY]].concat());
    let names_agent = has_any(&["\"agentId\""]);
    for_each_line(open(path)?, |line| {
        // A window ends at the latest record of any kind
        if (windows || is_relevant(line))
            && let Some(record) = parse_record(line)
        {
            collector.add(&record);
            counter.add(record);
        }
        if names_agent(line)
            && let Ok(record) = json::parse(&String::from_utf8_lossy(line))
        {
            collect_agent_ids(&record, &mut agent_ids);
        }
    })?;

    let mut speed = collector.finish();
    for path in subagent_transcripts(path, &agent_ids) {
        if let Ok(log) = read_subagent(&path, windows) {
            speed.append(log);
        }
    }
    Ok(counter.finish(Some(speed)))
}

fn read_subagent(path: &Path, windows: bool) -> io::Result<SpeedLog> {
    let mut collector = Collector::of_subagent();
    let is_relevant = has_any(&SPEED_MARKS);
    for_each_line(open(path)?, |line| {
        if (windows || is_relevant(line))
            && let Some(record) = parse_record(line)
        {
            collector.add(&record);
        }
    })?;
    Ok(collector.finish())
}

/// The start of a \u escape, which any text can be written with.
const ESCAPE: &str = "\\u";

/// Whether a line has any of the texts. Most records don't matter, and looking
/// for what the others have costs less than parsing them.
fn has_any(texts: &[&str]) -> impl Fn(&[u8]) -> bool + use<> {
    let finders: Vec<_> = texts
        .iter()
        .map(|text| Finder::new(text).into_owned())
        .collect();
    move |line| finders.iter().any(|finder| finder.find(line).is_some())
}

fn for_each_line(reader: impl BufRead, mut f: impl FnMut(&[u8])) -> io::Result<()> {
    for_each_line_while(reader, |line| {
        f(line);
        true
    })
}

/// Reads lines until one for which `f` returns false.
fn for_each_line_while(
    mut reader: impl BufRead,
    mut f: impl FnMut(&[u8]) -> bool,
) -> io::Result<()> {
    let mut line = Vec::new();
    let mut is_first = true;
    while reader.read_until(b'\n', &mut line)? > 0 {
        let mut record = line.as_slice();
        if is_first {
            record = record.strip_prefix(b"\xef\xbb\xbf").unwrap_or(record);
            is_first = false;
        }
        if !f(record) {
            break;
        }
        line.clear();
    }
    Ok(())
}

/// The subtype of the record Claude Code writes where it compacted the context.
const COMPACT_BOUNDARY: &str = "compact_boundary";

#[derive(Deserialize)]
struct Record {
    r#type: Option<Value>,
    subtype: Option<Value>,
    timestamp: Option<Value>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<Value>,
    #[serde(rename = "isApiErrorMessage")]
    is_api_error: Option<Value>,
    #[serde(rename = "compactMetadata")]
    compact_metadata: Option<Value>,
    #[serde(default, deserialize_with = "json::object")]
    message: Message,
}

impl Record {
    fn is_on_sidechain(&self) -> bool {
        self.is_sidechain == Some(Value::Bool(true))
    }

    fn is_compact_boundary(&self) -> bool {
        self.r#type.as_ref().is_some_and(|kind| kind == "system")
            && self
                .subtype
                .as_ref()
                .is_some_and(|subtype| subtype == COMPACT_BOUNDARY)
            && !self.is_on_sidechain()
    }

    /// The size of the context that a compaction left.
    fn compacted_tokens(&self) -> Option<f64> {
        let tokens = self.compact_metadata.as_ref()?.get("postTokens")?;
        tokens.as_f64().map(|tokens| tokens.max(0.0))
    }

    fn is_api_error(&self) -> bool {
        self.is_api_error.as_ref().is_some_and(is_truthy)
    }

    /// When it was written, in milliseconds since the Unix epoch.
    fn at_ms(&self) -> Option<f64> {
        js::parse_date(self.timestamp.as_ref()?.as_str()?)
    }

    /// When it was written, if it is a response that used tokens.
    fn served_at_ms(&self) -> Option<f64> {
        let usage = self.message.usage.as_ref()?;
        let has_count = |key| usage.get(key).is_some_and(Value::is_number);
        let is_served = has_count("input_tokens")
            && has_count("output_tokens")
            && !self.is_on_sidechain()
            && self.is_api_error != Some(Value::Bool(true));
        is_served.then(|| self.at_ms())?
    }

    /// When a response of the main conversation was written.
    fn response_at_ms(&self) -> Option<f64> {
        let is_main = !self.is_on_sidechain() && !self.is_api_error();
        is_main.then(|| self.at_ms())?
    }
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

fn parse_record(line: &[u8]) -> Option<Record> {
    let mut deserializer = serde_json::Deserializer::from_slice(line);
    let record: Result<Record, _> = json::object(&mut deserializer);
    if let Ok(record) = record
        && deserializer.end().is_ok()
    {
        return Some(record);
    }

    // Reading only the fields above fails on some records the original accepts,
    // such as ones that repeat a key or have a message of another type
    let mut record = json::parse(&String::from_utf8_lossy(line)).ok()?;
    let mut take = |key| record.get_mut(key).map(Value::take);
    let mut message = take("message").unwrap_or_default();
    let mut take_from_message = |key| message.get_mut(key).map(Value::take);
    Some(Record {
        message: Message {
            id: take_from_message("id"),
            stop_reason: take_from_message("stop_reason"),
            usage: take_from_message("usage"),
        },
        r#type: take("type"),
        subtype: take("subtype"),
        timestamp: take("timestamp"),
        is_sidechain: take("isSidechain"),
        is_api_error: take("isApiErrorMessage"),
        compact_metadata: take("compactMetadata"),
    })
}

/// One usage record of a response.
struct Entry {
    message_id: Option<String>,
    /// Whether the record says the response is still being written.
    is_unfinished: bool,
    /// When it was written, if it tells the length of the context.
    at_ms: Option<f64>,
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
    /// The time and context length of the latest response since the last
    /// compaction.
    latest: Option<(f64, f64)>,
    /// What the last compaction left.
    compacted_tokens: Option<f64>,
    compactions: Compactions,
}

impl Counter {
    fn add(&mut self, record: Record) {
        let is_boundary = record.is_compact_boundary();
        if is_boundary {
            self.compacted_tokens = record.compacted_tokens();
            self.compactions.add(record.compact_metadata.as_ref());
            self.latest = None;
            if let Some(last) = &mut self.last {
                last.at_ms = None;
            }
        }
        let at_ms = record.response_at_ms().filter(|_| !is_boundary);
        let message = record.message;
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
            at_ms,
            tokens: parse_usage(&usage),
        };

        // Until a record has the field, every record counts. From then on only
        // finished ones do, so what was counted before is dropped
        if has_stop_reason && !self.has_stop_reasons {
            self.has_stop_reasons = true;
            self.totals = TokenTotals::default();
            self.latest = None;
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

        if let Some(at_ms) = entry.at_ms
            && self.latest.is_none_or(|(latest_ms, _)| at_ms > latest_ms)
        {
            let length = tokens.input + tokens.cache_creation + tokens.cache_read;
            self.latest = Some((at_ms, length));
        }
    }

    fn finish(mut self, speed: Option<SpeedLog>) -> Transcript {
        // The response being written right now counts too
        if let Some(entry) = self.last.take_if(|entry| entry.is_unfinished) {
            self.count(&entry);
        }
        let latest_length = self.latest.map(|(_, length)| length);
        Transcript {
            tokens: TokenMetrics {
                totals: self.totals,
                context_length: latest_length.or(self.compacted_tokens).unwrap_or(0.0),
            },
            compactions: self.compactions,
            speed,
        }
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

/// The time between the first and the last record that have one, whichever kind
/// they are. The records in between don't matter, so they aren't read.
pub fn duration_ms(path: &Path) -> Option<f64> {
    let mut first_ms = None;
    let mut reader = open(path).ok()?;
    for_each_line_while(&mut reader, |line| {
        first_ms = parse_record(line).and_then(|record| record.at_ms());
        first_ms.is_none()
    })
    .ok()?;
    let first_ms = first_ms?;

    let mut lines = ReverseLines::new(File::open(path).ok()?).ok()?;
    while let Some(line) = lines.next().ok()? {
        let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&line);
        if let Some(last_ms) = parse_record(line).and_then(|record| record.at_ms()) {
            return Some(last_ms - first_ms);
        }
    }
    None
}

/// When the API served each of the transcript's requests. Rejected ones and
/// those of subagents are left out. A transcript that can't be read has none.
pub fn served_at_ms(path: &Path) -> Vec<f64> {
    let mut times = Vec::new();
    let is_relevant = has_any(&["\"usage\"", ESCAPE]);
    let read = open(path).and_then(|reader| {
        for_each_line(reader, |line| {
            if is_relevant(line) {
                times.extend(parse_record(line).and_then(|record| record.served_at_ms()));
            }
        })
    });
    match read {
        Ok(()) => times,
        Err(_) => Vec::new(),
    }
}

/// The model Claude Code names in messages it makes up itself.
const SYNTHETIC_MODEL: &str = "<synthetic>";

/// When the session's last API response was written, in milliseconds since the
/// Unix epoch.
pub fn last_response_at_ms(path: &Path) -> Option<f64> {
    last_response_at(File::open(path).ok()?).ok()?
}

fn last_response_at(file: impl Read + Seek) -> io::Result<Option<f64>> {
    let assistant = Finder::new("\"assistant\"");
    let escape = Finder::new("\\u");
    let mut lines = ReverseLines::new(file)?;
    while let Some(line) = lines.next()? {
        if assistant.find(&line).is_none() && escape.find(&line).is_none() {
            continue;
        }
        let line = line.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&line);
        if let Some(timestamp) = parse_response(line) {
            return Ok(Some(timestamp));
        }
    }
    Ok(None)
}

#[derive(Deserialize)]
struct Response {
    r#type: Option<Value>,
    timestamp: Option<Value>,
    #[serde(rename = "isApiErrorMessage")]
    is_api_error: Option<Value>,
    message: Option<Value>,
}

/// The timestamp of the record, if it is an API response.
fn parse_response(line: &[u8]) -> Option<f64> {
    let mut deserializer = serde_json::Deserializer::from_slice(line);
    let response: Result<Response, _> = json::object(&mut deserializer);
    let response = match response {
        Ok(response) if deserializer.end().is_ok() => response,
        // As in `parse_record`
        _ => {
            let mut record = json::parse(&String::from_utf8_lossy(line)).ok()?;
            let mut take = |key| record.get_mut(key).map(Value::take);
            Response {
                r#type: take("type"),
                timestamp: take("timestamp"),
                is_api_error: take("isApiErrorMessage"),
                message: take("message"),
            }
        }
    };
    let model = response.message.as_ref().and_then(|m| m.get("model"));
    if response.r#type? != "assistant"
        || response.is_api_error == Some(Value::Bool(true))
        || model.is_some_and(|model| model == SYNTHETIC_MODEL)
    {
        return None;
    }
    js::parse_date(response.timestamp?.as_str()?)
}

/// The lines of a file from its last to its first, without the line feeds.
struct ReverseLines<R> {
    reader: R,
    /// Where in the file `unread` starts.
    position: u64,
    /// What was read and not returned yet.
    unread: Vec<u8>,
    /// How much of `unread`, from its start, may have a line feed.
    unsearched: usize,
}

const REVERSE_CHUNK_BYTES: u64 = 64 * 1024;

impl<R: Read + Seek> ReverseLines<R> {
    fn new(mut reader: R) -> io::Result<Self> {
        Ok(ReverseLines {
            position: reader.seek(SeekFrom::End(0))?,
            reader,
            unread: Vec::new(),
            unsearched: 0,
        })
    }

    fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(index) = memrchr(b'\n', &self.unread[..self.unsearched]) {
                let line = self.unread.split_off(index + 1);
                self.unread.pop();
                self.unsearched = index;
                return Ok(Some(line));
            }
            if self.position == 0 {
                self.unsearched = 0;
                let line = std::mem::take(&mut self.unread);
                return Ok((!line.is_empty()).then_some(line));
            }
            // As much again as a long line already has, so that moving it
            // stays in proportion to its length
            let size = REVERSE_CHUNK_BYTES
                .max(self.unread.len() as u64)
                .min(self.position);
            self.position -= size;
            self.reader.seek(SeekFrom::Start(self.position))?;
            let mut chunk = vec![0; size as usize];
            self.reader.read_exact(&mut chunk)?;
            self.unsearched = chunk.len();
            chunk.append(&mut self.unread);
            self.unread = chunk;
        }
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
/// reading cases of jsonl-lines.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of src/utils/__tests__/compaction.test.ts for what is here.
    #[test]
    fn counts_compactions_by_trigger() {
        let boundary = |rest: &str| {
            format!("{{\"type\":\"system\",\"subtype\":\"compact_boundary\"{rest}}}\n")
        };
        let transcript = [
            boundary(r#","compactMetadata":{"trigger":"auto","preTokens":170,"postTokens":20}"#),
            boundary(r#","compactMetadata":{"trigger":"manual","preTokens":5,"postTokens":9}"#),
            boundary(r#","compactMetadata":{"trigger":"auto","preTokens":170}"#),
            boundary(""),
            boundary(r#","isSidechain":true"#),
        ];
        let expected = Compactions {
            auto: 2,
            manual: 1,
            unknown: 1,
            reclaimed_tokens: 150.0,
        };
        let found = count_tokens(transcript.concat().as_bytes()).unwrap();
        assert_eq!(found.compactions, expected);
        assert_eq!(expected.count(), 4);
    }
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
        count_tokens(transcript.as_ref()).unwrap().tokens.totals
    }

    fn context_length(records: &[&str]) -> f64 {
        let transcript = records.join("\n");
        count_tokens(transcript.as_bytes())
            .unwrap()
            .tokens
            .context_length
    }

    /// A finished response written at that second, with more fields as JSON.
    fn response(second: u32, input: u32, fields: &str) -> String {
        let message = r#""stop_reason":"end_turn","usage":{"output_tokens":9,"cache_read_input_tokens":20,"cache_creation_input_tokens":3,"input_tokens":"#;
        format!(
            r#"{{"timestamp":"2026-01-01T10:00:{second:02}.000Z"{fields},"message":{{{message}{input}}}}}}}"#
        )
    }

    fn boundary(fields: &str) -> String {
        format!(r#"{{"type":"system","subtype":"compact_boundary"{fields}}}"#)
    }

    #[test]
    fn measures_the_context_of_the_latest_main_response() {
        let early = response(1, 100, "");
        let late = response(2, 200, "");
        assert_eq!(context_length(&[]), 0.0);
        assert_eq!(context_length(&[&early, &late]), 223.0);
        assert_eq!(context_length(&[&late, &early]), 223.0);
        assert_eq!(context_length(&[&early, &response(1, 300, "")]), 123.0);
        for fields in [r#","isSidechain":true"#, r#","isApiErrorMessage":true"#] {
            assert_eq!(context_length(&[&early, &response(3, 300, fields)]), 123.0);
        }
        let untimed = response(3, 300, "").replace("2026-01-01T", "not-a-timestamp ");
        assert_eq!(context_length(&[&untimed, &early]), 123.0);
        assert_eq!(context_length(&[&untimed]), 0.0);
        let unfinished = response(3, 300, "").replace(r#""end_turn""#, "null");
        assert_eq!(context_length(&[&early, &unfinished]), 323.0);
        assert_eq!(context_length(&[&early, &unfinished, &late]), 223.0);
    }

    #[test]
    fn measures_the_context_since_the_last_compaction() {
        let before = response(1, 5000, "");
        let after = response(3, 200, "");
        let compacted = boundary(r#","compactMetadata":{"preTokens":5023,"postTokens":1800}"#);
        assert_eq!(context_length(&[&before, &compacted]), 1800.0);
        assert_eq!(context_length(&[&before, &compacted, &after]), 223.0);
        assert_eq!(context_length(&[&before, &boundary("")]), 0.0);
        assert_eq!(context_length(&[&compacted, &boundary("")]), 0.0);
        for fields in [
            r#","compactMetadata":{"postTokens":"5"}"#,
            r#","compactMetadata":{"postTokens":-5}"#,
            r#","compactMetadata":[5]"#,
        ] {
            assert_eq!(context_length(&[&before, &boundary(fields)]), 0.0);
        }
        let side = boundary(r#","isSidechain":true"#);
        assert_eq!(context_length(&[&before, &side]), 5023.0);

        // Neither a repeated response nor one that was being written before
        // brings the old context back
        let id = |record: &str| record.replace(r#""message":{"#, r#""message":{"id":"a","#);
        assert_eq!(
            context_length(&[&id(&before), &compacted, &id(&after)]),
            1800.0
        );
        let unfinished = before.replace(r#""end_turn""#, "null");
        assert_eq!(context_length(&[&unfinished, &compacted]), 1800.0);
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
        assert_eq!(
            read(&path, Wanted::default()).tokens.totals,
            totals(7.0, 9.0, 11.0, 3.0)
        );
    }

    fn reverse_lines(content: &[u8]) -> Vec<Vec<u8>> {
        let mut lines = ReverseLines::new(io::Cursor::new(content)).unwrap();
        std::iter::from_fn(|| lines.next().unwrap()).collect()
    }

    #[test]
    fn reads_lines_from_the_last_to_the_first() {
        for content in ["", "a", "a\nb", "a\nb\n", "\na\n\nb", "\n", "\n\n"] {
            let mut expected: Vec<&str> = content.split('\n').collect();
            // Nothing is before the first line feed or in an empty file
            if expected[0].is_empty() {
                expected.remove(0);
            }
            expected.reverse();
            let lines = reverse_lines(content.as_bytes());
            assert_eq!(
                lines,
                expected.iter().map(|l| l.as_bytes()).collect::<Vec<_>>(),
                "{content:?}"
            );
        }
    }

    #[test]
    fn reads_long_lines_in_reverse() {
        let chunk = REVERSE_CHUNK_BYTES as usize;
        // Line feeds at, next to and far from where a chunk starts
        for length in [chunk - 1, chunk, chunk + 1, 5 * chunk + 7] {
            let long = "é".repeat(length / 2) + if length % 2 == 0 { "" } else { "x" };
            let content = format!("first\n{long}\nmiddle\n{long}");
            let expected = [&long, "middle", &long, "first"].map(|line| line.as_bytes().to_vec());
            assert_eq!(reverse_lines(content.as_bytes()), expected, "{length}");
        }
    }

    fn last_response(transcript: impl AsRef<[u8]>) -> Option<f64> {
        last_response_at(io::Cursor::new(transcript)).unwrap()
    }

    #[test]
    fn finds_the_last_response() {
        let at = |second: u32| format!(r#""timestamp":"1970-01-01T00:00:{second:02}Z""#);
        let response = |second| format!(r#"{{"type":"assistant",{}}}"#, at(second));
        assert_eq!(last_response(""), None);
        assert_eq!(last_response(response(1)), Some(1000.0));
        assert_eq!(
            last_response(format!("\u{feff}{}", response(1))),
            Some(1000.0)
        );
        assert_eq!(
            last_response(format!("{}\n{}\r\n", response(1), response(2))),
            Some(2000.0)
        );

        for other in [
            format!(r#"{{"type":"user",{}}}"#, at(9)),
            format!(r#"{{"type":"user","x":"assistant",{}}}"#, at(9)),
            format!(
                r#"{{"type":"assistant","isApiErrorMessage":true,{}}}"#,
                at(9)
            ),
            format!(
                r#"{{"type":"assistant","message":{{"model":"<synthetic>"}},{}}}"#,
                at(9)
            ),
            r#"{"type":"assistant"}"#.into(),
            r#"{"type":"assistant","timestamp":9000}"#.into(),
            r#"{"type":"assistant","timestamp":"x"}"#.into(),
            r#"["assistant"]"#.into(),
            r#"{"type":"assistant","#.into(),
        ] {
            let transcript = format!("{}\n{other}", response(1));
            assert_eq!(last_response(transcript), Some(1000.0), "{other}");
        }
        for same in [
            format!(
                r#"{{"type":"assistant","isApiErrorMessage":false,"message":null,{}}}"#,
                at(9)
            ),
            format!(
                r#"{{"type":"assistant","message":{{"model":"claude"}},{}}}"#,
                at(9)
            ),
            format!(
                r#"{{"type":"user","type":"assistant","x":"\ud83d",{}}}"#,
                at(9)
            ),
            format!(r#"{{"\u0074ype":"\u0061ssistant",{}}}"#, at(9)),
        ] {
            let transcript = format!("{}\n{same}", response(1));
            assert_eq!(last_response(transcript), Some(9000.0), "{same}");
        }
    }

    #[test]
    fn finds_no_response_in_an_unreadable_transcript() {
        let directory = TempDir::new();
        assert_eq!(last_response_at_ms(&directory), None);
        assert_eq!(last_response_at_ms(&directory.join("missing")), None);
    }

    #[test]
    fn measures_the_session_from_its_first_to_its_last_time() {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        let at = |time: &str| format!(r#"{{"timestamp":"2026-01-01T{time}Z"}}"#);
        let minutes = |lines: &[String]| {
            std::fs::write(&path, lines.join("\n")).unwrap();
            duration_ms(&path).map(|ms| ms / 60_000.0)
        };
        let (start, end) = (at("10:00:00"), at("12:05:00"));
        let untimed = r#"{"timestamp":"x"}"#.to_owned();
        let broken = "not json".to_owned();
        assert_eq!(minutes(&[start.clone(), end.clone()]), Some(125.0));
        assert_eq!(
            minutes(&[
                broken.clone(),
                untimed.clone(),
                start.clone(),
                at("23:00:00"),
                end.clone(),
                untimed.clone(),
                broken
            ]),
            Some(125.0)
        );
        assert_eq!(minutes(&[format!("\u{feff}{start}")]), Some(0.0));
        assert_eq!(minutes(&[end, start]), Some(-125.0));
        assert_eq!(minutes(&[untimed]), None);
        assert_eq!(minutes(&[]), None);
        assert_eq!(duration_ms(&directory.join("missing")), None);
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
        for path in [directory.to_path_buf(), directory.join("missing")] {
            let transcript = read(&path, Wanted::default());
            assert_eq!(transcript.tokens, TokenMetrics::default());
        }
    }
}
