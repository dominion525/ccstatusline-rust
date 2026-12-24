//! How much of the model's context window the session fills.

use crate::claude_settings;
use crate::context::Context;
use crate::js;
use crate::status::Model;

const DEFAULT_SIZE: f64 = 200_000.0;
const MIN_OVERRIDE: f64 = 1000.0;

/// How much of the window is taken to fill before a compaction, as Claude Code
/// doesn't tell.
const ESTIMATED_SHARE: f64 = 0.8;

/// The tokens in the context: from the status, else from the transcript.
pub fn used_tokens(context: &Context) -> Option<f64> {
    let window = context.status.context_window.as_ref();
    window
        .and_then(|window| window.used_tokens())
        .or_else(|| Some(context.token_metrics()?.context_length))
}

/// The percentage of the window that the context fills, up to 100.
pub fn used_percent(context: &Context) -> Option<f64> {
    let window = context.status.context_window.as_ref();
    // The percentage in the status is of the window that an override replaces
    if override_size(context).is_none()
        && let Some(percent) = window.and_then(|window| window.used_percent())
    {
        return Some(percent);
    }
    Some((used_tokens(context)? / size(context) * 100.0).min(100.0))
}

/// The percentage that the context fills of what is estimated to fit before
/// Claude Code compacts it, up to 100.
pub fn used_percent_until_compaction(context: &Context) -> Option<f64> {
    let used = used_tokens(context)?;
    Some((used / size_until_compaction(context) * 100.0).min(100.0))
}

fn size_until_compaction(context: &Context) -> f64 {
    let size = size(context);
    let settings = claude_settings::auto_compact(context.status, context.system);
    let env = |name| context.system.env(name);
    let is_set = |name| {
        let value = env(name).unwrap_or_default();
        let value = js::trim(&value);
        ["1", "true", "yes", "on"]
            .iter()
            .any(|on| value.eq_ignore_ascii_case(on))
    };
    if settings.is_enabled == Some(false)
        || is_set("DISABLE_AUTO_COMPACT")
        || is_set("DISABLE_COMPACT")
    {
        return size;
    }

    let window = env("CLAUDE_CODE_AUTO_COMPACT_WINDOW")
        .and_then(|text| parse_window(&text))
        .map(|window| js::round(window.clamp(100_000.0, 1_000_000.0)))
        .or(settings.window)
        .map_or(size, |window| window.min(size));
    let share = env("CLAUDE_AUTOCOMPACT_PCT_OVERRIDE")
        .and_then(|text| js::parse_number(&text.replace('_', "")))
        .filter(|percent| (1.0..=100.0).contains(percent))
        .map_or(ESTIMATED_SHARE, |percent| {
            (percent / 100.0).min(ESTIMATED_SHARE)
        });
    (window * share).floor().max(1.0)
}

/// The window's size in tokens.
pub fn size(context: &Context) -> f64 {
    let window = context.status.context_window.as_ref();
    override_size(context)
        .or_else(|| window?.size())
        .or_else(|| size_in_name(&model_name(context.status.model.as_ref()?)?))
        .or_else(|| fallback_size(context))
        .unwrap_or(DEFAULT_SIZE)
}

fn override_size(context: &Context) -> Option<f64> {
    let text = context.system.env("CCSTATUSLINE_CONTEXT_WINDOW_SIZE")?;
    parse_override(&text)
}

fn parse_override(text: &str) -> Option<f64> {
    let size = js::round(parse_window(text)?);
    (size >= MIN_OVERRIDE).then_some(size)
}

/// A size such as `200000`, `1_000_000` or `1.5M`.
fn parse_window(text: &str) -> Option<f64> {
    let (number, rest) = take_number(js::trim(text))?;
    let rest = skip_whitespace(rest);
    let (multiplier, rest) = take_unit(rest).unwrap_or((1.0, rest));
    let size = number * multiplier;
    (rest.is_empty() && size.is_finite() && size > 0.0).then_some(size)
}

fn fallback_size(context: &Context) -> Option<f64> {
    let text = context.system.env("CCSTATUSLINE_CONTEXT_SIZE_FALLBACK")?;
    js::parse_int(&text)
        .filter(|size| *size > 0)
        .map(|size| size as f64)
}

/// What can tell a model's window: its id and its display name.
fn model_name(model: &Model) -> Option<String> {
    let trimmed = |text: &Option<String>| text.as_deref().map(js::trim).map(str::to_owned);
    match model {
        Model::Name(name) => Some(js::trim(name).to_owned()),
        Model::Details { id, display_name } => match (trimmed(id), trimmed(display_name)) {
            (Some(id), Some(name)) if !id.is_empty() && !name.is_empty() => {
                Some(format!("{id} {name}"))
            }
            (id, name) => id.or(name),
        },
    }
}

/// The size a model's name gives: the first in brackets, such as `[1m]`, else
/// the first that stands alone, such as `1M` or `200k context`.
fn size_in_name(name: &str) -> Option<f64> {
    let positive = |size: &f64| *size > 0.0 && size.is_finite();
    let bracketed = name
        .match_indices(['(', '['])
        .find_map(|(index, _)| {
            let (size, rest) = take_size(skip_whitespace(&name[index + 1..]))?;
            skip_whitespace(rest)
                .starts_with([')', ']'])
                .then_some(size)
        })
        .filter(positive);
    let standing_alone = || {
        name.match_indices(|c: char| c.is_ascii_digit())
            .filter(|(index, _)| !name[..*index].ends_with(is_word_character))
            .find_map(|(index, _)| {
                let (size, rest) = take_size(&name[index..])?;
                ends_word(rest).then_some(size)
            })
            .filter(positive)
    };
    bracketed.or_else(standing_alone).map(js::round)
}

/// Whether a word ends here, or after a `context` or `token context` that is
/// written without a space.
fn ends_word(rest: &str) -> bool {
    let is_end = |rest: &str| !rest.starts_with(is_word_character);
    let after_context = || {
        let rest = skip_whitespace(rest);
        let rest = strip_word(rest, "token").map_or(rest, skip_whitespace);
        strip_word(rest, "context")
    };
    is_end(rest) || after_context().is_some_and(is_end)
}

fn strip_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let start = text.get(..word.len())?;
    start
        .eq_ignore_ascii_case(word)
        .then(|| &text[word.len()..])
}

/// A number and its unit, multiplied, and the text after them.
fn take_size(text: &str) -> Option<(f64, &str)> {
    let (number, rest) = take_number(text)?;
    let (multiplier, rest) = take_unit(skip_whitespace(rest))?;
    Some((number * multiplier, rest))
}

fn take_unit(text: &str) -> Option<(f64, &str)> {
    let multiplier = match text.as_bytes().first()? {
        b'k' | b'K' => 1000.0,
        b'm' | b'M' => 1_000_000.0,
        _ => return None,
    };
    Some((multiplier, &text[1..]))
}

/// A number such as `1,000,000` or `1.5`: `\d+(?:[,_]\d+)*(?:\.\d+)?`.
fn take_number(text: &str) -> Option<(f64, &str)> {
    let digits_end = |start: usize| {
        let rest = &text[start..];
        let length = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        (length > 0).then_some(start + length)
    };
    let mut end = digits_end(0)?;
    while text[end..].starts_with([',', '_'])
        && let Some(next) = digits_end(end + 1)
    {
        end = next;
    }
    if text[end..].starts_with('.')
        && let Some(next) = digits_end(end + 1)
    {
        end = next;
    }
    let number = text[..end].replace([',', '_'], "").parse().ok()?;
    Some((number, &text[end..]))
}

fn skip_whitespace(text: &str) -> &str {
    text.trim_start_matches(js::is_whitespace)
}

/// `\w`
fn is_word_character(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Ported from src/utils/__tests__/{model-context,context-percentage,context-window}.test.ts
/// and src/widgets/__tests__/context-window-override.test.ts, without what only
/// unported widgets show.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use crate::status::StatusJson;
    use crate::test_support::{FakeSystem, TempDir};

    const OVERRIDE: &str = "CCSTATUSLINE_CONTEXT_WINDOW_SIZE";
    const FALLBACK: &str = "CCSTATUSLINE_CONTEXT_SIZE_FALLBACK";

    fn with_context<T>(
        status: &str,
        env: &[(&'static str, &str)],
        f: impl FnOnce(&Context) -> T,
    ) -> T {
        let status = StatusJson::parse(status).unwrap();
        let settings = Settings::parse(r#"{"version":4,"lines":[]}"#).unwrap();
        let mut system = FakeSystem::new([]);
        for (name, value) in env {
            system.set_env(name, value);
        }
        f(&Context::new(&status, &settings, &system).unwrap())
    }

    /// The size for a model's id and, unless 0, the size in the status.
    fn size_of(model: &str, reported: u32, env: &[(&'static str, &str)]) -> f64 {
        let status = serde_json::json!({
            "model": { "id": model },
            "context_window": { "context_window_size": reported },
        });
        with_context(&status.to_string(), env, size)
    }

    #[test]
    fn prefers_the_override_to_the_status() {
        for (text, expected) in [
            ("1000000", 1_000_000.0),
            ("1M", 1_000_000.0),
            ("1_000_000", 1_000_000.0),
            ("1,000,000", 1_000_000.0),
            ("1.5M", 1_500_000.0),
            ("  300k  ", 300_000.0),
            ("300 K", 300_000.0),
            ("1000", 1000.0),
        ] {
            assert_eq!(size_of("m", 200_000, &[(OVERRIDE, text)]), expected);
            let env = [(OVERRIDE, text), (FALLBACK, "500000")];
            assert_eq!(size_of("claude[1m]", 0, &env), expected);
        }
        for text in [
            "nope", "0", "-1", "", "   ", "1.5", "999", "1Mx", "1,,000", "1000.", "k",
        ] {
            assert_eq!(size_of("m", 250_000, &[(OVERRIDE, text)]), 250_000.0);
            let env = [(OVERRIDE, text), (FALLBACK, "500000")];
            assert_eq!(size_of("m", 0, &env), 500_000.0, "{text}");
        }
    }

    /// The cases of src/widgets/__tests__/ContextPercentageUsable.test.ts.
    #[test]
    fn estimates_what_fits_until_a_compaction() {
        const PERCENT: &str = "CLAUDE_AUTOCOMPACT_PCT_OVERRIDE";
        const WINDOW: &str = "CLAUDE_CODE_AUTO_COMPACT_WINDOW";
        let directory = TempDir::new();
        let path = directory.to_str().unwrap();
        for (settings, env, size, expected) in [
            ("{}", None, 200_000, 160_000.0),
            ("{}", None, 1_000_000, 800_000.0),
            ("{}", Some((PERCENT, "60")), 200_000, 120_000.0),
            ("{}", Some((PERCENT, "95")), 200_000, 160_000.0),
            ("{}", Some((PERCENT, "0")), 200_000, 160_000.0),
            ("{}", Some((WINDOW, "500k")), 1_000_000, 400_000.0),
            ("{}", Some((WINDOW, "5")), 1_000_000, 80_000.0),
            ("{}", Some((WINDOW, "500k")), 200_000, 160_000.0),
            (
                "{}",
                Some(("DISABLE_AUTO_COMPACT", "1")),
                200_000,
                200_000.0,
            ),
            ("{}", Some(("DISABLE_COMPACT", " Yes ")), 200_000, 200_000.0),
            ("{}", Some(("DISABLE_COMPACT", "0")), 200_000, 160_000.0),
            (r#"{"autoCompactEnabled":false}"#, None, 200_000, 200_000.0),
            (
                r#"{"autoCompactWindow":200000}"#,
                None,
                1_000_000,
                160_000.0,
            ),
            (
                r#"{"autoCompactWindow":200000}"#,
                Some((WINDOW, "500k")),
                1_000_000,
                400_000.0,
            ),
        ] {
            std::fs::write(directory.join("settings.json"), settings).unwrap();
            let status = serde_json::json!({
                "cwd": path,
                "context_window": { "context_window_size": size, "current_usage": 40_000 },
            });
            let mut variables = vec![("CLAUDE_CONFIG_DIR", path)];
            variables.extend(env);
            with_context(&status.to_string(), &variables, |context| {
                assert_eq!(
                    size_until_compaction(context),
                    expected,
                    "{settings} {env:?}"
                );
                let percent = used_percent_until_compaction(context);
                assert_eq!(percent, Some(40_000.0 / expected * 100.0));
            });
        }
    }

    #[test]
    fn prefers_the_status_to_the_model() {
        assert_eq!(size_of("claude-3-5-sonnet", 1_000_000, &[]), 1_000_000.0);
        assert_eq!(size_of("claude-sonnet-4-5[1m]", 200_000, &[]), 200_000.0);
        assert_eq!(
            size_of("m", 1_000_000, &[(FALLBACK, "500000")]),
            1_000_000.0
        );
    }

    #[test]
    fn falls_back_to_the_environment_and_200k() {
        for (text, expected) in [
            ("500000", 500_000.0),
            ("5x", 5.0),
            ("not-a-number", DEFAULT_SIZE),
            ("0", DEFAULT_SIZE),
            ("-5", DEFAULT_SIZE),
            ("", DEFAULT_SIZE),
        ] {
            let env = [(FALLBACK, text)];
            assert_eq!(size_of("claude-unknown-model", 0, &env), expected);
            assert_eq!(size_of("claude[1m]", 0, &env), 1_000_000.0);
        }
        assert_eq!(with_context("{}", &[], size), DEFAULT_SIZE);
    }

    #[test]
    fn reads_the_size_in_a_name() {
        for (name, expected) in [
            ("claude-sonnet-4-5-20250929[1m]", Some(1_000_000.0)),
            (
                "us.anthropic.claude-sonnet-4-5-20250929-v1:0[1M]",
                Some(1_000_000.0),
            ),
            ("Opus 4.6 (1M context)", Some(1_000_000.0)),
            ("Claude Opus 4.6 - 1M token context", Some(1_000_000.0)),
            ("Opus 4.6 (1M)", Some(1_000_000.0)),
            ("Opus 4.5 [ 1.5 M )", Some(1_500_000.0)),
            ("a 1m [200k]", Some(200_000.0)),
            // The first of a kind counts, even when it is zero
            ("a [0k] 1m", None),
            ("a [0k", None),
            ("a 1,000kcontext", Some(1_000_000.0)),
            ("a 1mTokenContext", Some(1_000_000.0)),
            ("a 1mtoken", None),
            ("a 1mcontexts 2m", Some(2_000_000.0)),
            ("a1m", None),
            ("1.2.3k", Some(2300.0)),
            ("日本語1m", Some(1_000_000.0)),
            ("1m日本語", Some(1_000_000.0)),
            ("claude-sonnet-4-5-20250929", None),
            ("us.anthropic.claude-sonnet-4-5-20250929-v1:0", None),
            ("", None),
        ] {
            assert_eq!(size_in_name(name), expected, "{name}");
        }
    }

    #[test]
    fn names_a_model_by_its_id_and_display_name() {
        for (model, expected) in [
            (r#"" a[1m] ""#, Some("a[1m]")),
            (r#"{"id":"a","display_name":" B (1M) "}"#, Some("a B (1M)")),
            (r#"{"display_name":"B"}"#, Some("B")),
            (r#"{"id":"","display_name":"B"}"#, Some("")),
            ("{}", None),
        ] {
            let model = serde_json::from_str(model).unwrap();
            assert_eq!(model_name(&model).as_deref(), expected);
        }
    }

    const OBJECT: &str = r#"{"input_tokens":60000,"cache_creation_input_tokens":10000,"cache_read_input_tokens":30000,"output_tokens":20000}"#;

    #[test]
    fn measures_the_context_in_the_status() {
        for (window, tokens, percent) in [
            (
                format!(r#"{{"context_window_size":200000,"current_usage":{OBJECT}}}"#),
                Some(100_000.0),
                Some(50.0),
            ),
            (
                r#"{"context_window_size":200000,"used_percentage":12.5}"#.into(),
                Some(25_000.0),
                Some(12.5),
            ),
            (r#"{"used_percentage":4.2}"#.into(), None, Some(4.2)),
            (r#"{"used_percentage":120}"#.into(), None, Some(100.0)),
            (
                r#"{"current_usage":"50000"}"#.into(),
                Some(50_000.0),
                Some(25.0),
            ),
            (
                r#"{"current_usage":-5,"context_window_size":0}"#.into(),
                Some(0.0),
                Some(0.0),
            ),
            (r#"{"current_usage":null}"#.into(), None, None),
            ("null".into(), None, None),
        ] {
            let status = format!(r#"{{"context_window":{window}}}"#);
            let measured = with_context(&status, &[], |c| (used_tokens(c), used_percent(c)));
            assert_eq!(measured, (tokens, percent), "{window}");
        }
    }

    #[test]
    fn measures_against_the_override() {
        let percent = |window: &str, size: &str| {
            let status = format!(r#"{{"context_window":{window}}}"#);
            with_context(&status, &[(OVERRIDE, size)], used_percent)
        };
        let reported =
            r#"{"context_window_size":200000,"current_usage":100000,"used_percentage":49}"#;
        assert_eq!(percent(reported, "1M"), Some(10.0));
        assert_eq!(percent(reported, "50k"), Some(100.0));
        assert_eq!(percent(reported, "invalid"), Some(49.0));
        let inferred = r#"{"context_window_size":200000,"used_percentage":50}"#;
        assert_eq!(percent(inferred, "1M"), Some(10.0));
        assert_eq!(percent(r#"{"used_percentage":50}"#, "1M"), None);
    }

    #[test]
    fn falls_back_to_the_transcript() {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        let record = r#"{"timestamp":"2026-01-01T10:00:00.000Z","message":{"usage":{"input_tokens":42000}}}"#;
        std::fs::write(&path, record).unwrap();
        let measure = |model: &str, window: serde_json::Value| {
            let status = serde_json::json!({
                "model": model, "context_window": window, "transcript_path": path,
            });
            with_context(&status.to_string(), &[], |c| {
                (used_tokens(c), used_percent(c))
            })
        };
        let none = serde_json::json!({});
        assert_eq!(measure("a", none.clone()), (Some(42_000.0), Some(21.0)));
        assert_eq!(measure("a[1m]", none), (Some(42_000.0), Some(4.2)));
        let sized = serde_json::json!({ "context_window_size": 1_000_000 });
        assert_eq!(measure("a", sized), (Some(42_000.0), Some(4.2)));
        let reported = serde_json::json!({ "current_usage": 20_000, "used_percentage": 9.3 });
        assert_eq!(measure("a", reported), (Some(20_000.0), Some(9.3)));
    }
}
