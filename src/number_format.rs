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
    pub memory: Option<NumberFormat>,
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

    /// The format for a size in memory: the global one, else the item's.
    pub fn for_memory(item: &WidgetItem, settings: &Settings) -> Self {
        let global = settings.number_format.memory;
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

/// A size in memory such as `512M` or `1.5G`.
pub fn format_bytes(bytes: f64, format: NumberFormat) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    // What would round up to 1024 is shown in the next unit
    let limit = 1024.0 - 0.5 / 10f64.powi(format.effective_decimals(0) as i32);
    if bytes >= MB * limit {
        format!("{}G", format.render(bytes / GB, 1))
    } else if bytes >= KB * limit {
        format!("{}M", format.render(bytes / MB, 0))
    } else if bytes >= KB {
        format!("{}K", format.render(bytes / KB, 0))
    } else {
        format!("{}B", js::number_to_string(bytes))
    }
}

/// A cost in US dollars such as `$1.20`.
pub fn format_cost(dollars: f64, format: NumberFormat) -> String {
    format!("${}", format.render(dollars, 2))
}

/// An ISO 4217 code in upper case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Currency([u8; 3]);

impl Currency {
    /// Unless it isn't formed like one. Whether it exists doesn't matter.
    pub fn parse(code: &str) -> Option<Self> {
        let code: [u8; 3] = code.as_bytes().try_into().ok()?;
        code.iter()
            .all(u8::is_ascii_alphabetic)
            .then(|| Currency(code.map(|letter| letter.to_ascii_uppercase())))
    }

    /// What American English writes before an amount.
    fn prefix(self) -> String {
        let symbol = match &self.0 {
            b"AUD" => "A$",
            b"BRL" => "R$",
            b"CAD" => "CA$",
            b"CNY" => "CN¥",
            b"EUR" => "€",
            b"GBP" => "£",
            b"HKD" => "HK$",
            b"ILS" => "₪",
            b"INR" => "₹",
            b"JPY" => "¥",
            b"KRW" => "₩",
            b"MXN" => "MX$",
            b"NZD" => "NZ$",
            b"PHP" => "₱",
            b"TWD" => "NT$",
            b"USD" => "$",
            b"VND" => "₫",
            b"XCD" => "EC$",
            b"XXX" => "¤",
            b"XAF" => "FCFA\u{a0}",
            b"XCG" => "Cg.\u{a0}",
            b"XOF" => "F\u{202f}CFA\u{a0}",
            b"XPF" => "CFPF\u{a0}",
            code => {
                return code
                    .iter()
                    .map(|&letter| letter as char)
                    .chain(['\u{a0}'])
                    .collect();
            }
        };
        symbol.to_owned()
    }
}

/// An amount such as `€1,234.50`, as JavaScript's `toLocaleString` writes it in
/// American English. US dollars when the currency is unknown.
pub fn format_currency(amount: f64, currency: Option<Currency>, format: NumberFormat) -> String {
    let mut number = round_decimal(amount.abs(), format.effective_decimals(2));
    if format.style == NumberStyle::Compact && number.contains('.') {
        number.truncate(number.trim_end_matches('0').trim_end_matches('.').len());
    }
    let whole_len = number.find('.').unwrap_or(number.len());
    for index in (1..whole_len)
        .rev()
        .filter(|index| (whole_len - index).is_multiple_of(3))
    {
        number.insert(index, ',');
    }
    let sign = if amount.is_sign_negative() { "-" } else { "" };
    let prefix = currency.unwrap_or(Currency(*b"USD")).prefix();
    format!("{sign}{prefix}{number}")
}

/// Rounds the decimal that the number is written as, a 5 up. `toFixed` rounds
/// the binary number instead, which makes 1.005 a little less.
fn round_decimal(value: f64, decimals: usize) -> String {
    let text = value.to_string();
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let kept = &fraction[..decimals.min(fraction.len())];
    let mut digits = format!("{whole}{kept:0<decimals$}").into_bytes();
    if fraction
        .as_bytes()
        .get(decimals)
        .is_some_and(|&digit| digit >= b'5')
    {
        let nines = digits
            .iter()
            .rev()
            .take_while(|&&digit| digit == b'9')
            .count();
        let first_nine = digits.len() - nines;
        digits[first_nine..].fill(b'0');
        match first_nine.checked_sub(1) {
            Some(last) => digits[last] += 1,
            None => digits.insert(0, b'1'),
        }
    }
    let mut number: String = digits.into_iter().map(char::from).collect();
    if decimals > 0 {
        number.insert(number.len() - decimals, '.');
    }
    number
}

/// Ported from src/utils/__tests__/number-format.test.ts, without the cases for
/// the TUI and for kinds of number no ported widget shows, and from
/// src/widgets/__tests__/shared/currency.test.ts.
#[cfg(test)]
mod tests {
    use super::*;

    /// The sizes of src/widgets/__tests__/FreeMemory.test.ts.
    #[test]
    fn formats_sizes_in_memory() {
        const MB: f64 = 1024.0 * 1024.0;
        for (bytes, expected) in [
            (27.5 * 1024.0 * MB, "27.5G"),
            (512.0 * MB, "512M"),
            (1023.6 * MB, "1.0G"),
            (1023.4 * MB, "1023M"),
            (1023.6 * 1024.0, "1M"),
            (2048.0, "2K"),
            (1023.0, "1023B"),
        ] {
            assert_eq!(format_bytes(bytes, NumberFormat::default()), expected);
        }
        let compact = NumberFormat {
            style: NumberStyle::Compact,
            decimals: Some(2),
        };
        assert_eq!(format_bytes(1023.99 * MB, compact), "1023.99M");
        assert_eq!(format_bytes(1023.999 * MB, compact), "1G");
    }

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
    fn formats_currencies() {
        const COMPACT: &str = r#"{"style":"compact"}"#;
        const WHOLE: &str = r#"{"style":"whole"}"#;
        for (amount, code, json, expected) in [
            (3894.0, "USD", "{}", "$3,894.00"),
            (3894.0, "eur", "{}", "€3,894.00"),
            (5.42, "GBP", "{}", "£5.42"),
            (5.42, "CHF", "{}", "CHF\u{a0}5.42"),
            (5.42, "XOF", "{}", "F\u{202f}CFA\u{a0}5.42"),
            (3894.0, "not-a-currency", "{}", "$3,894.00"),
            (3894.0, "U$D", "{}", "$3,894.00"),
            (3894.0, "", "{}", "$3,894.00"),
            (3894.0, "EUR", COMPACT, "€3,894"),
            (3894.5, "EUR", COMPACT, "€3,894.5"),
            (100.0, "EUR", COMPACT, "€100"),
            (5.42, "GBP", WHOLE, "£5"),
            (0.5, "GBP", WHOLE, "£1"),
            (5.42, "USD", r#"{"decimals":3}"#, "$5.420"),
            // Where toFixed would round down
            (1.005, "USD", "{}", "$1.01"),
            (999.995, "USD", "{}", "$1,000.00"),
            (123_456_789.995, "USD", "{}", "$123,456,790.00"),
            (1e21, "USD", WHOLE, "$1,000,000,000,000,000,000,000"),
            (1e-7, "USD", "{}", "$0.00"),
            (-1234.5, "USD", "{}", "-$1,234.50"),
            (-0.001, "USD", "{}", "-$0.00"),
        ] {
            let currency = Currency::parse(code);
            assert_eq!(format_currency(amount, currency, format(json)), expected);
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
