use super::{Widget, is_hidden, raw_or_labeled};
use crate::context::Context;
use crate::js;
use crate::number_format::{NumberFormat, format_speed};
use crate::settings::WidgetItem;
use crate::transcript::SpeedMetrics;

const MAX_WINDOW_SECONDS: i64 = 3600;

/// How many tokens the session gets through in a second.
pub struct Speed {
    label: &'static str,
    tokens: fn(&SpeedMetrics) -> f64,
    /// For the whole session and for its last seconds.
    samples: [f64; 2],
}

pub static INPUT: Speed = Speed {
    label: "In: ",
    tokens: |metrics| metrics.input,
    samples: [85.2, 31.5],
};

pub static OUTPUT: Speed = Speed {
    label: "Out: ",
    tokens: |metrics| metrics.output,
    samples: [42.5, 26.8],
};

pub static TOTAL: Speed = Speed {
    label: "Total: ",
    tokens: |metrics| metrics.input + metrics.output,
    samples: [127.7, 58.3],
};

/// Whether widgets of this kind show a speed.
pub fn is_speed(kind: &str) -> bool {
    matches!(kind, "input-speed" | "output-speed" | "total-speed")
}

/// The seconds before the session's last record that the item is about, or
/// `None` for the whole session.
pub fn window_seconds(item: &WidgetItem) -> Option<u32> {
    let seconds = js::parse_int(item.metadata.get("windowSeconds")?)?;
    let seconds = seconds.clamp(0, MAX_WINDOW_SECONDS) as u32;
    (seconds > 0).then_some(seconds)
}

impl Widget for Speed {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let log = context.speed_log()?;
        let metrics = match window_seconds(item) {
            Some(seconds) => log.of_last(seconds),
            None => log.of_session(),
        };
        let speed = (metrics.duration_ms != 0.0)
            .then(|| (self.tokens)(&metrics) / (metrics.duration_ms / 1000.0));
        if speed.is_none() && is_hidden(item, "no-data") {
            return None;
        }
        Some(self.text(item, context, speed))
    }

    fn preview(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let [of_session, of_last] = self.samples;
        let speed = window_seconds(item).map_or(of_session, |_| of_last);
        Some(self.text(item, context, Some(speed)))
    }
}

impl Speed {
    fn text(&self, item: &WidgetItem, context: &Context, speed: Option<f64>) -> String {
        let format = NumberFormat::for_speeds(item, context.settings);
        let text = speed.map_or("—".to_owned(), |speed| format_speed(speed, format));
        raw_or_labeled(item, self.label, &text)
    }
}

/// Ported from src/widgets/__tests__/SpeedWidgets.test.ts and
/// src/utils/__tests__/speed-window.test.ts, except the TUI's cases.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir, render_widget};

    fn item(kind: &str, options: &str) -> WidgetItem {
        serde_json::from_str(&format!(r#"{{"type":"{kind}"{options}}}"#)).unwrap()
    }

    #[test]
    fn reads_the_window() {
        for (text, expected) in [
            ("abc", None),
            ("", None),
            ("0", None),
            ("-3", None),
            ("45", Some(45)),
            ("45.9s", Some(45)),
            ("3600", Some(3600)),
            ("36000", Some(3600)),
        ] {
            let item = item("x", &format!(r#","metadata":{{"windowSeconds":"{text}"}}"#));
            assert_eq!(window_seconds(&item), expected, "{text}");
        }
        assert_eq!(window_seconds(&item("x", "")), None);
    }

    /// What each widget renders for a transcript.
    fn render(options: &str, transcript: &str) -> [Option<String>; 3] {
        let directory = TempDir::new();
        let path = directory.join("transcript.jsonl");
        std::fs::write(&path, transcript).unwrap();
        let status = serde_json::json!({ "transcript_path": path }).to_string();
        [
            (&INPUT, "input-speed"),
            (&OUTPUT, "output-speed"),
            (&TOTAL, "total-speed"),
        ]
        .map(|(widget, kind)| {
            let system = FakeSystem::new([]);
            render_widget(widget, &item(kind, options), &status, &system)
        })
    }

    /// 1000 input and 500 output tokens in 10 seconds, of which 4 before the
    /// last 6.
    const TRANSCRIPT: &str = r#"{"type":"user","timestamp":"2026-01-01T10:00:00Z"}
{"type":"assistant","timestamp":"2026-01-01T10:00:10Z","message":{"usage":{"input_tokens":1000,"output_tokens":500}}}
{"type":"user","timestamp":"2026-01-01T10:00:15Z"}
{"type":"assistant","timestamp":"2026-01-01T10:00:16Z","message":{"usage":{"input_tokens":1,"output_tokens":2}}}"#;

    #[test]
    fn renders_the_speed() {
        for (options, expected) in [
            ("", ["In: 91.0 t/s", "Out: 45.6 t/s", "Total: 136.6 t/s"]),
            (r#","rawValue":true"#, ["91.0 t/s", "45.6 t/s", "136.6 t/s"]),
            (
                r#","numberFormat":{"style":"whole"}"#,
                ["In: 91 t/s", "Out: 46 t/s", "Total: 137 t/s"],
            ),
            (
                r#","metadata":{"windowSeconds":"2"}"#,
                ["In: 1.0 t/s", "Out: 2.0 t/s", "Total: 3.0 t/s"],
            ),
        ] {
            assert_eq!(
                render(options, TRANSCRIPT),
                expected.map(|text| Some(text.into()))
            );
        }
    }

    #[test]
    fn renders_a_dash_or_hides_without_data() {
        let dashes = ["In: —", "Out: —", "Total: —"].map(|text| Some(text.into()));
        assert_eq!(render("", ""), dashes);
        let hidden = r#","metadata":{"hide":"no-data"}"#;
        assert_eq!(render(hidden, ""), [None, None, None]);
        let nowhere = render_widget(&INPUT, &item("input-speed", ""), "{}", &FakeSystem::new([]));
        assert_eq!(nowhere, None);
    }
}
