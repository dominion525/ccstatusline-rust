//! A list of choices, one of which is highlighted.

use iocraft::prelude::*;

const MARKER: &str = "▶  ";
const NO_MARKER: &str = "   ";

/// A choice, or `None` for a blank line between groups.
pub type Row<T> = Option<Entry<T>>;

pub struct Entry<T> {
    pub value: T,
    pub label: &'static str,
    /// The current value, if it has one.
    pub detail: String,
    /// Shown below the list while it is highlighted.
    pub description: &'static str,
}

impl<T> Entry<T> {
    pub fn new(value: T, label: &'static str) -> Self {
        Entry {
            value,
            label,
            detail: String::new(),
            description: "",
        }
    }

    pub fn described(self, description: &'static str) -> Self {
        Entry {
            description,
            ..self
        }
    }

    pub fn with_detail(self, detail: String) -> Self {
        Entry { detail, ..self }
    }
}

/// The choice that the key moves the highlight to. Goes on at the other end.
pub fn moved<T: Copy + PartialEq>(rows: &[Row<T>], selected: T, code: KeyCode) -> T {
    let values: Vec<T> = rows.iter().flatten().map(|entry| entry.value).collect();
    let Some(index) = values.iter().position(|value| *value == selected) else {
        return selected;
    };
    let next = match code {
        KeyCode::Up => index + values.len() - 1,
        KeyCode::Down => index + 1,
        _ => index,
    };
    values[next % values.len()]
}

pub fn view<T: PartialEq>(rows: &[Row<T>], selected: T, color: Color) -> AnyElement<'static> {
    let is_selected = |entry: &Entry<T>| entry.value == selected;
    let lines = rows.iter().map(|row| {
        let Some(entry) = row else {
            return vec![MixedTextContent::new(" ")];
        };
        let is_selected = is_selected(entry);
        let marker = if is_selected { MARKER } else { NO_MARKER };
        let mut label = MixedTextContent::new(format!("{marker}{}", entry.label));
        let mut detail = MixedTextContent::new(match entry.detail.as_str() {
            "" => String::new(),
            detail => format!(" {detail}"),
        });
        if is_selected {
            label = label.color(color);
            detail = detail.color(color);
        } else {
            detail = detail.weight(Weight::Light);
        }
        vec![label, detail]
    });
    let highlighted = rows.iter().flatten().find(|entry| is_selected(entry));
    let description = highlighted.map_or("", |entry| entry.description);
    element! {
        View(flex_direction: FlexDirection::Column) {
            #(lines.map(|contents| element!(MixedText(contents))))
            #((!description.is_empty()).then(|| element! {
                View(margin_top: 1, padding_left: 2) {
                    Text(content: description, weight: Weight::Light)
                }
            }))
        }
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows() -> Vec<Row<u8>> {
        vec![
            Some(Entry::new(1, "one").described("the first")),
            None,
            Some(Entry::new(2, "two").with_detail("(b)".into())),
            Some(Entry::new(3, "three")),
        ]
    }

    #[test]
    fn moves_past_blank_lines_and_around_the_ends() {
        let rows = rows();
        assert_eq!(moved(&rows, 1, KeyCode::Down), 2);
        assert_eq!(moved(&rows, 3, KeyCode::Down), 1);
        assert_eq!(moved(&rows, 2, KeyCode::Up), 1);
        assert_eq!(moved(&rows, 1, KeyCode::Up), 3);
        assert_eq!(moved(&rows, 2, KeyCode::Enter), 2);
    }

    #[test]
    fn marks_the_highlighted_choice_and_describes_it() {
        let screen = |selected| view(&rows(), selected, Color::Green).to_string();
        let first = "▶  one\n\n   two (b)\n   three\n\n  the first\n";
        assert_eq!(screen(1), first);
        assert_eq!(screen(2), "   one\n\n▶  two (b)\n   three\n");
    }
}
