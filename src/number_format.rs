//! How numeric widgets show their numbers.

use serde::{Deserialize, Deserializer, de::Error as _};

use crate::js;
use crate::settings::{Settings, WidgetItem};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NumberStyle {
    /// A fixed number of decimals
    #[default]
    Precise,
    /// Without trailing zeros
    Compact,
    /// Without decimals
    Whole,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct NumberFormat {
    #[serde(default)]
    pub style: NumberStyle,
    /// The widget's own default when `None`.
    #[serde(default, deserialize_with = "decimals")]
    pub decimals: Option<usize>,
}

/// An integer from 0 to 6, which JSON may also spell `2.0`.
fn decimals<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<usize>, D::Error> {
    let value = f64::deserialize(deserializer)?;
    if value.fract() != 0.0 || !(0.0..=6.0).contains(&value) {
        return Err(D::Error::custom("decimals must be an integer from 0 to 6"));
    }
    Ok(Some(value as usize))
}

/// Formats that apply to every widget showing a kind of number.
#[derive(Debug, Default, Deserialize)]
pub struct GlobalNumberFormat {
    pub token: Option<NumberFormat>,
    pub speed: Option<NumberFormat>,
    pub percent: Option<NumberFormat>,
    pub cost: Option<NumberFormat>,
}

impl NumberFormat {
    /// The format for a token count: the global one, else the item's.
    pub fn for_tokens(item: &WidgetItem, settings: &Settings) -> Self {
        let global = settings.number_format.token;
        global.or(item.number_format).unwrap_or_default()
    }

    /// The format for a speed: the global one, else the item's.
    pub fn for_speeds(item: &WidgetItem, settings: &Settings) -> Self {
        let global = settings.number_format.speed;
        global.or(item.number_format).unwrap_or_default()
    }

    /// The format for a percentage: the global one, else the item's.
    pub fn for_percents(item: &WidgetItem, settings: &Settings) -> Self {
        let global = settings.number_format.percent;
        global.or(item.number_format).unwrap_or_default()
    }

    /// The format for a cost: the global one, else the item's.
    pub fn for_costs(item: &WidgetItem, settings: &Settings) -> Self {
        let global = settings.number_format.cost;
        global.or(item.number_format).unwrap_or_default()
    }

    fn effective_decimals(self, baseline: usize) -> usize {
        match self.style {
            NumberStyle::Whole => 0,
            _ => self.decimals.unwrap_or(baseline),
        }
    }

    fn render(self, value: f64, baseline_decimals: usize) -> String {
        let fixed = js::to_fixed(value, self.effective_decimals(baseline_decimals));
        if self.style == NumberStyle::Compact && fixed.contains('.') {
            return fixed.trim_end_matches('0').trim_end_matches('.').to_owned();
        }
        fixed
    }
}

/// A count such as `950`, `1.5k` or `2.0M`.
pub fn format_tokens(count: f64, format: NumberFormat) -> String {
    format_tokens_by(count, format, 1)
}

/// A count such as `950`, `2k` or `2.0M`.
pub fn format_tokens_in_whole_k(count: f64, format: NumberFormat) -> String {
    format_tokens_by(count, format, 0)
}

/// `k_decimals` are the decimals of thousands unless the format says how many.
fn format_tokens_by(count: f64, format: NumberFormat, k_decimals: usize) -> String {
    // What would round up to 1000k is shown in millions
    let effective_decimals = format.effective_decimals(k_decimals);
    if count >= 1_000_000.0 - 500.0 / 10f64.powi(effective_decimals as i32) {
        format!("{}M", format.render(count / 1_000_000.0, 1))
    } else if count >= 1000.0 {
        format!("{}k", format.render(count / 1000.0, k_decimals))
    } else {
        js::number_to_string(count)
    }
}

/// A speed such as `42.5 t/s` or `1.2k t/s`.
pub fn format_speed(tokens_per_second: f64, format: NumberFormat) -> String {
    // What would round up to 1000 is shown in thousands
    let decimals = format.effective_decimals(1);
    if tokens_per_second >= 1000.0 - 0.5 / 10f64.powi(decimals as i32) {
        format!("{}k t/s", format.render(tokens_per_second / 1000.0, 1))
    } else {
        format!("{} t/s", format.render(tokens_per_second, 1))
    }
}

/// A percentage such as `84.5%`.
pub fn format_percent(percent: f64, format: NumberFormat) -> String {
    format!("{}%", format.render(percent, 1))
}

/// A percentage such as `85%`.
pub fn format_whole_percent(percent: f64, format: NumberFormat) -> String {
    format!("{}%", format.render(percent, 0))
}

/// A cost in US dollars such as `$1.20`.
pub fn format_cost(dollars: f64, format: NumberFormat) -> String {
    format!("${}", format.render(dollars, 2))
}

/// Ported from src/utils/__tests__/number-format.test.ts, without the cases for
/// the TUI and for kinds of number no ported widget shows.
#[cfg(test)]
mod tests {
    use super::*;

    fn format(json: &str) -> NumberFormat {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn renders_a_magnitude() {
        for (value, json, baseline, expected) in [
            (1.0, "{}", 1, "1.0"),
            (1.0, r#"{"style":"precise"}"#, 1, "1.0"),
            (1.0, r#"{"style":"compact"}"#, 1, "1"),
            (1.1, r#"{"style":"compact"}"#, 1, "1.1"),
            (512.0, r#"{"style":"compact"}"#, 1, "512"),
            (100.0, r#"{"style":"compact","decimals":0}"#, 1, "100"),
            (1.0, r#"{"decimals":2}"#, 1, "1.00"),
            (1.149, r#"{"style":"whole"}"#, 1, "1"),
            (12.0, "{}", 0, "12"),
            (12.0, r#"{"decimals":1}"#, 0, "12.0"),
        ] {
            assert_eq!(format(json).render(value, baseline), expected, "{json}");
        }
    }

    /// From src/utils/__tests__/speed-metrics.test.ts
    #[test]
    fn formats_speeds() {
        for (speed, json, expected) in [
            (42.54, "{}", "42.5 t/s"),
            (999.94, "{}", "999.9 t/s"),
            (999.96, "{}", "1.0k t/s"),
            (1000.0, "{}", "1.0k t/s"),
            (1250.0, "{}", "1.3k t/s"),
            (999.4, r#"{"style":"whole"}"#, "999 t/s"),
            (999.5, r#"{"style":"whole"}"#, "1k t/s"),
        ] {
            assert_eq!(format_speed(speed, format(json)), expected);
        }
    }

    #[test]
    fn formats_costs() {
        for (dollars, json, expected) in [
            (1.2, "{}", "$1.20"),
            (2.45, "{}", "$2.45"),
            (1.2, r#"{"style":"compact"}"#, "$1.2"),
            (1.0, r#"{"style":"whole"}"#, "$1"),
            (-1.2, "{}", "$-1.20"),
        ] {
            assert_eq!(format_cost(dollars, format(json)), expected);
        }
    }

    #[test]
    fn prefers_the_global_format() {
        let resolve = |global: &str, item: &str| {
            let settings = format!(
                r#"{{"version":4,"lines":[[{{"type":"tokens-input"{item}}}]],"numberFormat":{global}}}"#
            );
            let settings = Settings::parse(&settings).unwrap();
            NumberFormat::for_tokens(&settings.lines[0][0], &settings).style
        };
        let compact = r#","numberFormat":{"style":"compact"}"#;
        assert_eq!(resolve("{}", ""), NumberStyle::Precise);
        assert_eq!(resolve("{}", compact), NumberStyle::Compact);
        assert_eq!(
            resolve(r#"{"token":{"style":"whole"}}"#, compact),
            NumberStyle::Whole
        );
        assert_eq!(
            resolve(r#"{"cost":{"style":"whole"}}"#, compact),
            NumberStyle::Compact
        );
    }

    #[test]
    fn formats_tokens() {
        for (count, json, expected) in [
            (0.0, "{}", "0"),
            (999.0, "{}", "999"),
            (1000.0, "{}", "1.0k"),
            (1250.0, "{}", "1.3k"),
            (512_000.0, "{}", "512.0k"),
            (999_949.0, "{}", "999.9k"),
            (999_950.0, "{}", "1.0M"),
            (1_000_000.0, "{}", "1.0M"),
            (1_000_000.0, r#"{"style":"compact"}"#, "1M"),
            (1_147_000.0, r#"{"style":"compact"}"#, "1.1M"),
            (512_000.0, r#"{"style":"compact"}"#, "512k"),
            (2500.0, r#"{"style":"whole"}"#, "3k"),
            (999_499.0, r#"{"style":"whole"}"#, "999k"),
            (999_600.0, r#"{"style":"whole"}"#, "1M"),
            (1_000_000.0, r#"{"decimals":2}"#, "1.00M"),
        ] {
            assert_eq!(
                format_tokens(count, format(json)),
                expected,
                "{count} {json}"
            );
        }
    }

    #[test]
    fn formats_percentages() {
        for (percent, json, expected) in [
            (84.5, "{}", "84.5%"),
            (100.0, "{}", "100.0%"),
            (100.0, r#"{"style":"compact"}"#, "100%"),
            (84.5, r#"{"style":"compact"}"#, "84.5%"),
            (84.4, r#"{"style":"whole"}"#, "84%"),
            (99.9, r#"{"style":"whole"}"#, "100%"),
        ] {
            assert_eq!(format_percent(percent, format(json)), expected);
        }
    }

    #[test]
    fn accepts_whole_decimals_up_to_six() {
        assert_eq!(format(r#"{"decimals":2.0}"#).decimals, Some(2));
        for json in [
            r#"{"decimals":7}"#,
            r#"{"decimals":-1}"#,
            r#"{"decimals":1.5}"#,
            r#"{"style":"x"}"#,
        ] {
            assert!(
                serde_json::from_str::<NumberFormat>(json).is_err(),
                "{json}"
            );
        }
    }
}
