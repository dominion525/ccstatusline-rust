//! Whether features of Claude Code are on, by its settings files.

use super::{Widget, display_format, is_flag_enabled, raw_or_labeled, slot_symbol};
use crate::claude_settings;
use crate::context::Context;
use crate::settings::WidgetItem;

/// A feature that is on or off in one of the formats `icon`, `icon-text`,
/// `text` and `word`.
pub fn on_or_off(
    item: &WidgetItem,
    format: &str,
    is_on: bool,
    icon: &str,
    feature: &str,
) -> String {
    let (state, dot) = if is_on { ("on", "◉") } else { ("off", "○") };
    match format {
        // These icons tell the state themselves
        "icon" if is_flag_enabled(item, "nerdFont") => icon.to_owned(),
        "icon" if item.raw_value => dot.to_owned(),
        "icon" => format!("{icon} {dot}"),
        _ if item.raw_value => state.to_owned(),
        "icon-text" => format!("{icon} {state}"),
        "word" => format!("{feature} {state}"),
        _ => state.to_owned(),
    }
}

pub struct VoiceStatus;

impl Widget for VoiceStatus {
    fn default_color(&self) -> &'static str {
        "magenta"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let is_on = claude_settings::is_enabled("voice", context.status, context.system)?;
        Some(voice(item, is_on))
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        Some(voice(item, true))
    }
}

fn voice(item: &WidgetItem, is_on: bool) -> String {
    let icon = match (is_flag_enabled(item, "nerdFont"), is_on) {
        (false, _) => "🎤",
        (true, true) => "\u{f130}",
        (true, false) => "\u{f131}",
    };
    let format = display_format(item, &["icon", "icon-text", "text", "word"]);
    on_or_off(item, format, is_on, icon, "voice")
}

pub struct SandboxStatus;

impl Widget for SandboxStatus {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let is_on = claude_settings::is_enabled("sandbox", context.status, context.system)?;
        Some(sandbox(item, is_on))
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        Some(sandbox(item, true))
    }
}

fn sandbox(item: &WidgetItem, is_on: bool) -> String {
    let state = if is_on { "ON" } else { "OFF" };
    let glyph = match (is_flag_enabled(item, "nerdFont"), is_on) {
        (false, true) => "●",
        (false, false) => "○",
        (true, true) => "\u{f023}",
        (true, false) => "\u{f09c}",
    };
    let (label, text) = match display_format(item, &["glyph", "text", "word"]) {
        "text" => ("SB: ", state),
        "word" => ("Sandbox: ", state),
        _ => ("SB: ", glyph),
    };
    // The original doesn't let this label be replaced
    if item.raw_value {
        text.to_owned()
    } else {
        format!("{label}{text}")
    }
}

pub struct RemoteControlStatus;

const REMOTE_FORMATS: &[&str] = &[
    "icon",
    "icon-text",
    "text",
    "word",
    "label-check",
    "label-mark",
];

impl Widget for RemoteControlStatus {
    fn default_color(&self) -> &'static str {
        "blue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let id = context.status.session_id.as_deref()?;
        let is_on = claude_settings::is_remote_controlled(id, context.system)?;
        remote_control(item, is_on)
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        remote_control(item, true)
    }
}

fn remote_control(item: &WidgetItem, is_on: bool) -> Option<String> {
    let has_nerd_font = is_flag_enabled(item, "nerdFont");
    let (slot, own_icon) = if is_on {
        ("symbolOn", "\u{f1eb}")
    } else {
        ("symbolOff", "\u{f05aa}")
    };
    let icon = if has_nerd_font {
        slot_symbol(item, slot, own_icon)
    } else {
        "📡"
    };
    let marked = |on, off| raw_or_labeled(item, "remote ", if is_on { on } else { off });
    let text = match display_format(item, REMOTE_FORMATS) {
        "label-check" => marked("✅", "❌"),
        "label-mark" => marked("✓", "✗"),
        "icon-text" if icon.is_empty() => on_or_off(item, "text", is_on, icon, "remote"),
        // The widget's own icons can be drawn wider than they count
        "icon-text" if ["\u{f1eb}", "\u{f05aa}"].contains(&icon) => {
            let padded = format!("{icon} ");
            on_or_off(item, "icon-text", is_on, &padded, "remote")
        }
        format => on_or_off(item, format, is_on, icon, "remote"),
    };
    (!text.is_empty()).then_some(text)
}

/// Ported from VoiceStatus.test.ts, SandboxStatus.test.ts and
/// RemoteControlStatus.test.ts in src/widgets/__tests__, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, TempDir, render_widget};

    /// What the widget renders while its feature is on and while it is off.
    fn render(widget: &dyn Widget, options: &str) -> [String; 2] {
        [true, false].map(|is_on| {
            let directory = TempDir::new();
            let path = directory.to_str().unwrap();
            let settings =
                format!(r#"{{"voice":{{"enabled":{is_on}}},"sandbox":{{"enabled":{is_on}}}}}"#);
            std::fs::write(directory.join("settings.json"), settings).unwrap();
            let bridge = if is_on { "b" } else { "" };
            let session = format!(r#"{{"sessionId":"s","bridgeSessionId":"{bridge}"}}"#);
            std::fs::create_dir(directory.join("sessions")).unwrap();
            std::fs::write(directory.join("sessions/1.json"), session).unwrap();

            let mut system = FakeSystem::new([]);
            system.set_env("CLAUDE_CONFIG_DIR", path);
            let status = serde_json::json!({ "session_id": "s", "cwd": path }).to_string();
            let item = serde_json::from_str(&format!(r#"{{"type":"status"{options}}}"#)).unwrap();
            render_widget(widget, &item, &status, &system).unwrap_or_default()
        })
    }

    fn check(widget: &dyn Widget, cases: &[(&str, bool, [&str; 2], [&str; 2])]) {
        for (format, has_nerd_font, expected, raw) in cases {
            for (is_raw, expected) in [(false, expected), (true, raw)] {
                let options = format!(
                    r#","rawValue":{is_raw},"metadata":{{"format":"{format}","nerdFont":"{has_nerd_font}"}}"#
                );
                assert_eq!(render(widget, &options), *expected, "{options}");
            }
        }
    }

    #[test]
    fn renders_the_voice_input() {
        let states = ["on", "off"];
        let glyphs = ["\u{f130}", "\u{f131}"];
        check(
            &VoiceStatus,
            &[
                ("", false, ["🎤 ◉", "🎤 ○"], ["◉", "○"]),
                ("icon", true, glyphs, glyphs),
                ("icon-text", false, ["🎤 on", "🎤 off"], states),
                ("icon-text", true, ["\u{f130} on", "\u{f131} off"], states),
                ("text", true, states, states),
                ("word", true, ["voice on", "voice off"], states),
            ],
        );
    }

    #[test]
    fn renders_the_sandbox() {
        let states = ["ON", "OFF"];
        let glyphs = ["\u{f023}", "\u{f09c}"];
        check(
            &SandboxStatus,
            &[
                ("", false, ["SB: ●", "SB: ○"], ["●", "○"]),
                ("glyph", true, ["SB: \u{f023}", "SB: \u{f09c}"], glyphs),
                ("text", true, ["SB: ON", "SB: OFF"], states),
                ("word", false, ["Sandbox: ON", "Sandbox: OFF"], states),
            ],
        );
    }

    #[test]
    fn renders_the_remote_control() {
        let states = ["on", "off"];
        let glyphs = ["\u{f1eb}", "\u{f05aa}"];
        check(
            &RemoteControlStatus,
            &[
                ("", false, ["📡 ◉", "📡 ○"], ["◉", "○"]),
                ("icon", true, glyphs, glyphs),
                ("icon-text", false, ["📡 on", "📡 off"], states),
                (
                    "icon-text",
                    true,
                    ["\u{f1eb}  on", "\u{f05aa}  off"],
                    states,
                ),
                ("text", false, states, states),
                ("word", false, ["remote on", "remote off"], states),
                (
                    "label-check",
                    false,
                    ["remote ✅", "remote ❌"],
                    ["✅", "❌"],
                ),
                ("label-mark", false, ["remote ✓", "remote ✗"], ["✓", "✗"]),
            ],
        );
    }

    #[test]
    fn replaces_the_icons_and_label_of_the_remote_control() {
        for (options, expected) in [
            (r#""symbolOn":"+""#, ["📡 ◉", "📡 ○"]),
            (
                r#""nerdFont":"true","symbolOn":"+","symbolOff":"""#,
                ["+", ""],
            ),
            (
                r#""nerdFont":"true","format":"icon-text","symbolOn":"+","symbolOff":"""#,
                ["+ on", "off"],
            ),
            (
                r#""format":"label-mark","label":"RC: ""#,
                ["RC: ✓", "RC: ✗"],
            ),
            (
                r#""format":"word","label":"RC: ""#,
                ["remote on", "remote off"],
            ),
        ] {
            let options = format!(r#","metadata":{{{options}}}"#);
            assert_eq!(render(&RemoteControlStatus, &options), expected);
        }
    }
}
