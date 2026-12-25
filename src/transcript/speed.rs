//! How long the session's responses took, for the speed of its tokens.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Record, parse_usage};
use crate::js;
use crate::json::is_truthy;

/// From a user record to the response to it, in milliseconds since the Unix
/// epoch.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Interval {
    start: f64,
    end: f64,
}

/// A response, which can be written as several records.
#[derive(Debug, Clone, Default)]
struct Response {
    input: f64,
    output: f64,
    /// When its last record was written.
    at_ms: Option<f64>,
    intervals: Vec<Interval>,
}

/// The responses of a session and its subagents.
#[derive(Debug, Default)]
pub struct SpeedLog {
    responses: Vec<Response>,
    latest_ms: Option<f64>,
}

/// Tokens and the time in which they were read and written.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SpeedMetrics {
    pub input: f64,
    pub output: f64,
    pub duration_ms: f64,
}

impl SpeedLog {
    pub(super) fn append(&mut self, mut other: SpeedLog) {
        self.responses.append(&mut other.responses);
        self.latest_ms = later(self.latest_ms, other.latest_ms);
    }

    pub fn of_session(&self) -> SpeedMetrics {
        measure(&self.responses)
    }

    /// For the last seconds of the log.
    pub fn of_last(&self, seconds: u32) -> SpeedMetrics {
        let Some(end) = self.latest_ms else {
            return SpeedMetrics::default();
        };
        let window = Interval {
            start: end - f64::from(seconds) * 1000.0,
            end,
        };
        let responses: Vec<_> = self
            .responses
            .iter()
            .filter(|response| {
                response
                    .at_ms
                    .is_some_and(|at| (window.start..=window.end).contains(&at))
            })
            .map(|response| clip(response, window))
            .collect();
        measure(&responses)
    }
}

fn later(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

fn measure(responses: &[Response]) -> SpeedMetrics {
    let intervals = responses.iter().flat_map(|response| &response.intervals);
    SpeedMetrics {
        input: responses.iter().map(|response| response.input).sum(),
        output: responses.iter().map(|response| response.output).sum(),
        duration_ms: duration(&merge(intervals.copied().collect())),
    }
}

/// The part of a response inside the window, with the share of its tokens that
/// matches the share of its time.
fn clip(response: &Response, window: Interval) -> Response {
    let whole = merge(response.intervals.clone());
    let inside: Vec<_> = whole
        .iter()
        .map(|interval| Interval {
            start: interval.start.max(window.start),
            end: interval.end.min(window.end),
        })
        .filter(|interval| interval.end > interval.start)
        .collect();
    let whole_ms = duration(&whole);
    let share = |tokens: f64| match whole_ms {
        0.0 => tokens,
        _ => tokens * duration(&inside) / whole_ms,
    };
    Response {
        input: share(response.input),
        output: share(response.output),
        at_ms: response.at_ms,
        intervals: inside,
    }
}

/// Joins intervals that overlap or touch.
fn merge(mut intervals: Vec<Interval>) -> Vec<Interval> {
    intervals.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut merged: Vec<Interval> = Vec::new();
    for interval in intervals {
        match merged.last_mut() {
            Some(last) if interval.start <= last.end => last.end = last.end.max(interval.end),
            _ => merged.push(interval),
        }
    }
    merged
}

fn duration(intervals: &[Interval]) -> f64 {
    intervals.iter().map(|i| i.end - i.start).sum()
}

/// Gathers the log of one transcript.
#[derive(Default)]
pub(super) struct Collector {
    log: SpeedLog,
    skips_sidechains: bool,
    last_user_ms: Option<f64>,
    /// Indexes of responses by their id.
    by_id: HashMap<String, usize>,
    last: Option<usize>,
    /// Whether the last response's latest interval is of its latest records.
    is_interval_open: bool,
}

impl Collector {
    pub(super) fn of_session() -> Self {
        Collector {
            skips_sidechains: true,
            ..Default::default()
        }
    }

    /// A subagent's whole transcript is a sidechain.
    pub(super) fn of_subagent() -> Self {
        Collector::default()
    }

    pub(super) fn add(&mut self, record: &Record) {
        if record.is_api_error() || (self.skips_sidechains && record.is_on_sidechain()) {
            return;
        }
        let at_ms = record.at_ms();
        self.log.latest_ms = later(self.log.latest_ms, at_ms);

        let kind = record.r#type.as_ref().and_then(Value::as_str);
        if kind == Some("user") && at_ms.is_some() {
            self.last_user_ms = at_ms;
            return;
        }
        let usage = record.message.usage.as_ref();
        let Some(usage) = usage.filter(|usage| kind == Some("assistant") && is_truthy(usage))
        else {
            return;
        };
        let tokens = parse_usage(usage);
        let interval = match (self.last_user_ms, at_ms) {
            (Some(start), Some(end)) if end > start => Some(Interval { start, end }),
            _ => None,
        };
        let id = match &record.message.id {
            Some(Value::String(id)) if !id.is_empty() => Some(id),
            _ => None,
        };

        let Some(&index) = id.and_then(|id| self.by_id.get(id)) else {
            let index = self.log.responses.len();
            self.log.responses.push(Response {
                input: tokens.input,
                output: tokens.output,
                at_ms,
                intervals: interval.into_iter().collect(),
            });
            if let Some(id) = id {
                self.by_id.insert(id.clone(), index);
            }
            self.last = Some(index);
            self.is_interval_open = interval.is_some();
            return;
        };

        // Another record of a response: its largest output and last time count
        if self.last != Some(index) {
            self.is_interval_open = false;
        }
        self.last = Some(index);
        let response = &mut self.log.responses[index];
        response.input = tokens.input;
        response.output = response.output.max(tokens.output);
        response.at_ms = at_ms.or(response.at_ms);
        if let Some(interval) = interval {
            match response.intervals.last_mut() {
                Some(last) if self.is_interval_open => {
                    last.start = last.start.min(interval.start);
                    last.end = last.end.max(interval.end);
                }
                // The time since its earlier records was spent on another
                _ => response.intervals.push(interval),
            }
            self.is_interval_open = true;
        }
    }

    pub(super) fn finish(self) -> SpeedLog {
        self.log
    }
}

/// Finds the subagents a record names, at any depth.
pub(super) fn collect_agent_ids(value: &Value, ids: &mut HashSet<String>) {
    match value {
        Value::Array(items) => items.iter().for_each(|item| collect_agent_ids(item, ids)),
        Value::Object(fields) => {
            for (key, value) in fields {
                match value {
                    Value::String(id) if key == "agentId" && !js::trim(id).is_empty() => {
                        ids.insert(id.clone());
                    }
                    value => collect_agent_ids(value, ids),
                }
            }
        }
        _ => {}
    }
}

/// The transcripts of those subagents, in either place Claude Code keeps them.
pub(super) fn subagent_transcripts(transcript: &Path, ids: &HashSet<String>) -> Vec<PathBuf> {
    if ids.is_empty() {
        return Vec::new();
    }
    let directory = transcript.parent().unwrap_or(transcript);
    let session = directory.join(transcript.file_stem().unwrap_or_default());
    [directory, &session]
        .iter()
        .flat_map(|directory| {
            let entries = std::fs::read_dir(directory.join("subagents"));
            let mut paths: Vec<_> = entries
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| {
                    let name = entry.file_name();
                    name.to_str()
                        .and_then(|name| name.strip_prefix("agent-")?.strip_suffix(".jsonl"))
                        .is_some_and(|id| ids.contains(id))
                        && entry.file_type().is_ok_and(|kind| kind.is_file())
                })
                .map(|entry| entry.path())
                .collect();
            paths.sort();
            paths
        })
        .collect()
}

/// The speed cases of src/utils/__tests__/jsonl-metrics.test.ts.
#[cfg(test)]
mod tests {
    use super::super::{Wanted, read};
    use super::*;
    use crate::test_support::TempDir;

    fn metrics(input: f64, output: f64, duration_ms: f64) -> SpeedMetrics {
        SpeedMetrics {
            input,
            output,
            duration_ms,
        }
    }

    fn time(second: u32) -> String {
        format!("2026-01-01T10:{:02}:{:02}.000Z", second / 60, second % 60)
    }

    fn user(second: u32) -> String {
        format!(r#"{{"timestamp":"{}","type":"user"}}"#, time(second))
    }

    /// A response's record, without an id if that is empty.
    fn assistant(second: u32, id: &str, input: u32, output: u32) -> String {
        let id = match id {
            "" => String::new(),
            id => format!(r#""id":"{id}","#),
        };
        format!(
            r#"{{"timestamp":"{}","type":"assistant","message":{{{id}"usage":{{"input_tokens":{input},"output_tokens":{output}}}}}}}"#,
            time(second)
        )
    }

    fn agent(id: &str) -> String {
        format!(r#"{{"type":"progress","data":[{{"agentId":"{id}"}}]}}"#)
    }

    fn read_log(path: &Path) -> SpeedLog {
        let wanted = Wanted {
            speed: true,
            speed_windows: true,
        };
        read(path, wanted).speed.unwrap()
    }

    fn log(records: &[String]) -> SpeedLog {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        std::fs::write(&path, records.join("\n")).unwrap();
        read_log(&path)
    }

    #[test]
    fn counts_a_response_split_over_records_once() {
        let records = [
            user(0),
            assistant(3, "a", 100, 60),
            assistant(4, "a", 100, 60),
            user(5),
            assistant(9, "b", 150, 0),
            assistant(10, "b", 150, 90),
            assistant(11, "b", 150, 80),
        ];
        let log = log(&records);
        assert_eq!(log.of_session(), metrics(250.0, 150.0, 10_000.0));
        // Of the 6 seconds of the second response, 5 are inside
        assert_eq!(log.of_last(5), metrics(125.0, 75.0, 5000.0));
    }

    #[test]
    fn leaves_out_the_time_between_records_of_a_response() {
        for (middle, last_output, output) in [("b", 20, 110), ("b", 120, 150), ("", 20, 110)] {
            let log = log(&[
                user(0),
                assistant(2, "a", 100, 50),
                assistant(3, "a", 100, 80),
                user(4),
                assistant(5, middle, 200, 30),
                assistant(5, "a", 100, 20).replace(&time(5), ""),
                user(6),
                assistant(7, "a", 100, last_output),
            ]);
            let output = f64::from(output);
            assert_eq!(log.of_session(), metrics(300.0, output, 5000.0));
            let expected = metrics(225.0, (output - 30.0) / 4.0 + 30.0, 2000.0);
            assert_eq!(log.of_last(3), expected);
        }
    }

    #[test]
    fn measures_only_the_window() {
        let recent = log(&[
            user(0),
            assistant(10, "", 100, 50),
            user(60),
            assistant(70, "", 200, 100),
            user(120),
            assistant(130, "", 300, 150),
        ]);
        assert_eq!(recent.of_last(70), metrics(500.0, 250.0, 20_000.0));

        let straddling = log(&[user(0), assistant(80, "", 80, 4000), user(85)]);
        assert_eq!(straddling.of_session(), metrics(80.0, 4000.0, 80_000.0));
        assert_eq!(straddling.of_last(10), metrics(5.0, 250.0, 5000.0));
        assert_eq!(straddling.of_last(40), metrics(35.0, 1750.0, 35_000.0));
        // It ended before this one
        assert_eq!(straddling.of_last(4), SpeedMetrics::default());
    }

    #[test]
    fn ignores_sidechains_and_api_errors() {
        let with = |record: String, field: &str| record.replacen('{', &format!("{{{field},"), 1);
        let log = log(&[
            user(0),
            with(assistant(1, "", 999, 999), r#""isSidechain":true"#),
            with(assistant(2, "", 500, 500), r#""isApiErrorMessage":true"#),
            with(user(2), r#""isSidechain":true"#),
            assistant(3, "", 100, 50),
        ]);
        assert_eq!(log.of_session(), metrics(100.0, 50.0, 3000.0));
    }

    #[test]
    fn counts_responses_without_a_time() {
        let untimed = assistant(0, "", 7, 9).replace(&time(0), "");
        assert_eq!(
            log(std::slice::from_ref(&untimed)).of_session(),
            metrics(7.0, 9.0, 0.0)
        );
        assert_eq!(log(&[untimed]).of_last(60), SpeedMetrics::default());
        // No user record came before it
        let log = log(&[assistant(5, "", 7, 9)]);
        assert_eq!(log.of_last(60), metrics(7.0, 9.0, 0.0));
    }

    #[test]
    fn adds_the_subagents_the_transcript_names() {
        let directory = TempDir::new();
        let transcript = directory.join("session.jsonl");
        let main = [
            user(0),
            assistant(10, "shared", 50, 100),
            agent("a"),
            agent("b"),
            agent("directory"),
            agent("missing"),
        ];
        std::fs::write(&transcript, main.join("\n")).unwrap();
        let alone = metrics(50.0, 100.0, 10_000.0);
        assert_eq!(read_log(&transcript).of_session(), alone);
        // Neither is this a directory
        std::fs::write(directory.join("subagents"), "").unwrap();
        assert_eq!(read_log(&transcript).of_session(), alone);
        std::fs::remove_file(directory.join("subagents")).unwrap();

        let side = |record: String| record.replacen('{', r#"{"isSidechain":true,"#, 1);
        let write = |path: &str, records: [String; 2]| {
            let path = directory.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text = format!("not json\n{}", records.map(side).join("\n"));
            std::fs::write(path, text).unwrap();
        };
        let a = [user(5), assistant(15, "shared", 150, 300)];
        write("subagents/agent-a.jsonl", a);
        let b = [user(20), assistant(25, "shared", 25, 50)];
        write("session/subagents/agent-b.jsonl", b);
        let other = [user(5), assistant(99, "", 500, 900)];
        write("subagents/agent-unrelated.jsonl", other.clone());
        write("subagents/agent-directory.jsonl/x", other);

        let log = read_log(&transcript);
        assert_eq!(log.of_session(), metrics(225.0, 450.0, 20_000.0));
        assert_eq!(log.of_last(4), metrics(20.0, 40.0, 4000.0));
    }

    #[test]
    fn finds_agent_ids_at_any_depth() {
        let value = serde_json::json!([{
            "agentId": "a",
            "x": { "agentId": " ", "y": [{ "agentId": { "agentId": "b" } }, { "agentId": 1 }] },
            "agentIds": ["c"],
        }]);
        let mut ids = HashSet::new();
        collect_agent_ids(&value, &mut ids);
        assert_eq!(ids, HashSet::from(["a".to_owned(), "b".to_owned()]));
    }

    #[test]
    fn has_nothing_for_an_unreadable_transcript() {
        let directory = TempDir::new();
        for path in [directory.to_path_buf(), directory.join("missing")] {
            assert_eq!(read_log(&path).of_session(), SpeedMetrics::default());
        }
    }
}
