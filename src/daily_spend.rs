//! How much of the extra usage was spent today, in UTC as the API's months are.
//!
//! The API only says what was spent this month. What that was when the day began
//! is taken from what earlier renders saw: the last of yesterday, nothing on the
//! first of a month, or else the first of today.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::{Value, json};

use crate::cache_file;
use crate::js;
use crate::json;
use crate::node;
use crate::system::System;
use crate::usage_account::{self, Account};
use crate::usage_cache::Login;

const DAY_MS: f64 = 24.0 * 60.0 * 60.0 * 1000.0;

/// A time further ahead is from a wrong clock.
const CLOCK_TOLERANCE_MS: f64 = 60.0 * 1000.0;

const VERSION: u64 = 1;

/// What was seen of the month's spending, in cents.
#[derive(Debug, Clone, PartialEq)]
struct Record {
    day: String,
    /// When the day began.
    baseline: f64,
    last_day: String,
    last_used: f64,
    /// When the API said so.
    last_ms: f64,
}

/// By account, or by login while its account is unknown.
type Spend = BTreeMap<String, Record>;

/// Records what the API said was spent this month, and returns what was spent
/// today, unless what it said is from an earlier day.
pub fn observe(
    system: &dyn System,
    login: &Login,
    used_cents: f64,
    fetched_at_ms: f64,
) -> Option<f64> {
    let path = system.cache_dir()?.join("daily.json");
    // Without the account, the record is found again only until the next tokens
    let account = usage_account::look_up(system, login).unwrap_or_else(|| Account {
        key: login.hash.clone(),
        logins: Vec::new(),
    });

    let observe = || {
        let mut spend = read(&path);
        // After reading, so that nothing another render wrote is ahead of it
        let now_ms = system.now_ms();
        let has_adopted = adopt(&mut spend, &account, now_ms);
        let before = spend.remove(&account.key);
        let trusted = before
            .clone()
            .filter(|record| record.last_ms <= now_ms + CLOCK_TOLERANCE_MS);
        let record = if fetched_at_ms > now_ms + CLOCK_TOLERANCE_MS {
            trusted
        } else {
            Some(advance(trusted, used_cents, fetched_at_ms))
        };
        let has_changed = has_adopted || record != before;
        if let Some(record) = &record {
            spend.insert(account.key.clone(), record.clone());
        }
        (spend, record, has_changed)
    };
    if let Some(directory) = path.parent() {
        let _ = fs::create_dir_all(directory);
    }
    let updated = cache_file::update(&path, system.now_ms(), || {
        let (spend, record, has_changed) = observe();
        if has_changed {
            write(&path, spend, system.now_ms());
        }
        record
    });
    // While another render writes the file, a later render has to add this
    let record = updated.unwrap_or_else(|| observe().1)?;
    (record.day == day(system.now_ms())).then(|| (record.last_used - record.baseline).max(0.0))
}

fn day(ms: f64) -> String {
    let mut day = js::to_iso_string(ms);
    day.truncate(10);
    day
}

fn advance(record: Option<Record>, used: f64, fetched_at_ms: f64) -> Record {
    let today = day(fetched_at_ms);
    let baseline = match &record {
        // Another render already wrote what was said later
        Some(record) if fetched_at_ms < record.last_ms => return record.clone(),
        // Less was spent than before after a refund
        Some(record) if record.day == today => record.baseline.min(used),
        Some(record)
            if record.last_day == day(fetched_at_ms - DAY_MS)
                && record.last_day.get(..7) == today.get(..7) =>
        {
            record.last_used.min(used)
        }
        _ if today.ends_with("-01") => 0.0,
        _ => used,
    };
    Record {
        day: today.clone(),
        baseline,
        last_day: today,
        last_used: used,
        last_ms: fetched_at_ms,
    }
}

/// Moves the records of the account's logins into its own. Returns whether there
/// were any.
fn adopt(spend: &mut Spend, account: &Account, now_ms: f64) -> bool {
    let logins = account.logins.iter().filter(|&login| *login != account.key);
    let moved: Vec<_> = logins.filter_map(|login| spend.remove(login)).collect();
    if moved.is_empty() {
        return false;
    }
    let mut records: Vec<_> = (spend.remove(&account.key).into_iter())
        .chain(moved)
        .filter(|record| record.last_ms <= now_ms + CLOCK_TOLERANCE_MS)
        .collect();
    records.sort_by(|a, b| a.last_ms.total_cmp(&b.last_ms));
    let merged = records.into_iter().reduce(|merged, record| {
        let mut next = advance(Some(merged), record.last_used, record.last_ms);
        if next.day == record.day {
            next.baseline = next.baseline.min(record.baseline);
        }
        next
    });
    if let Some(merged) = merged {
        spend.insert(account.key.clone(), merged);
    }
    true
}

/// What can be read of the file.
fn read(path: &Path) -> Spend {
    let parse = || {
        let mut state = json::parse(&node::read_text(path)?).ok()?;
        if state.get("version")?.as_f64()? != VERSION as f64 {
            return None;
        }
        let Value::Object(spend) = state.get_mut("spend")?.take() else {
            return None;
        };
        let records = spend
            .into_iter()
            .filter_map(|(key, record)| Some((key, parse_record(&record)?)));
        Some(records.collect())
    };
    parse().unwrap_or_default()
}

fn parse_record(record: &Value) -> Option<Record> {
    let text = |key| Some(record.get(key)?.as_str()?.to_owned());
    let number = |key| record.get(key)?.as_f64();
    Some(Record {
        day: text("day")?,
        baseline: number("baselineUsed")?,
        last_day: text("lastSeenDay")?,
        last_used: number("lastSeenUsed")?,
        last_ms: number("lastSeenAt")?,
    })
}

fn write(path: &Path, spend: Spend, now_ms: f64) {
    // No day needs more than the one before
    let yesterday = day(now_ms - DAY_MS);
    let spend: BTreeMap<_, _> = spend
        .into_iter()
        .filter(|(_, record)| record.last_day >= yesterday)
        .map(|(key, record)| {
            let record = json!({
                "day": record.day,
                "baselineUsed": json::number(record.baseline),
                "lastSeenDay": record.last_day,
                "lastSeenUsed": json::number(record.last_used),
                "lastSeenAt": json::number(record.last_ms),
            });
            (key, record)
        })
        .collect();
    let state = json!({ "version": VERSION, "spend": spend });
    cache_file::replace(path, &state.to_string(), now_ms);
}

/// Ported from src/utils/__tests__/daily-spend.test.ts and daily-state.test.ts.
#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use super::*;
    use crate::test_support::{FakeSystem, set_mtime};

    fn ms(time: &str) -> f64 {
        js::parse_date(time).unwrap()
    }

    fn now() -> f64 {
        ms("2026-10-05T15:00:00Z")
    }

    fn seen(day: &str, baseline: f64, last_used: f64, last_ms: f64) -> Record {
        Record {
            day: day.to_owned(),
            baseline,
            last_day: day.to_owned(),
            last_used,
            last_ms,
        }
    }

    /// Seen at noon of that day in October.
    fn noon(day: u32, baseline: f64, last_used: f64) -> Record {
        let day = format!("2026-10-{day:02}");
        seen(&day, baseline, last_used, ms(&format!("{day}T12:00:00Z")))
    }

    struct Fixture {
        system: FakeSystem,
        login: Login,
    }

    impl Fixture {
        /// Logged in to `work`, with these records.
        fn new(records: &[(&str, Record)]) -> Self {
            let system = FakeSystem::new([]);
            system.set_now(now());
            let fixture = Fixture {
                system,
                login: Login {
                    hash: "work".to_owned(),
                    access_token: "access".to_owned(),
                },
            };
            fs::create_dir_all(fixture.system.cache_dir().unwrap()).unwrap();
            fixture.name_account("work", &["work"]);
            if !records.is_empty() {
                let records = records.iter().cloned();
                let spend = records.map(|(key, record)| (key.to_owned(), record));
                write(&fixture.path("daily.json"), spend.collect(), 0.0);
            }
            fixture
        }

        fn path(&self, name: &str) -> PathBuf {
            self.system.cache_dir().unwrap().join(name)
        }

        fn name_account(&self, key: &str, logins: &[&str]) {
            let entries: Vec<_> = logins
                .iter()
                .map(|login| json!({ "tokenHash": login, "accountKey": key }))
                .collect();
            let content = Value::from(entries).to_string();
            fs::write(self.path("usage-account.json"), content).unwrap();
        }

        fn observe(&self, used: f64, fetched_at_ms: f64) -> Option<f64> {
            observe(&self.system, &self.login, used, fetched_at_ms)
        }

        fn observe_at(&self, time: &str, used: f64) -> Option<f64> {
            self.system.set_now(ms(time));
            self.observe(used, ms(time))
        }

        fn records(&self) -> Vec<(String, Record)> {
            read(&self.path("daily.json")).into_iter().collect()
        }
    }

    #[test]
    fn takes_what_was_spent_when_the_day_began_from_the_records() {
        let november = ms("2026-11-01T00:05:00Z");
        for (before, used, fetched_at_ms, baseline) in [
            (None, 12345.0, now(), 12345.0),
            (Some(noon(4, 5000.0, 9000.0)), 12345.0, now(), 9000.0),
            // A day with nothing seen
            (Some(noon(2, 5000.0, 8000.0)), 12345.0, now(), 12345.0),
            // Months start with nothing spent
            (Some(noon(31, 95000.0, 99000.0)), 150.0, november, 0.0),
            (None, 150.0, november, 0.0),
            (Some(noon(5, 12345.0, 12345.0)), 12800.0, now(), 12345.0),
            // A refund
            (Some(noon(5, 12345.0, 12345.0)), 9000.0, now(), 9000.0),
            (Some(noon(4, 5000.0, 9000.0)), 8000.0, now(), 8000.0),
        ] {
            let day = day(fetched_at_ms);
            let expected = seen(&day, baseline, used, fetched_at_ms);
            assert_eq!(advance(before, used, fetched_at_ms), expected);
        }
        let stored = seen("2026-10-05", 12345.0, 12800.0, now());
        for earlier in [now() - 180_000.0, ms("2026-10-04T23:58:00Z")] {
            assert_eq!(advance(Some(stored.clone()), 12500.0, earlier), stored);
        }
    }

    #[test]
    fn keeps_a_record_for_each_account() {
        let personal = noon(5, 300.0, 300.0);
        let old = noon(3, 1.0, 2.0);
        let fixture = Fixture::new(&[
            ("old", old),
            ("personal", personal.clone()),
            ("work", noon(4, 5000.0, 9000.0)),
        ]);
        assert_eq!(fixture.observe(12345.0, now()), Some(3345.0));
        let work = seen("2026-10-05", 9000.0, 12345.0, now());
        let expected = [("personal".into(), personal), ("work".into(), work)];
        assert_eq!(fixture.records(), expected);
    }

    #[test]
    fn moves_the_records_of_logins_to_their_account() {
        let hour = |hour: f64| now() + hour * 3_600_000.0;
        let today = |baseline, used, ms| seen("2026-10-05", baseline, used, ms);
        for (records, used, spent, baseline) in [
            (
                vec![("a", today(10000.0, 11500.0, hour(-2.0)))],
                13500.0,
                3500.0,
                10000.0,
            ),
            (
                vec![("a", noon(4, 5000.0, 9000.0))],
                12345.0,
                3345.0,
                9000.0,
            ),
            // One of a login whose account wasn't known at first
            (
                vec![
                    ("account", today(10000.0, 11500.0, hour(-2.0))),
                    ("work", today(13500.0, 13500.0, hour(-1.0))),
                ],
                14500.0,
                4500.0,
                10000.0,
            ),
            // From a wrong clock
            (
                vec![
                    ("account", today(10000.0, 11500.0, hour(-2.0))),
                    ("work", today(12000.0, 12000.0, hour(1.0))),
                ],
                13500.0,
                3500.0,
                10000.0,
            ),
        ] {
            let fixture = Fixture::new(&records);
            fixture.name_account("account", &["work", "a"]);
            assert_eq!(fixture.observe(used, now()), Some(spent));
            let expected = today(baseline, used, now());
            assert_eq!(fixture.records(), [("account".into(), expected)]);
        }
    }

    #[test]
    fn goes_by_the_login_while_the_account_is_unknown() {
        let fixture = Fixture::new(&[("work", noon(5, 100.0, 200.0))]);
        fs::remove_file(fixture.path("usage-account.json")).unwrap();
        fixture.system.fail_request();
        assert_eq!(fixture.observe(350.0, now()), Some(250.0));
        assert_eq!(fixture.records()[0].0, "work");
    }

    #[test]
    fn writes_only_what_changed() {
        let fixture = Fixture::new(&[("work", seen("2026-10-05", 9000.0, 12345.0, now()))]);
        let path = fixture.path("daily.json");
        set_mtime(&path, Duration::from_secs(1));
        assert_eq!(fixture.observe(12345.0, now()), Some(3345.0));
        assert_eq!(node::mtime_ms(&path), Some(1000.0));
    }

    #[test]
    fn leaves_the_file_to_the_render_that_holds_the_lock() {
        let before = noon(4, 5000.0, 9000.0);
        let fixture = Fixture::new(&[("work", before.clone())]);
        let lock = fixture.path("daily.json.lock");
        fs::write(&lock, "").unwrap();
        set_mtime(&lock, Duration::from_millis(now() as u64));
        assert_eq!(fixture.observe(12345.0, now()), Some(3345.0));
        assert_eq!(fixture.records(), [("work".into(), before)]);
    }

    #[test]
    fn counts_what_was_said_yesterday_as_yesterdays() {
        let last = ms("2026-10-04T23:50:00Z");
        let fixture = Fixture::new(&[("work", seen("2026-10-04", 5000.0, 11000.0, last))]);
        fixture.system.set_now(ms("2026-10-05T00:01:00Z"));
        let fetched_at_ms = ms("2026-10-04T23:58:00Z");
        assert_eq!(fixture.observe(12000.0, fetched_at_ms), None);
        let expected = seen("2026-10-04", 5000.0, 12000.0, fetched_at_ms);
        assert_eq!(fixture.records(), [("work".into(), expected)]);

        let last = ms("2026-10-31T23:58:00Z");
        let fixture = Fixture::new(&[("work", seen("2026-10-31", 95000.0, 99000.0, last))]);
        fixture.system.set_now(ms("2026-11-01T00:01:00Z"));
        assert_eq!(fixture.observe(99000.0, last), None);
        let spent = fixture.observe_at("2026-11-01T00:01:00Z", 150.0);
        assert_eq!(spent, Some(150.0));
    }

    #[test]
    fn starts_afresh_after_the_clock_ran_ahead() {
        let fixture = Fixture::new(&[]);
        for (time, used, spent) in [
            ("2026-10-07T09:00:00Z", 1000.0, 0.0),
            ("2026-10-08T09:00:00Z", 1500.0, 500.0),
            ("2026-10-07T12:05:00Z", 2500.0, 0.0),
            ("2026-10-07T20:00:00Z", 4000.0, 1500.0),
            ("2026-10-08T13:00:00Z", 5000.0, 1000.0),
        ] {
            assert_eq!(fixture.observe_at(time, used), Some(spent), "{time}");
        }
    }

    #[test]
    fn records_nothing_said_later_than_now() {
        let fixture = Fixture::new(&[]);
        let ahead = "2026-10-08T09:00:00Z";
        fixture.observe_at("2026-10-07T09:00:00Z", 1000.0);
        fixture.observe_at(ahead, 1500.0);
        for time in ["2026-10-07T12:05:00Z", "2026-10-07T20:00:00Z"] {
            fixture.system.set_now(ms(time));
            assert_eq!(fixture.observe(1500.0, ms(ahead)), None);
            assert!(fixture.records().is_empty());
        }
        let spent = fixture.observe_at("2026-10-08T09:05:00Z", 4500.0);
        assert_eq!(spent, Some(0.0));

        // Unless it is only by seconds
        let stored = seen("2026-10-05", 9000.0, 12800.0, now() + 5000.0);
        let fixture = Fixture::new(&[("work", stored.clone())]);
        assert_eq!(fixture.observe(12700.0, now()), Some(3800.0));
        assert_eq!(fixture.records(), [("work".into(), stored)]);
    }

    #[test]
    fn reads_what_is_well_formed() {
        let good =
            r#"{"day":"d","baselineUsed":1,"lastSeenDay":"d","lastSeenUsed":2.5,"lastSeenAt":3}"#;
        let fixture = Fixture::new(&[]);
        for (content, expected) in [
            ("{not json".to_owned(), 0),
            (format!(r#"{{"version":2,"spend":{{"a":{good}}}}}"#), 0),
            (r#"{"version":1,"spend":null}"#.to_owned(), 0),
            (
                format!(
                    r#"{{"version":1,"spend":{{"a":{good},"b":{{"day":"d","baselineUsed":"x"}}}}}}"#
                ),
                1,
            ),
        ] {
            fs::write(fixture.path("daily.json"), &content).unwrap();
            assert_eq!(fixture.records().len(), expected, "{content}");
        }
    }
}
