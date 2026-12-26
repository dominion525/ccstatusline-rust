//! A line of text that is typed in, with a cursor.

use ccstatusline_rust::width::split_grapheme;
use iocraft::prelude::*;

/// The cursor is between graphemes, so that an emoji of several characters is
/// moved past and deleted as one.
#[derive(Default)]
pub struct TextInput {
    before: String,
    after: String,
}

impl TextInput {
    /// With the cursor at the end.
    pub fn new(text: &str) -> Self {
        TextInput {
            before: text.to_owned(),
            after: String::new(),
        }
    }

    pub fn text(&self) -> String {
        format!("{}{}", self.before, self.after)
    }

    pub fn press(&mut self, code: KeyCode) {
        let next = split_grapheme(&self.after).0.len();
        match code {
            KeyCode::Char(c) => self.before.push(c),
            KeyCode::Backspace => self.before.truncate(self.last_start()),
            KeyCode::Delete => drop(self.after.drain(..next)),
            KeyCode::Left => {
                let moved = self.before.split_off(self.last_start());
                self.after.insert_str(0, &moved);
            }
            KeyCode::Right => self.before.extend(self.after.drain(..next)),
            KeyCode::Home => {
                self.after = self.text();
                self.before.clear();
            }
            KeyCode::End => self.before.push_str(&std::mem::take(&mut self.after)),
            _ => {}
        }
    }

    /// Where the grapheme before the cursor starts.
    fn last_start(&self) -> usize {
        let mut start = 0;
        loop {
            let (grapheme, rest) = split_grapheme(&self.before[start..]);
            if rest.is_empty() {
                return start;
            }
            start += grapheme.len();
        }
    }

    /// The text with what is under the cursor inverted.
    pub fn view(&self) -> Vec<MixedTextContent> {
        let (under, after) = split_grapheme(&self.after);
        let under = match under {
            "" => cursor_at_end(),
            under => MixedTextContent::new(under).invert(),
        };
        vec![
            MixedTextContent::new(&self.before),
            under,
            MixedTextContent::new(after),
        ]
    }
}

/// Looks like an inverted space, which iocraft would leave out at the end of a line.
pub fn cursor_at_end() -> MixedTextContent {
    MixedTextContent::new("█")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Presses the keys, and shows the cursor as a bar.
    fn edited(text: &str, codes: &[KeyCode]) -> String {
        let mut input = TextInput::new(text);
        for code in codes {
            input.press(*code);
        }
        format!("{}|{}", input.before, input.after)
    }

    #[test]
    fn edits_at_the_cursor() {
        use KeyCode::*;
        assert_eq!(edited("", &[Char('a'), Char(' ')]), "a |");
        assert_eq!(edited("abc", &[Left, Char('x')]), "abx|c");
        assert_eq!(edited("abc", &[Left, Backspace]), "a|c");
        assert_eq!(edited("abc", &[Left, Left, Delete]), "a|c");
        assert_eq!(edited("abc", &[Home, Right]), "a|bc");
        assert_eq!(edited("abc", &[Home, Left, Backspace, End]), "abc|");
        assert_eq!(edited("abc", &[Right, Delete, Tab]), "abc|");
        assert_eq!(edited("", &[Left, Right, Backspace, Delete]), "|");
    }

    #[test]
    fn shows_the_cursor() {
        let shown = |input: &TextInput| {
            let screen = element!(MixedText(contents: input.view())).render(Some(20));
            let is_inverted = |x| screen.cell(x, 0).unwrap().text_style().unwrap().invert;
            (screen.get_text(0, 0, 20, 1), is_inverted(2))
        };
        let mut input = TextInput::new("abc");
        assert_eq!(shown(&input), ("abc█".into(), false));
        input.press(KeyCode::Left);
        assert_eq!(shown(&input), ("abc".into(), true));
    }

    #[test]
    fn takes_an_emoji_as_one() {
        use KeyCode::*;
        let text = "a👩‍💻🇯🇵e\u{301}";
        assert_eq!(edited(text, &[Left]), "a👩‍💻🇯🇵|e\u{301}");
        assert_eq!(edited(text, &[Left, Left]), "a👩‍💻|🇯🇵e\u{301}");
        assert_eq!(edited(text, &[Left, Backspace, Backspace]), "a|e\u{301}");
        assert_eq!(edited(text, &[Home, Right, Delete]), "a|🇯🇵e\u{301}");
    }
}
