//! The clock in a time zone, and how a locale writes it.

use std::env;
use std::fs;
use std::path::Path;

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The system's zone, and all zones that it knows.
const LOCAL_TIME: &str = "/etc/localtime";
const ZONES: &str = "/usr/share/zoneinfo";

/// Locales, abbreviations and zones, see scripts/record_time_zones.mjs.
const DATA: &str = include_str!("time-zones.txt");

/// How times are written in one of the locales that ccstatusline offers.
#[derive(Debug)]
pub struct Locale {
    /// Among the locales, as abbreviations are in their order.
    index: usize,
    /// Its name, the digit zero, the weekdays from Sunday on, the halves of the
    /// day, the hour of midnight among 12, what is before the hours of a zone
    /// ahead of UTC and of one behind, and the name of the offset `+00:00`.
    fields: Vec<&'static str>,
}

impl Locale {
    /// The one with that name, or en-US without one or for one that isn't a
    /// language tag. `None` for others, which this port has no data of.
    pub fn find(name: &str) -> Option<Self> {
        let name = if is_language_tag(name) { name } else { "en-US" };
        let lines = DATA.lines().take_while(|line| !line.is_empty());
        let mut locales = lines.map(|line| line.split('\t').collect::<Vec<_>>());
        let has_name = |fields: &Vec<&str>| fields[0].eq_ignore_ascii_case(name);
        let (index, fields) = locales
            .by_ref()
            .enumerate()
            .find(|(_, fields)| has_name(fields))?;
        Some(Locale { index, fields })
    }

    /// The text with the locale's digits.
    pub fn digits(&self, text: &str) -> String {
        let zero = self.fields[1].chars().next().unwrap_or('0');
        let digit = |c: char| {
            let value = c.to_digit(10)?;
            char::from_u32(u32::from(zero) + value)
        };
        text.chars().map(|c| digit(c).unwrap_or(c)).collect()
    }

    /// Counted from Sunday.
    pub fn weekday(&self, day: usize) -> &'static str {
        self.fields[2 + day]
    }

    /// The hour among 12 in the locale's digits, and the half of the day.
    pub fn half_day_hour(&self, hour: i64) -> (String, &'static str) {
        let (period, among_12) = (self.fields[9 + usize::from(hour >= 12)], hour % 12);
        let is_twelve = among_12 == 0 && self.fields[11] == "12";
        let hour = if is_twelve { 12 } else { among_12 };
        // The original takes a leading zero away, but only this one
        let hour = match self.fields[1] {
            "0" => hour.to_string(),
            _ => self.digits(&format!("{hour:02}")),
        };
        (hour, period)
    }

    /// Such as `GMT+9`.
    fn offset_name(&self, minutes: i32) -> String {
        let prefix = self.fields[if minutes < 0 { 13 } else { 12 }];
        let (hours, minutes) = (minutes.abs() / 60, minutes.abs() % 60);
        let offset = match minutes {
            0 => hours.to_string(),
            _ => format!("{hours}:{minutes:02}"),
        };
        format!("{prefix}{}", self.digits(&offset))
    }
}

/// Whether `Intl` takes it as one, as far as its parts go.
fn is_language_tag(name: &str) -> bool {
    let mut parts = name.split('-');
    let is_language = |part: &str| {
        matches!(part.len(), 2 | 3 | 5..=8) && part.bytes().all(|byte| byte.is_ascii_alphabetic())
    };
    let is_subtag = |part: &str| {
        (1..=8).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_alphanumeric())
    };
    parts.next().is_some_and(is_language) && parts.all(is_subtag)
}

#[derive(Debug, PartialEq)]
pub struct LocalTime {
    /// Read as UTC, this is the date and time in the zone.
    pub ms: f64,
    /// Such as `EDT` or `GMT+9`.
    pub zone_name: String,
}

/// The time in the zone with that name, or in the system's for `local`. `None` for
/// a name that `Intl` rejects, or without the system's data of the zone.
pub fn local_time(ms: f64, zone: &str, locale: &Locale) -> Option<LocalTime> {
    let at_offset = |minutes: i32, name: Option<&str>| LocalTime {
        ms: ms + f64::from(minutes) * 60_000.0,
        zone_name: name.map_or_else(|| locale.offset_name(minutes), |name| locale.digits(name)),
    };
    if let Some(minutes) = parse_offset(zone) {
        return Some(at_offset(
            minutes,
            (minutes == 0).then_some(locale.fields[14]),
        ));
    }
    let time = Timestamp::from_millisecond(ms as i64).ok()?;
    let offset_of = |zone: &TimeZone| zone.to_offset(time).seconds().div_euclid(60);
    if zone == "local" {
        let (zone, name) = system();
        let minutes = offset_of(&zone);
        let is_copy = || env::var_os("TZ").is_none();
        let name = match name.as_deref() {
            None if is_copy() => name_of_copy(LOCAL_TIME.as_ref(), ZONES.as_ref()),
            name => name,
        };
        // Only as the system's zone does it have the name of the offset
        let name = match name {
            Some(name) if is_gmt(name) => Some(locale.fields[14]),
            name => name
                .and_then(Entry::find)
                .and_then(|entry| entry.abbreviation(minutes, locale)),
        };
        return Some(at_offset(minutes, name));
    }
    let entry = Entry::find(zone)?;
    let minutes = offset_of(&entry.zone()?);
    Some(at_offset(minutes, entry.abbreviation(minutes, locale)))
}

/// The system's zone and its name, if it has one. Also for an old name in `TZ` that
/// the system doesn't have.
pub fn system() -> (TimeZone, Option<String>) {
    if let Ok(name) = env::var("TZ")
        && let Some(entry) = Entry::find(&name).filter(|entry| !entry.is_only_in_icu)
        && let Some(zone) = entry.zone()
    {
        return (zone, Some(name));
    }
    let zone = TimeZone::system();
    let name = zone.iana_name().map(str::to_owned);
    (zone, name)
}

/// Whether there is a zone with that name, among those that `Intl` takes.
pub fn exists(name: &str) -> bool {
    Entry::find(name).is_some_and(|entry| entry.zone().is_some())
}

fn is_gmt(name: &str) -> bool {
    let name = name.strip_prefix("Etc/").unwrap_or(name);
    matches!(name, "GMT" | "GMT0" | "GMT+0" | "GMT-0" | "Greenwich")
}

/// The zone whose data the file has. A container can have it as a file instead of
/// a link, which would name the zone.
fn name_of_copy(file: &Path, zones: &Path) -> Option<&'static str> {
    let data = fs::read(file).ok()?;
    let names = DATA.rsplit("\n\n").next()?.lines();
    let mut names = names.filter_map(|line| line.split([' ', '=', '~']).next());
    names.find(|name| {
        let zone = zones.join(name);
        let has_size = fs::metadata(&zone).is_ok_and(|zone| zone.len() == data.len() as u64);
        has_size && fs::read(zone).is_ok_and(|zone| zone == data)
    })
}

struct Entry {
    /// The one that the system knows.
    name: &'static str,
    is_only_in_icu: bool,
    /// The number of the abbreviation at an offset, as `540:3`.
    abbreviations: &'static str,
}

impl Entry {
    fn find(name: &str) -> Option<Self> {
        let zones = DATA.rsplit("\n\n").next()?;
        zones.lines().find_map(|line| {
            let (names, abbreviations) = line.split_once(' ').unwrap_or((line, ""));
            let (known, target) = names.split_once(['=', '~']).unwrap_or((names, names));
            known.eq_ignore_ascii_case(name).then_some(Entry {
                name: target,
                is_only_in_icu: names.contains('~'),
                abbreviations,
            })
        })
    }

    fn zone(&self) -> Option<TimeZone> {
        TimeZone::get(self.name).ok()
    }

    fn abbreviation(&self, minutes: i32, locale: &Locale) -> Option<&'static str> {
        let mut entries = self.abbreviations.split(' ');
        let number: usize = entries.find_map(|entry| {
            let (offset, number) = entry.split_once(':')?;
            (offset.parse() == Ok(minutes)).then(|| number.parse().ok())?
        })?;
        let abbreviations = DATA.split("\n\n").nth(1)?.lines().nth(number)?;
        let abbreviation = abbreviations.split('|').nth(locale.index)?;
        (!abbreviation.is_empty()).then_some(abbreviation)
    }
}

/// `+09:00`, `+0900` or `+09` in minutes.
fn parse_offset(zone: &str) -> Option<i32> {
    let (sign, digits) = match zone.split_at_checked(1)? {
        ("+", digits) => (1, digits),
        ("-", digits) => (-1, digits),
        _ => return None,
    };
    let (hours, minutes) = match digits.len() {
        2 => (digits, "00"),
        4 => digits.split_at_checked(2)?,
        5 => digits.split_once(':')?,
        _ => return None,
    };
    let number = |digits: &str, end: i32| {
        let is_number = digits.len() == 2 && digits.bytes().all(|byte| byte.is_ascii_digit());
        let number: i32 = digits.parse().ok()?;
        (is_number && number < end).then_some(number)
    };
    Some(sign * (number(hours, 24)? * 60 + number(minutes, 60)?))
}

/// More zones are compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn follows_the_clock_of_a_zone() {
        let locale = Locale::find("en-US").unwrap();
        // Noon on January 1st and July 1st of 2026
        let [winter, summer] = [1_767_268_800_000.0, 1_782_907_200_000.0];
        for (zone, ms, hours, name) in [
            ("Asia/Tokyo", winter, 9.0, "GMT+9"),
            ("asia/tokyo", winter, 9.0, "GMT+9"),
            ("America/New_York", winter, -5.0, "EST"),
            ("America/New_York", summer, -4.0, "EDT"),
            ("US/Eastern", summer, -4.0, "EDT"),
            ("Asia/Kolkata", summer, 5.5, "GMT+5:30"),
            ("America/St_Johns", winter, -3.5, "GMT-3:30"),
            ("Europe/Dublin", winter, 0.0, "GMT"),
            ("Europe/Dublin", summer, 1.0, "GMT+1"),
            ("utc", summer, 0.0, "UTC"),
            ("Europe/Lisbon", winter, 0.0, "GMT+0"),
            ("CST6CDT", summer, -5.0, "GMT-5"),
            // Only ICU knows it
            ("PST", summer, -7.0, "PDT"),
            ("+0930", summer, 9.5, "GMT+9:30"),
            ("-03", summer, -3.0, "GMT-3"),
            ("-00:00", summer, 0.0, "GMT"),
        ] {
            let expected = LocalTime {
                ms: ms + hours * 3_600_000.0,
                zone_name: name.into(),
            };
            assert_eq!(local_time(ms, zone, &locale), Some(expected), "{zone}");
        }
        for zone in [
            "Not/A_Real_Zone",
            "Factory",
            "",
            " UTC",
            "+9:00",
            "+24:00",
            "+09:60",
            "+é9",
            "posix/Asia/Tokyo",
        ] {
            assert_eq!(local_time(winter, zone, &locale), None, "{zone}");
        }
    }

    #[test]
    fn finds_the_zone_that_a_file_is_a_copy_of() {
        let directory = TempDir::new();
        for (name, data) in [("Asia/Seoul", "abc"), ("Asia/Tokyo", "abd"), ("UTC", "u")] {
            let path = directory.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        let file = directory.join("localtime");
        assert_eq!(name_of_copy(&file, &directory), None);
        for (data, expected) in [("abd", Some("Asia/Tokyo")), ("abe", None), ("", None)] {
            fs::write(&file, data).unwrap();
            assert_eq!(name_of_copy(&file, &directory), expected, "{data}");
        }
    }

    #[test]
    fn tells_the_names_of_gmt() {
        for name in ["GMT", "Etc/GMT", "GMT0", "Etc/GMT-0", "Greenwich"] {
            assert!(is_gmt(name), "{name}");
        }
        for name in ["UTC", "Etc/UTC", "Etc/GMT+1", "Africa/Abidjan"] {
            assert!(!is_gmt(name), "{name}");
        }
    }

    #[test]
    fn names_zones_as_a_locale_does() {
        const SUMMER: f64 = 1_782_907_200_000.0;
        for (locale, zone, expected) in [
            ("ja-JP", "Asia/Tokyo", "JST"),
            ("JA-jp", "America/New_York", "GMT-4"),
            ("de-DE", "Europe/Berlin", "MESZ"),
            ("fr-FR", "America/St_Johns", "UTC−2:30"),
            ("fr-CA", "+00:00", "UTC+0"),
            ("ar-SA", "+00:00", "غرينتش+٠"),
            ("ar-SA", "Asia/Kolkata", "غرينتش+٥:٣٠"),
            // No language tag, so the default
            ("de_DE", "Europe/Berlin", "GMT+2"),
            ("", "America/New_York", "EDT"),
        ] {
            let time = local_time(SUMMER, zone, &Locale::find(locale).unwrap());
            assert_eq!(time.unwrap().zone_name, expected, "{locale} {zone}");
        }
        for name in ["th-TH", "ja", "xx-XX"] {
            assert!(Locale::find(name).is_none(), "{name}");
        }
    }

    #[test]
    fn splits_the_day_as_a_locale_does() {
        for (locale, hour, expected) in [
            ("en-US", 0, ("12", "AM")),
            ("en-US", 12, ("12", "PM")),
            ("ja-JP", 0, ("0", "午前")),
            ("ja-JP", 12, ("0", "午後")),
            ("sv-SE", 19, ("7", "EM")),
            ("ar-SA", 9, ("٠٩", "ص")),
        ] {
            let (hour, period) = Locale::find(locale).unwrap().half_day_hour(hour);
            assert_eq!((hour.as_str(), period), expected, "{locale}");
        }
    }

    #[test]
    fn tells_language_tags() {
        for name in ["ja", "zh-Hant-TW", "de-DE-u-nu-latn"] {
            assert!(is_language_tag(name), "{name}");
        }
        for name in ["", "de_DE", "e", "engl", "en-", "en-US ", "日本"] {
            assert!(!is_language_tag(name), "{name}");
        }
    }
}
