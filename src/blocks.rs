//! When the current block of five hours began, going by when transcripts used
//! tokens. It stands in for the session limit's reset time.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::cache_file;
use crate::credentials;
use crate::js;
use crate::json;
use crate::node;
use crate::system::System;
use crate::transcript;
use crate::usage::SESSION_MS as BLOCK_MS;

const HOUR_MS: f64 = 60.0 * 60.0 * 1000.0;

/// How far back to look for the start of the work, a step at a time.
const LOOKBACK_HOURS: [f64; 3] = [10.0, 20.0, 48.0];

/// How long to go by a search that found no block.
const EMPTY_MS: f64 = 60.0 * 1000.0;

/// The file the original keeps the last search's result in.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Cache {
    #[serde(skip_serializing_if = "Value::is_null")]
    start_time: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    empty_until: Value,
    config_dir: Value,
}

/// The start of the current block, in milliseconds since the Unix epoch.
pub fn current_start_ms(system: &dyn System) -> Option<f64> {
    let config_dir = credentials::config_dir(system)?;
    let name = config_dir.to_string_lossy();
    let hash = node::sha256_hex(&name, 16);
    let path = system.cache_dir()?.join(format!("block-cache-{hash}.json"));
    let now_ms = system.now_ms();

    if let Some(cache) = read_cache(&path)
        && cache.config_dir == *name
    {
        let date = |value: &Value| js::parse_date(value.as_str()?);
        if let Some(start_ms) = date(&cache.start_time)
            && (start_ms..=start_ms + BLOCK_MS).contains(&now_ms)
        {
            return Some(start_ms);
        }
        // One further ahead was written by a wrong clock
        if let Some(until_ms) = date(&cache.empty_until)
            && now_ms < until_ms
            && until_ms <= now_ms + EMPTY_MS
        {
            return None;
        }
    }

    let start_ms = find_start_ms(&config_dir, now_ms);
    let mut cache = Cache {
        config_dir: name.into(),
        ..Cache::default()
    };
    match start_ms {
        Some(ms) => cache.start_time = js::to_iso_string(ms).into(),
        None => cache.empty_until = js::to_iso_string(now_ms + EMPTY_MS).into(),
    }
    // Failing to only costs another search
    let _ = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| Ok(serde_json::to_string(&cache)?))
        .map(|cache| cache_file::replace(&path, &cache, now_ms));
    start_ms
}

fn read_cache(path: &Path) -> Option<Cache> {
    let cache = json::parse(&node::read_text(path)?).ok()?;
    serde_json::from_value(cache).ok()
}

struct Transcript {
    path: PathBuf,
    modified_ms: f64,
}

fn find_start_ms(config_dir: &Path, now_ms: f64) -> Option<f64> {
    let mut unread = Vec::new();
    find_transcripts(
        &config_dir.join("projects"),
        &mut HashSet::new(),
        &mut unread,
    );
    let mut times = Vec::new();
    let mut last_ms = None;
    for hours in LOOKBACK_HOURS {
        // Each step only reads what the ones before didn't
        let cutoff_ms = now_ms - hours * HOUR_MS;
        for transcript in unread.extract_if(.., |file| file.modified_ms >= cutoff_ms) {
            times.extend(transcript::served_at_ms(&transcript.path));
        }
        times.sort_by(f64::total_cmp);
        let Some(&latest_ms) = times.last() else {
            continue;
        };
        if now_ms - *last_ms.get_or_insert(latest_ms) > BLOCK_MS {
            return None;
        }
        let is_last_step = hours == LOOKBACK_HOURS[LOOKBACK_HOURS.len() - 1];
        let gap = times
            .windows(2)
            .rposition(|pair| pair[1] - pair[0] >= BLOCK_MS);
        let work = &times[gap.map_or(0, |index| index + 1)..];
        // A transcript from before the cutoff may still fill the gap
        let is_settled = gap.is_some() && work[0] - cutoff_ms >= BLOCK_MS;
        if is_settled || is_last_step {
            return current_block(work, now_ms);
        }
    }
    None
}

/// The start of the block that now is in. A block starts on the hour of the
/// first use after the one before ended.
fn current_block(work: &[f64], now_ms: f64) -> Option<f64> {
    let mut start_ms = f64::NEG_INFINITY;
    for &time_ms in work {
        if time_ms > start_ms + BLOCK_MS {
            start_ms = (time_ms / HOUR_MS).floor() * HOUR_MS;
            if (start_ms..=start_ms + BLOCK_MS).contains(&now_ms) {
                return Some(start_ms);
            }
        }
    }
    None
}

/// Finds what the original's glob `**/*.jsonl` does: symbolic links are
/// followed, and names that start with a dot left out.
fn find_transcripts(directory: &Path, linked: &mut HashSet<PathBuf>, found: &mut Vec<Transcript>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.as_encoded_bytes();
        let Ok(mut kind) = entry.file_type() else {
            continue;
        };
        if name.starts_with(b".") {
            continue;
        }
        let path = entry.path();
        if kind.is_symlink() {
            let Ok(target) = fs::metadata(&path) else {
                continue;
            };
            kind = target.file_type();
            // Links can lead back to where they are
            let mut is_new = || fs::canonicalize(&path).is_ok_and(|target| linked.insert(target));
            if kind.is_dir() && !is_new() {
                continue;
            }
        }
        if kind.is_dir() {
            find_transcripts(&path, linked, found);
        } else if kind.is_file()
            && name.ends_with(b".jsonl")
            && let Some(modified_ms) = node::mtime_ms(&path)
        {
            found.push(Transcript { path, modified_ms });
        }
    }
}

/// Ported from src/utils/__tests__/jsonl-blocks.test.ts and block-cache.test.ts.
#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::test_support::{FakeSystem, set_mtime};

    /// 2026-10-28T14:20:00Z
    const NOW_MS: f64 = 1_793_197_200_000.0;

    fn system() -> FakeSystem {
        let system = FakeSystem::new([]);
        system.set_now(NOW_MS);
        system
    }

    fn at(hours_ago: f64) -> String {
        js::to_iso_string(NOW_MS - hours_ago * HOUR_MS)
    }

    fn used(hours_ago: f64) -> String {
        let time = at(hours_ago);
        format!(
            r#"{{"timestamp":"{time}","message":{{"usage":{{"input_tokens":1,"output_tokens":2}}}}}}"#
        )
    }

    /// Writes a transcript last modified that many hours ago.
    fn write(system: &FakeSystem, path: &str, lines: &[String], hours_ago: f64) {
        let path = system.home_dir().unwrap().join(".claude").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, lines.join("\n")).unwrap();
        let modified_ms = NOW_MS - hours_ago * HOUR_MS;
        set_mtime(&path, Duration::from_millis(modified_ms as u64));
    }

    const SESSION: &str = "projects/a/session.jsonl";

    fn start_of(system: &FakeSystem) -> Option<String> {
        current_start_ms(system).map(js::to_iso_string)
    }

    fn start_after(lines: &[String]) -> Option<String> {
        let system = system();
        write(&system, SESSION, lines, 0.0);
        start_of(&system)
    }

    fn hour(hour: u32) -> Option<String> {
        Some(format!("2026-10-28T{hour:02}:00:00.000Z"))
    }

    #[test]
    fn starts_on_the_hour_of_the_first_use_after_a_gap() {
        assert_eq!(start_after(&[used(10.0), used(2.2), used(0.7)]), hour(12));
        assert_eq!(start_after(&[used(0.7), used(10.0), used(2.2)]), hour(12));
        assert_eq!(start_after(&[used(6.0)]), None);
        assert_eq!(start_after(&[]), None);
        assert_eq!(start_of(&system()), None);
    }

    #[test]
    fn starts_the_next_block_at_the_first_use_after_the_last_ended() {
        // From 7:00 to 12:00, whose end still belongs to it
        let lines = |next: f64| [used(6.5), used(3.0), used(7.0 / 3.0), used(next)];
        assert_eq!(start_after(&lines(1.0)), hour(13));
        // The last use is in the old block, which is over
        assert_eq!(start_after(&lines(2.5)), None);
    }

    #[test]
    fn counts_only_served_requests_with_a_time() {
        let changed = |from: &str, to: &str| used(3.0).replacen(from, to, 1);
        for line in [
            changed("{", r#"{"isApiErrorMessage":true,"#),
            changed("{", r#"{"isSidechain":true,"#),
            changed(r#""input_tokens":1,"#, ""),
            changed(r#","output_tokens":2"#, ""),
            changed("2026", "x"),
            changed(&format!("\"{}\"", at(3.0)), "1793186400000"),
            "{not json".to_owned(),
        ] {
            assert_eq!(start_after(&[line.clone(), used(0.5)]), hour(13), "{line}");
        }
        for line in [
            changed("{", r#"{"isApiErrorMessage":1,"#),
            changed("{", r#"{"isSidechain":"true","#),
            changed(r#""usage""#, r#""\u0075sage""#),
        ] {
            assert_eq!(start_after(&[line.clone(), used(0.5)]), hour(11), "{line}");
        }
    }

    /// A session left open since yesterday, whose own records have a gap.
    fn write_resumed_session(system: &FakeSystem) {
        let mut lines = vec![used(30.0)];
        lines.extend((1..=18).rev().map(|half| used(f64::from(half) / 2.0)));
        write(system, SESSION, &lines, 0.0);
    }

    #[test]
    fn looks_further_back_for_what_may_fill_a_gap() {
        for (others, expected) in [
            // Blocks from 2:00, 7:20 and 12:20
            (vec![12.0, 11.5, 11.0, 10.5], hour(12)),
            // More than 5 hours before the session went on: from 5:20 and 10:20
            (vec![27.0, 26.0], hour(10)),
        ] {
            let system = system();
            write_resumed_session(&system);
            let lines: Vec<_> = others.iter().map(|&hours| used(hours)).collect();
            let last = others[others.len() - 1];
            write(&system, "projects/b/session.jsonl", &lines, last);
            assert_eq!(start_of(&system), expected, "{others:?}");
        }
    }

    #[test]
    fn finds_transcripts_as_the_glob_does() {
        for (path, is_found) in [
            ("projects/session.jsonl", true),
            ("projects/a/b/subagents/c.jsonl", true),
            ("projects/a/.b/session.jsonl", false),
            ("projects/a/.session.jsonl", false),
            ("projects/a/session.json", false),
            ("other/session.jsonl", false),
        ] {
            let system = system();
            write(&system, path, &[used(0.5)], 0.0);
            assert_eq!(start_of(&system).is_some(), is_found, "{path}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn follows_links_once() {
        let system = system();
        write(&system, "elsewhere/session.jsonl", &[used(0.5)], 0.0);
        let root = system.home_dir().unwrap().join(".claude");
        let link = |target: &str, link: &str| {
            std::os::unix::fs::symlink(root.join(target), root.join(link)).unwrap();
        };
        fs::create_dir(root.join("projects")).unwrap();
        link("missing", "projects/broken.jsonl");
        link("projects", "projects/loop");
        assert_eq!(start_of(&system), None);
        system.set_now(NOW_MS + EMPTY_MS);
        link("elsewhere", "projects/linked");
        assert_eq!(start_of(&system), hour(13));
    }

    fn cache_path(system: &FakeSystem) -> PathBuf {
        let config_dir = system.home_dir().unwrap().join(".claude");
        let hash = node::sha256_hex(config_dir.to_str().unwrap(), 16);
        let directory = system.cache_dir().unwrap();
        directory.join(format!("block-cache-{hash}.json"))
    }

    #[test]
    fn keeps_what_a_search_found() {
        let system = system();
        let config_dir = system.home_dir().unwrap().join(".claude");
        let config_dir = config_dir.to_str().unwrap();
        let read = || fs::read_to_string(cache_path(&system)).unwrap();

        assert_eq!(start_of(&system), None);
        let expected =
            format!(r#"{{"emptyUntil":"2026-10-28T14:21:00.000Z","configDir":"{config_dir}"}}"#);
        assert_eq!(read(), expected);

        // Which stands for a minute, and a block until it ends
        write(&system, SESSION, &[used(0.5)], 0.0);
        system.set_now(NOW_MS + EMPTY_MS - 1.0);
        assert_eq!(start_of(&system), None);
        system.set_now(NOW_MS + EMPTY_MS);
        assert_eq!(start_of(&system), hour(13));
        let expected =
            format!(r#"{{"startTime":"2026-10-28T13:00:00.000Z","configDir":"{config_dir}"}}"#);
        assert_eq!(read(), expected);

        write(&system, SESSION, &[], 0.0);
        let end_ms = js::parse_date("2026-10-28T18:00:00Z").unwrap();
        system.set_now(end_ms);
        assert_eq!(start_of(&system), hour(13));
        system.set_now(end_ms + 1.0);
        assert_eq!(start_of(&system), None);
    }

    #[test]
    fn searches_again_when_the_cache_does_not_apply() {
        let start = |hours_ago: f64| format!(r#""startTime":"{}""#, at(hours_ago));
        let empty = |minutes: f64| format!(r#""emptyUntil":"{}""#, at(-minutes / 60.0));
        for (fields, is_used) in [
            (start(2.0), true),
            (start(5.0), true),
            (start(5.01), false),
            (start(-0.01), false),
            (r#""startTime":12345"#.into(), false),
            (r#""startTime":"not a date""#.into(), false),
            (empty(1.0), true),
            (empty(1.01), false),
            (empty(0.0), false),
            (format!("{},{}", start(9.0), empty(0.5)), true),
        ] {
            for (config_dir, is_same) in [(".claude", true), ("other", false)] {
                let system = system();
                write(&system, SESSION, &[used(0.5)], 0.0);
                let config_dir = system.home_dir().unwrap().join(config_dir);
                let content = format!(r#"{{{fields},"configDir":"{}"}}"#, config_dir.display());
                fs::create_dir(system.cache_dir().unwrap()).unwrap();
                fs::write(cache_path(&system), content).unwrap();
                let is_searched = start_of(&system) == hour(13);
                assert_eq!(is_searched, !(is_used && is_same), "{fields}");
            }
        }
    }
}
