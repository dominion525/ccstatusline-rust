//! The clock in a time zone, and what the zone is called there.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The names of zones and their abbreviations, see scripts/record_time_zones.mjs.
const ZONES: &str = include_str!("time-zones.txt");

#[derive(Debug, PartialEq)]
pub struct LocalTime {
    /// Read as UTC, this is the date and time in the zone.
    pub ms: f64,
    /// Such as `EDT` or `GMT+9`.
    pub zone_name: String,
}

/// The time in the zone with that name, or in the system's for `local`. `None` for
/// a name that `Intl` rejects, or without the system's data of the zone.
pub fn local_time(ms: f64, zone: &str) -> Option<LocalTime> {
    let at_offset = |minutes: i32, abbreviation: Option<&str>| LocalTime {
        ms: ms + f64::from(minutes) * 60_000.0,
        zone_name: abbreviation.map_or_else(|| offset_name(minutes), str::to_owned),
    };
    if let Some(minutes) = parse_offset(zone) {
        return Some(at_offset(minutes, (minutes == 0).then_some("GMT")));
    }
    let time = Timestamp::from_millisecond(ms as i64).ok()?;
    let offset_of = |zone: &TimeZone| zone.to_offset(time).seconds().div_euclid(60);
    if zone == "local" {
        let zone = TimeZone::system();
        let minutes = offset_of(&zone);
        let entry = zone.iana_name().and_then(Entry::find);
        return Some(at_offset(
            minutes,
            entry.and_then(|entry| entry.abbreviation(minutes)),
        ));
    }
    let entry = Entry::find(zone)?;
    let minutes = offset_of(&TimeZone::get(entry.name).ok()?);
    Some(at_offset(minutes, entry.abbreviation(minutes)))
}

struct Entry {
    /// The one that the system knows.
    name: &'static str,
    /// The number of the abbreviation at an offset, as `540:3`.
    abbreviations: &'static str,
}

impl Entry {
    fn find(name: &str) -> Option<Self> {
        let (_, zones) = ZONES.split_once("\n\n")?;
        zones.lines().find_map(|line| {
            let (names, abbreviations) = line.split_once(' ').unwrap_or((line, ""));
            let (known, target) = names.split_once('=').unwrap_or((names, names));
            known.eq_ignore_ascii_case(name).then_some(Entry {
                name: target,
                abbreviations,
            })
        })
    }

    fn abbreviation(&self, minutes: i32) -> Option<&'static str> {
        let mut entries = self.abbreviations.split(' ');
        let number: usize = entries.find_map(|entry| {
            let (offset, number) = entry.split_once(':')?;
            (offset.parse() == Ok(minutes)).then(|| number.parse().ok())?
        })?;
        ZONES.lines().nth(number + 1)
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

fn offset_name(minutes: i32) -> String {
    let sign = if minutes < 0 { '-' } else { '+' };
    match (minutes.abs() / 60, minutes.abs() % 60) {
        (hours, 0) => format!("GMT{sign}{hours}"),
        (hours, minutes) => format!("GMT{sign}{hours}:{minutes:02}"),
    }
}

/// More zones are compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_the_clock_of_a_zone() {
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
            assert_eq!(local_time(ms, zone), Some(expected), "{zone}");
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
            assert_eq!(local_time(winter, zone), None, "{zone}");
        }
    }
}
