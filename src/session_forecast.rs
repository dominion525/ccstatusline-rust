//! Where the usage of the session's five hours is heading at the recent pace,
//! going by the percents that earlier renders saw.

use std::cell::LazyCell;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::credentials;
use crate::json;
use crate::node;
use crate::system::System;
use crate::usage::SESSION_MS;

const MINUTE_MS: f64 = 60.0 * 1000.0;

/// The pace is that of this much recent time.
const LOOKBACK_MS: f64 = 30.0 * MINUTE_MS;
/// Less says too little about the pace.
const MIN_SPAN_MS: f64 = 10.0 * MINUTE_MS;
/// A reading further ahead was made under a wrong clock.
const FUTURE_TOLERANCE_MS: f64 = MINUTE_MS;

/// How far apart the status and the API may put the end of one window.
const SAME_WINDOW_MS: f64 = MINUTE_MS;
/// How often to note that a percent is still the same.
const REWRITE_MS: f64 = MINUTE_MS;
/// A temporary file this old was left behind.
const ORPHAN_AGE_MS: f64 = MINUTE_MS;
/// So was a lock this old, as one is held for moments.
const STALE_LOCK_MS: f64 = 10.0 * 1000.0;

const VERSION: u64 = 1;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Forecast {
    /// The used share it starts from. Another session's can be ahead of this
    /// session's.
    pub current_percent: f64,
    /// The used share when the window ends.
    pub projected_percent: f64,
    /// Until the limit is reached, if that comes before the window ends.
    pub limit_in_ms: Option<f64>,
}

/// One percent, from when it was first seen to when it was last.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Reading {
    first_ms: f64,
    last_ms: f64,
    percent: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct Window {
    resets_at_ms: f64,
    readings: Vec<Reading>,
}

/// The windows by config directory and login.
type Profiles = BTreeMap<String, Vec<Window>>;

/// Records the session's percent for later renders, and forecasts from the
/// earlier ones. `seen_at_ms` finds out when the percent was seen, which can
/// take reading a transcript.
pub fn record_and_forecast(
    system: &dyn System,
    login: Option<&str>,
    used_percent: f64,
    resets_at_ms: f64,
    seen_at_ms: impl FnOnce() -> Option<f64>,
) -> Option<Forecast> {
    let config_dir = credentials::config_dir(system)?;
    let mut profile = config_dir.to_string_lossy().into_owned();
    if let Some(login) = login {
        profile = format!("{profile}#{login}");
    }
    let now_ms = system.now_ms();
    let percent = used_percent.clamp(0.0, 100.0);
    let seen_at_ms = LazyCell::new(|| seen_at_ms().map(|ms| ms.min(now_ms)));
    let history = History {
        path: system.cache_dir()?.join("session-usage-history.json"),
        now_ms,
    };
    let readings = history.record(&profile, resets_at_ms, percent, || *seen_at_ms);
    forecast(&readings, now_ms, resets_at_ms, percent)
}

fn forecast(
    readings: &[Reading],
    now_ms: f64,
    resets_at_ms: f64,
    percent: f64,
) -> Option<Forecast> {
    let readings = readings
        .iter()
        .filter(|reading| reading.first_ms <= now_ms + FUTURE_TOLERANCE_MS);
    // Usage only grows within a window, so an earlier percent that is higher is
    // from another session, and this session's is out of date
    let percent = readings
        .clone()
        .map(|reading| reading.percent)
        .fold(percent, f64::max);
    let left_ms = resets_at_ms - now_ms;
    let window_start_ms = resets_at_ms - SESSION_MS;
    let start_ms = (now_ms - LOOKBACK_MS).max(window_start_ms);
    let span_ms = now_ms - start_ms;
    if left_ms <= 0.0 || percent >= 100.0 || span_ms < MIN_SPAN_MS {
        return None;
    }

    // When which percent is known
    let mut points = vec![(window_start_ms, 0.0)];
    points.extend(
        readings
            .flat_map(|reading| {
                [reading.first_ms, reading.last_ms.min(now_ms)].map(|ms| (ms, reading.percent))
            })
            .filter(|&(ms, _)| ms >= window_start_ms),
    );
    points.push((now_ms, percent));
    points.sort_by(|(a, _), (b, _)| a.total_cmp(b));

    let rise = percent - percent_at(&points, start_ms);
    if rise <= 0.0 {
        return None;
    }
    // In this order for the same rounding as the original
    let projected_percent = percent + rise * left_ms / span_ms;
    let limit_in_ms = (100.0 - percent) * span_ms / rise;
    Some(Forecast {
        current_percent: percent,
        projected_percent: projected_percent.min(100.0),
        limit_in_ms: (limit_in_ms < left_ms).then_some(limit_in_ms),
    })
}

/// The percent at a time, on the straight line between the points around it.
fn percent_at(points: &[(f64, f64)], ms: f64) -> f64 {
    let after = points.partition_point(|&(point_ms, _)| point_ms <= ms);
    let Some(&(before_ms, before)) = after.checked_sub(1).and_then(|index| points.get(index))
    else {
        return points.last().map_or(0.0, |&(_, percent)| percent);
    };
    match points.get(after) {
        Some(&(after_ms, after)) => {
            before + (after - before) * (ms - before_ms) / (after_ms - before_ms)
        }
        None => before,
    }
}

/// The file the original keeps the readings of all sessions in.
struct History {
    path: PathBuf,
    now_ms: f64,
}

impl History {
    /// Adds the percent and returns the readings of its window. While another
    /// render writes the file, a later render has to add it.
    fn record(
        &self,
        profile: &str,
        resets_at_ms: f64,
        percent: f64,
        seen_at_ms: impl Fn() -> Option<f64>,
    ) -> Vec<Reading> {
        let add = || self.add(self.read(), profile, resets_at_ms, percent, &seen_at_ms);
        let (_, readings, has_changed) = add();
        if !has_changed || !self.lock() {
            return readings;
        }
        // Another render may have written it meanwhile
        let (profiles, readings, has_changed) = add();
        if has_changed {
            // Failing to only costs a reading
            let _ = self.write(&profiles);
            self.remove_orphans();
        }
        let _ = fs::remove_file(self.with_suffix(".lock"));
        readings
    }

    fn add(
        &self,
        mut profiles: Profiles,
        profile: &str,
        resets_at_ms: f64,
        percent: f64,
        seen_at_ms: impl Fn() -> Option<f64>,
    ) -> (Profiles, Vec<Reading>, bool) {
        profiles.retain(|_, windows| {
            self.prune(windows);
            !windows.is_empty()
        });
        let windows = profiles.entry(profile.to_owned()).or_default();
        let index = windows
            .iter()
            .position(|window| (window.resets_at_ms - resets_at_ms).abs() <= SAME_WINDOW_MS)
            .unwrap_or_else(|| {
                windows.push(Window {
                    resets_at_ms,
                    readings: Vec::new(),
                });
                windows.len() - 1
            });
        let readings = &mut windows[index].readings;

        let has_changed = match readings.last_mut() {
            // Another session's, from before the last reading
            Some(last) if percent < last.percent => false,
            Some(last) if percent == last.percent => {
                let is_due = |ms: f64| ms - last.last_ms >= REWRITE_MS;
                let seen_ms = is_due(self.now_ms)
                    .then(&seen_at_ms)
                    .flatten()
                    .filter(|&ms| is_due(ms));
                if let Some(ms) = seen_ms {
                    last.last_ms = ms;
                }
                seen_ms.is_some()
            }
            last => {
                let last_ms = last.map_or(f64::NEG_INFINITY, |last| last.last_ms);
                let seen_ms = seen_at_ms().unwrap_or(self.now_ms).max(last_ms);
                readings.push(Reading {
                    first_ms: seen_ms,
                    last_ms: seen_ms,
                    percent,
                });
                true
            }
        };
        let readings = readings.clone();
        (profiles, readings, has_changed)
    }

    /// Keeps the windows that go on, and of each the readings since the last one
    /// before the lookback.
    fn prune(&self, windows: &mut Vec<Window>) {
        windows.retain(|window| window.resets_at_ms > self.now_ms);
        for Window { readings, .. } in windows {
            readings.retain(|reading| reading.first_ms <= self.now_ms + FUTURE_TOLERANCE_MS);
            let first = readings
                .iter()
                .rposition(|reading| reading.first_ms <= self.now_ms - LOOKBACK_MS);
            readings.drain(..first.unwrap_or(0));
        }
    }

    /// What can be read of it.
    fn read(&self) -> Profiles {
        let parse = || {
            let mut history = json::parse(&node::read_text(&self.path)?).ok()?;
            if history.get("version")?.as_f64()? != VERSION as f64 {
                return None;
            }
            let Value::Object(profiles) = history.get_mut("profiles")?.take() else {
                return None;
            };
            let profiles = profiles.into_iter().filter_map(|(profile, windows)| {
                let windows = windows.as_array()?.iter().filter_map(parse_window);
                Some((profile, windows.collect()))
            });
            Some(profiles.collect())
        };
        parse().unwrap_or_default()
    }

    fn write(&self, profiles: &Profiles) -> io::Result<()> {
        let profiles: BTreeMap<_, Vec<_>> = profiles
            .iter()
            .map(|(profile, windows)| (profile, windows.iter().map(window_to_json).collect()))
            .collect();
        let history = json!({ "version": VERSION, "profiles": profiles });
        let temporary = self.with_suffix(&format!(".{}.tmp", std::process::id()));
        let written = fs::write(&temporary, history.to_string())
            .and_then(|()| fs::rename(&temporary, &self.path));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written
    }

    /// Unless another render holds the lock.
    fn lock(&self) -> bool {
        let path = self.with_suffix(".lock");
        let create = || fs::File::create_new(&path).is_ok();
        if let Some(directory) = self.path.parent() {
            let _ = fs::create_dir_all(directory);
        }
        if create() {
            return true;
        }
        let is_stale =
            node::mtime_ms(&path).is_some_and(|ms| (self.now_ms - ms).abs() >= STALE_LOCK_MS);
        is_stale && fs::remove_file(&path).is_ok() && create()
    }

    /// Removes the temporary files of renders that ended before they could.
    fn remove_orphans(&self) {
        let entries = self.path.parent().map(fs::read_dir);
        for entry in entries.into_iter().flatten().flatten().flatten() {
            let name = entry.file_name();
            let process = (name.to_str())
                .and_then(|name| name.strip_prefix(self.path.file_name()?.to_str()?))
                .and_then(|name| name.strip_prefix('.')?.strip_suffix(".tmp"));
            let is_temporary = process
                .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()));
            let path = entry.path();
            if is_temporary
                && node::mtime_ms(&path).is_some_and(|ms| self.now_ms - ms >= ORPHAN_AGE_MS)
            {
                let _ = fs::remove_file(path);
            }
        }
    }

    fn with_suffix(&self, suffix: &str) -> PathBuf {
        let mut path = self.path.as_os_str().to_owned();
        path.push(suffix);
        Path::new(&path).to_owned()
    }
}

/// The window, if all of it is well-formed.
fn parse_window(window: &Value) -> Option<Window> {
    let readings = window.get("readings")?.as_array()?.iter().map(|reading| {
        let [first_ms, last_ms, percent] = reading.as_array()?.as_slice() else {
            return None;
        };
        Some(Reading {
            first_ms: first_ms.as_f64()?,
            last_ms: last_ms.as_f64()?,
            percent: percent.as_f64()?,
        })
    });
    Some(Window {
        resets_at_ms: window.get("resetAt")?.as_f64()?,
        readings: readings.collect::<Option<_>>()?,
    })
}

fn window_to_json(window: &Window) -> Value {
    let readings: Vec<_> = window
        .readings
        .iter()
        .map(|reading| [reading.first_ms, reading.last_ms, reading.percent].map(number))
        .collect();
    json!({ "resetAt": number(window.resets_at_ms), "readings": readings })
}

/// Written as JavaScript would, without the `.0` of a whole number.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 {
        Value::from(value as i64)
    } else {
        Value::from(value)
    }
}

/// Ported from src/utils/__tests__/session-forecast.test.ts,
/// session-usage-history.test.ts and session-forecast-prefetch.test.ts.
#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::time::Duration;

    use super::*;
    use crate::test_support::{FakeSystem, TempDir, set_mtime};

    /// A time of the day that the window lasts from 10:00 to 15:00 in.
    const fn at(hour: u32, minute: u32) -> f64 {
        1_793_145_600_000.0 + (hour * 60 + minute) as f64 * MINUTE_MS
    }

    const NOW: f64 = at(13, 17);
    const RESET: f64 = at(15, 0);

    fn readings(readings: &[(f64, f64, f64)]) -> Vec<Reading> {
        let reading = |&(first_ms, last_ms, percent)| Reading {
            first_ms,
            last_ms,
            percent,
        };
        readings.iter().map(reading).collect()
    }

    #[test]
    fn forecasts_from_the_recent_pace() {
        const CLIMB: [(f64, f64, f64); 2] = [
            (at(12, 20), at(12, 52), 30.0),
            (at(12, 53), at(13, 17), 42.0),
        ];
        const HOUR: f64 = 60.0 * MINUTE_MS;
        for (seen, percent, now, reset, expected) in [
            (&CLIMB[..], 42.0, NOW, RESET, (42.0, 83.2, None)),
            // Behind what another session saw
            (&CLIMB, 35.0, NOW, RESET, (42.0, 83.2, None)),
            // A change over a gap is spread over it
            (
                &[
                    (at(11, 40), at(12, 10), 30.0),
                    (at(13, 10), at(13, 17), 42.0),
                ],
                42.0,
                NOW,
                RESET,
                (42.0, 42.0 + (42.0 - 37.4) * 103.0 / 30.0, None),
            ),
            (
                &[
                    (at(12, 20), at(12, 52), 45.0),
                    (at(12, 53), at(13, 17), 61.0),
                ],
                61.0,
                NOW,
                RESET,
                (61.0, 100.0, Some(4_387_500.0)),
            ),
            // Reached with the reset
            (
                &[(at(12, 20), at(12, 52), 25.0)],
                40.0,
                NOW,
                at(15, 17),
                (40.0, 100.0, None),
            ),
            // The window began with nothing used
            (
                &[],
                42.0,
                NOW,
                RESET,
                (42.0, 42.0 + 42.0 * 103.0 / 197.0, None),
            ),
            (
                &[(at(10, 5), at(10, 20), 10.0)],
                10.0,
                at(10, 20),
                RESET,
                (10.0, 100.0, Some(3.0 * HOUR)),
            ),
            (
                &[],
                5.0,
                at(10, 10),
                RESET,
                (5.0, 100.0, Some(190.0 * MINUTE_MS)),
            ),
            // One from a wrong clock, and one still seen
            (
                &[CLIMB[0], CLIMB[1], (at(13, 30), at(13, 31), 99.0)],
                42.0,
                NOW,
                RESET,
                (42.0, 83.2, None),
            ),
            (
                &[(at(12, 20), at(13, 40), 30.0)],
                42.0,
                NOW,
                RESET,
                (42.0, 83.2, None),
            ),
        ] {
            let found = forecast(&readings(seen), now, reset, percent).unwrap();
            let (current, projected, limit_in_ms) = expected;
            assert_eq!(found.current_percent, current);
            assert!(
                (found.projected_percent - projected).abs() < 1e-6,
                "{found:?}"
            );
            assert_eq!(found.limit_in_ms, limit_in_ms);
        }
    }

    #[test]
    fn has_no_forecast_without_a_rise_or_enough_time() {
        let before = at(12, 20);
        for (seen, percent, now, reset) in [
            (&[(before, at(13, 17), 42.0)][..], 42.0, NOW, RESET),
            (&[(before, at(12, 52), 50.0)], 42.0, NOW, RESET),
            (&[(before, at(12, 52), 90.0)], 100.0, NOW, RESET),
            (&[(before, at(12, 52), 30.0)], 42.0, NOW, NOW),
            (&[(before, at(12, 52), 30.0)], 42.0, NOW, at(13, 0)),
            (&[], 5.0, at(10, 10) - 1000.0, RESET),
        ] {
            assert_eq!(forecast(&readings(seen), now, reset, percent), None);
        }
    }

    /// A history file in a directory of its own.
    struct Fixture {
        directory: TempDir,
        history: History,
    }

    impl Fixture {
        fn new(content: &str) -> Self {
            let directory = TempDir::new();
            let path = directory.join("history.json");
            if !content.is_empty() {
                fs::write(&path, content).unwrap();
            }
            let history = History { path, now_ms: NOW };
            Fixture { directory, history }
        }

        /// With one window that was read so.
        fn with(seen: &[(f64, f64, f64)]) -> Self {
            let window = Window {
                resets_at_ms: RESET,
                readings: readings(seen),
            };
            let fixture = Self::new("");
            let profiles = Profiles::from([("/p".to_owned(), vec![window])]);
            fixture.history.write(&profiles).unwrap();
            fixture
        }

        fn record(&self, percent: f64, seen_at_ms: Option<f64>) -> Vec<Reading> {
            self.history.record("/p", RESET, percent, || seen_at_ms)
        }

        fn files(&self) -> Vec<String> {
            let entries = fs::read_dir(&*self.directory).unwrap();
            let mut names: Vec<_> = entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn leave(&self, name: &str, modified_ms: f64) {
            let path = self.directory.join(name);
            fs::write(&path, "").unwrap();
            set_mtime(&path, Duration::from_millis(modified_ms as u64));
        }
    }

    #[test]
    fn adds_to_the_readings() {
        let ago = |minutes: f64| NOW - minutes * MINUTE_MS;
        let now = Some(NOW);
        for (before, percent, seen_at_ms, after) in [
            (&[][..], 42.0, now, &[(NOW, NOW, 42.0)][..]),
            (
                &[(ago(5.0), ago(2.0), 40.0)],
                42.0,
                now,
                &[(ago(5.0), ago(2.0), 40.0), (NOW, NOW, 42.0)],
            ),
            // Seen again, and too soon to note
            (
                &[(ago(5.0), ago(1.0), 42.0)],
                42.0,
                now,
                &[(ago(5.0), NOW, 42.0)],
            ),
            (
                &[(ago(5.0), ago(0.5), 42.0)],
                42.0,
                now,
                &[(ago(5.0), ago(0.5), 42.0)],
            ),
            // Seen before now, but not before the last one
            (
                &[(ago(50.0), ago(45.0), 20.0)],
                20.0,
                Some(ago(40.0)),
                &[(ago(50.0), ago(40.0), 20.0)],
            ),
            (
                &[(ago(50.0), ago(45.0), 20.0)],
                25.0,
                Some(ago(3.0)),
                &[(ago(50.0), ago(45.0), 20.0), (ago(3.0), ago(3.0), 25.0)],
            ),
            (
                &[(ago(50.0), ago(2.0), 20.0)],
                25.0,
                Some(ago(3.0)),
                &[(ago(50.0), ago(2.0), 20.0), (ago(2.0), ago(2.0), 25.0)],
            ),
            // Without a time
            (
                &[(ago(50.0), ago(45.0), 20.0)],
                25.0,
                None,
                &[(ago(50.0), ago(45.0), 20.0), (NOW, NOW, 25.0)],
            ),
            (
                &[(ago(50.0), ago(45.0), 20.0)],
                20.0,
                None,
                &[(ago(50.0), ago(45.0), 20.0)],
            ),
            // From an idle session
            (
                &[(ago(5.0), ago(2.0), 42.0)],
                30.0,
                now,
                &[(ago(5.0), ago(2.0), 42.0)],
            ),
            // Only what a forecast can use
            (
                &[
                    (ago(50.0), ago(45.0), 10.0),
                    (ago(40.0), ago(35.0), 20.0),
                    (ago(20.0), ago(10.0), 30.0),
                    (ago(-5.0), ago(-6.0), 50.0),
                ],
                42.0,
                now,
                &[
                    (ago(40.0), ago(35.0), 20.0),
                    (ago(20.0), ago(10.0), 30.0),
                    (NOW, NOW, 42.0),
                ],
            ),
        ] {
            let fixture = Fixture::with(before);
            assert_eq!(fixture.record(percent, seen_at_ms), readings(after));
            assert_eq!(fixture.history.read()["/p"][0].readings, readings(after));
            assert_eq!(fixture.files(), ["history.json"]);
        }
    }

    #[test]
    fn writes_the_file_as_the_original_does() {
        let fixture = Fixture::new("");
        fixture.record(42.5, Some(NOW - 0.25));
        let content = fs::read_to_string(&fixture.history.path).unwrap();
        let expected = format!(
            r#"{{"profiles":{{"/p":[{{"readings":[[{0}.75,{0}.75,42.5]],"resetAt":{RESET}}}]}},"version":1}}"#,
            NOW - 1.0
        );
        assert_eq!(content, expected);
    }

    #[test]
    fn keeps_windows_and_profiles_apart() {
        let fixture = Fixture::with(&[(at(13, 0), at(13, 10), 80.0)]);
        // The API's time has fractions of a second
        let same = |ms| fixture.history.record("/p", RESET + ms, 81.0, || Some(NOW));
        assert_eq!(same(123.0).len(), 2);
        // Another login's
        assert_eq!(same(10.0 * MINUTE_MS).len(), 1);
        let other = fixture.history.record("/other", RESET, 5.0, || Some(NOW));
        assert_eq!(other, readings(&[(NOW, NOW, 5.0)]));
        let profiles = fixture.history.read();
        assert_eq!((profiles["/p"].len(), profiles["/other"].len()), (2, 1));
    }

    #[test]
    fn drops_ended_windows_and_what_it_cannot_read() {
        for content in [
            "not json".to_owned(),
            "[]".to_owned(),
            r#"{"version":2,"profiles":{"/p":[]}}"#.to_owned(),
            format!(
                r#"{{"version":1,"profiles":{{"/p":[{{"resetAt":"soon","readings":[]}},{{"resetAt":{RESET},"readings":[[1,2]]}}],"/q":5}}}}"#
            ),
            format!(
                r#"{{"version":1,"profiles":{{"/p":[{{"resetAt":{NOW},"readings":[[1,2,90]]}}],"/old":[{{"resetAt":1,"readings":[]}}]}}}}"#
            ),
        ] {
            let fixture = Fixture::new(&content);
            assert_eq!(fixture.record(42.0, None), readings(&[(NOW, NOW, 42.0)]));
            let profiles = fixture.history.read();
            assert_eq!(profiles.len(), 1);
            assert_eq!(profiles["/p"].len(), 1);
        }
    }

    #[test]
    fn leaves_the_file_to_the_render_that_holds_the_lock() {
        for (modified_ms, is_written) in [
            (NOW - 1000.0, false),
            (NOW - 11_000.0, true),
            (NOW + 11_000.0, true),
        ] {
            let fixture = Fixture::new("");
            fixture.leave("history.json.lock", modified_ms);
            assert_eq!(fixture.record(42.0, None).len(), 1);
            let expected = if is_written {
                "history.json"
            } else {
                "history.json.lock"
            };
            assert_eq!(fixture.files(), [expected]);
        }
    }

    #[test]
    fn removes_what_other_renders_left() {
        let fixture = Fixture::new("");
        let old = NOW - 2.0 * MINUTE_MS;
        fixture.leave("history.json.4242.tmp", old);
        fixture.leave("history.json.4343.tmp", NOW - 30_000.0);
        fixture.leave("history.json.bak.tmp", old);
        fixture.leave("history.json.tmp", old);
        fixture.leave("daily.json.4444.tmp", old);
        fixture.record(42.0, None);
        assert_eq!(
            fixture.files(),
            [
                "daily.json.4444.tmp",
                "history.json",
                "history.json.4343.tmp",
                "history.json.bak.tmp",
                "history.json.tmp"
            ]
        );
    }

    #[test]
    fn asks_when_a_percent_was_seen_only_if_it_matters() {
        let fixture = Fixture::with(&[(at(13, 0), NOW - 30_000.0, 42.0)]);
        let asked = Cell::new(false);
        let seen_at_ms = || {
            asked.set(true);
            None
        };
        fixture.history.record("/p", RESET, 42.0, seen_at_ms);
        assert!(!asked.get());
    }

    #[test]
    fn keeps_each_login_apart() {
        let system = FakeSystem::new([]);
        system.set_now(NOW);
        for login in [Some("a"), Some("b"), None] {
            let found = record_and_forecast(&system, login, 104.0, RESET, || None);
            assert_eq!(found, None);
        }
        let path = system.cache_dir().unwrap();
        let path = path.join("session-usage-history.json");
        let profiles = History { path, now_ms: NOW }.read();
        let directory = credentials::config_dir(&system).unwrap();
        let directory = directory.to_str().unwrap();
        let expected = ["", "#a", "#b"].map(|login| format!("{directory}{login}"));
        assert!(profiles.keys().eq(&expected));
        assert_eq!(profiles[directory][0].readings[0].percent, 100.0);
    }
}
