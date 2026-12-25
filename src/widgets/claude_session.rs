//! What Claude Code tells of the session and its modes.

use super::claude_features::on_or_off;
use super::{Widget, display_format, is_flag_enabled, is_hidden, raw_or_labeled};
use crate::context::Context;
use crate::settings::WidgetItem;
use crate::transcript;

pub struct OutputStyle;

impl Widget for OutputStyle {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let style = context.status.output_style()?;
        if style == "default" && is_hidden(item, "default-value") {
            return None;
        }
        Some(raw_or_labeled(item, "Style: ", style))
    }
}

pub struct SessionName;

impl Widget for SessionName {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let title = transcript::session_title(context.status.transcript_path()?)?;
        Some(raw_or_labeled(item, "Session: ", &title))
    }

    fn preview(&self, item: &WidgetItem, _context: &Context) -> Option<String> {
        Some(raw_or_labeled(item, "Session: ", "my-session"))
    }
}

pub struct SessionId;

impl Widget for SessionId {
    fn default_color(&self) -> &'static str {
        "cyan"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let id = context.status.session_id.as_deref()?;
        (!id.is_empty()).then(|| raw_or_labeled(item, "Session ID: ", id))
    }
}

/// The mode of Claude Code's vim editing.
pub struct VimMode;

impl Widget for VimMode {
    fn default_color(&self) -> &'static str {
        "green"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        const FORMATS: &[&str] = &["icon-dash-letter", "icon-letter", "icon", "letter", "word"];
        let mode = context.status.vim_mode()?;
        let icon = if is_flag_enabled(item, "nerdFont") {
            "\u{e62b}"
        } else {
            "v"
        };
        let letter = first_utf16_unit(mode);
        Some(match display_format(item, FORMATS) {
            "icon-letter" => format!("{icon} {letter}"),
            "icon" => icon.to_owned(),
            "letter" => letter,
            "word" => mode.to_owned(),
            _ => format!("{icon}-{letter}"),
        })
    }
}

/// `text[0]`. Half of a surrogate pair is printed as U+FFFD.
fn first_utf16_unit(text: &str) -> String {
    let first = text.encode_utf16().next();
    String::from_utf16_lossy(first.as_slice())
}

pub struct FastMode;

impl Widget for FastMode {
    fn default_color(&self) -> &'static str {
        "yellow"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let is_on = context.status.fast_mode?;
        if !is_on && is_hidden(item, "off") {
            return None;
        }

        let icon = match (is_flag_enabled(item, "nerdFont"), is_on) {
            (false, _) => "⚡",
            (true, true) => "\u{f0241}",
            (true, false) => "\u{f0243}",
        };
        let format = display_format(item, &["icon-text", "icon", "text", "word"]);
        Some(on_or_off(item, format, is_on, icon, "fast"))
    }
}

/// The email address of the account that the login is to.
pub struct AccountEmail;

impl Widget for AccountEmail {
    fn default_color(&self) -> &'static str {
        "blue"
    }

    fn render(&self, item: &WidgetItem, context: &Context) -> Option<String> {
        let email = context.account_email.as_deref()?;
        Some(raw_or_labeled(item, "Account: ", email))
    }
}

/// Ported from OutputStyle.test.ts, VimMode.test.ts and FastMode.test.ts in
/// src/widgets/__tests__, except the TUI.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FakeSystem, render_widget};

    fn render(widget: &dyn Widget, options: &str, status: &str) -> Option<String> {
        let item = serde_json::from_str(&format!(r#"{{"type":"session"{options}}}"#)).unwrap();
        render_widget(widget, &item, status, &FakeSystem::new([]))
    }

    fn metadata(text: &str) -> String {
        format!(r#","metadata":{{{text}}}"#)
    }

    #[test]
    fn renders_the_output_style() {
        let hide = metadata(r#""hide":"default-value""#);
        for (options, name, expected) in [
            ("", "Explanatory", Some("Style: Explanatory")),
            ("", "default", Some("Style: default")),
            (r#","rawValue":true"#, "default", Some("default")),
            (&hide, "default", None),
            (&hide, "Explanatory", Some("Style: Explanatory")),
            ("", "", None),
        ] {
            let status = format!(r#"{{"output_style":{{"name":"{name}"}}}}"#);
            assert_eq!(render(&OutputStyle, options, &status).as_deref(), expected);
        }
        for status in ["{}", r#"{"output_style":null}"#, r#"{"output_style":{}}"#] {
            assert_eq!(render(&OutputStyle, "", status), None);
        }
    }

    #[test]
    fn renders_the_session_id() {
        let shown = |options, status| render(&SessionId, options, status);
        let status = r#"{"session_id":"abc"}"#;
        assert_eq!(shown("", status).as_deref(), Some("Session ID: abc"));
        assert_eq!(shown(r#","rawValue":true"#, status).as_deref(), Some("abc"));
        assert_eq!(shown("", r#"{"session_id":""}"#), None);
        assert_eq!(shown("", "{}"), None);
    }

    #[test]
    fn renders_the_vim_mode() {
        for (options, mode, expected) in [
            ("", "NORMAL", "v-N"),
            ("", "INSERT", "v-I"),
            ("", "COMMAND", "v-C"),
            ("", "", "v-"),
            ("", "😀", "v-\u{fffd}"),
            (r#""format":"icon-letter""#, "NORMAL", "v N"),
            (r#""format":"icon""#, "NORMAL", "v"),
            (r#""format":"letter""#, "NORMAL", "N"),
            (r#""format":"word""#, "NORMAL", "NORMAL"),
            (r#""format":"other""#, "NORMAL", "v-N"),
            (r#""nerdFont":"true""#, "NORMAL", "\u{e62b}-N"),
            (r#""nerdFont":"true","format":"letter""#, "NORMAL", "N"),
        ] {
            let status = format!(r#"{{"vim":{{"mode":"{mode}"}}}}"#);
            let shown = render(&VimMode, &metadata(options), &status);
            assert_eq!(shown.as_deref(), Some(expected), "{options}");
        }
        for status in ["{}", r#"{"vim":null}"#, r#"{"vim":{}}"#] {
            assert_eq!(render(&VimMode, "", status), None);
        }
    }

    #[test]
    fn renders_the_fast_mode() {
        const NERD_FONT: &str = r#""nerdFont":"true""#;
        for (raw, options, on, off) in [
            (false, "", "⚡ on", "⚡ off"),
            (false, NERD_FONT, "\u{f0241} on", "\u{f0243} off"),
            (false, r#""format":"icon""#, "⚡ ◉", "⚡ ○"),
            (
                false,
                r#""format":"icon","nerdFont":"true""#,
                "\u{f0241}",
                "\u{f0243}",
            ),
            (false, r#""format":"text""#, "on", "off"),
            (false, r#""format":"word""#, "fast on", "fast off"),
            (true, "", "on", "off"),
            (true, NERD_FONT, "on", "off"),
            (true, r#""format":"icon""#, "◉", "○"),
            (
                true,
                r#""format":"icon","nerdFont":"true""#,
                "\u{f0241}",
                "\u{f0243}",
            ),
            (true, r#""format":"text""#, "on", "off"),
            (true, r#""format":"word""#, "on", "off"),
        ] {
            let options = format!(r#","rawValue":{raw}{}"#, metadata(options));
            for (is_on, expected) in [(true, on), (false, off)] {
                let status = format!(r#"{{"fast_mode":{is_on}}}"#);
                let shown = render(&FastMode, &options, &status);
                assert_eq!(shown.as_deref(), Some(expected), "{options}");
            }
        }

        let hide = metadata(r#""hide":"off""#);
        assert_eq!(render(&FastMode, &hide, r#"{"fast_mode":false}"#), None);
        let shown = render(&FastMode, &hide, r#"{"fast_mode":true}"#);
        assert_eq!(shown.as_deref(), Some("⚡ on"));
        for status in ["{}", r#"{"fast_mode":null}"#, r#"{"fast_mode":"on"}"#] {
            assert_eq!(render(&FastMode, "", status), None);
        }
    }
}
