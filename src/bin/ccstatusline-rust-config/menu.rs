//! A list of choices, one of which is highlighted.

use std::ops::Range;

use iocraft::prelude::*;

use crate::fuzzy;
use crate::styled_line::StyledLine;

/// How the highlighted choice looks.
#[derive(Clone, Copy)]
pub struct Highlight {
    marker: char,
    color: Color,
}

pub const CHOICE: Highlight = Highlight {
    marker: '▶',
    color: Color::Green,
};
pub const ANSWER: Highlight = Highlight {
    marker: '▶',
    color: Color::Cyan,
};
/// While the arrow keys move the entry itself.
pub const MOVING: Highlight = Highlight {
    marker: '◆',
    color: Color::Blue,
};

/// The row of a drawn screen that is highlighted.
pub fn highlighted_row(screen: &Canvas) -> Option<usize> {
    let markers = [CHOICE, ANSWER, MOVING].map(|highlight| highlight.marker.to_string());
    (0..screen.height()).find(|row| {
        let text = screen.cell(0, *row).and_then(|cell| cell.text());
        text.is_some_and(|text| markers.iter().any(|marker| marker == text))
    })
}

/// A choice, or `None` for a blank line between groups.
pub type Row<T> = Option<Entry<T>>;

pub struct Entry<T> {
    pub value: T,
    pub label: String,
    /// The current value, if it has one.
    pub detail: String,
    /// Shown below the list while it is highlighted.
    pub description: &'static str,
}

impl<T> Entry<T> {
    pub fn new(value: T, label: impl Into<String>) -> Self {
        Entry {
            value,
            label: label.into(),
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
    next(&values, selected, code)
}

/// The same for a list of values.
pub fn next<T: Copy + PartialEq>(values: &[T], selected: T, code: KeyCode) -> T {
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

pub fn view<T: PartialEq>(
    rows: &[Row<T>],
    selected: T,
    highlight: Highlight,
) -> AnyElement<'static> {
    let is_selected = |entry: &Entry<T>| entry.value == selected;
    let lines = rows.iter().map(|row| -> AnyElement {
        let Some(entry) = row else {
            return element!(Text(content: " ")).into();
        };
        let is_selected = is_selected(entry);
        let label = MixedTextContent::new(&entry.label);
        let mut detail = MixedTextContent::new(match entry.detail.as_str() {
            "" => String::new(),
            detail => format!(" {detail}"),
        });
        if is_selected {
            detail = detail.color(highlight.color);
        } else {
            detail = detail.weight(Weight::Light);
        }
        line(is_selected, highlight, vec![label], vec![detail])
    });
    let highlighted = rows.iter().flatten().find(|entry| is_selected(entry));
    let description = highlighted.map_or("", |entry| entry.description);
    element! {
        View(flex_direction: FlexDirection::Column) {
            #(lines)
            #((!description.is_empty()).then(|| self::description(description)))
        }
    }
    .into()
}

/// A line of a list: the marker and what goes with it in the color of the
/// highlight, and the rest.
pub fn line(
    is_highlighted: bool,
    highlight: Highlight,
    colored: Vec<MixedTextContent>,
    rest: Vec<MixedTextContent>,
) -> AnyElement<'static> {
    let marker = if is_highlighted {
        highlight.marker
    } else {
        ' '
    };
    let mut contents = vec![MixedTextContent::new(format!("{marker}  "))];
    contents.extend(colored);
    if is_highlighted {
        for content in &mut contents {
            content.color = Some(highlight.color);
        }
    }
    contents.extend(rest);
    element!(MixedText(contents)).into()
}

/// A line of a list whose text has colors of its own.
pub fn styled_line(is_highlighted: bool, text: String) -> AnyElement<'static> {
    element! {
        View {
            View(width: 3, flex_shrink: 0.0) {
                #(line(is_highlighted, CHOICE, vec![], vec![]))
            }
            View(flex_grow: 1.0) {
                StyledLine(content: text)
            }
        }
    }
    .into()
}

/// What is said below a list about the highlighted choice.
pub fn description(text: &str) -> AnyElement<'static> {
    element! {
        View(margin_top: 1, padding_left: 2) {
            Text(content: text, weight: Weight::Light)
        }
    }
    .into()
}

/// A name in a list, with what matches the search marked.
pub fn marked(
    name: &str,
    query: &str,
    is_highlighted: bool,
) -> impl Iterator<Item = MixedTextContent> {
    let parts = fuzzy::marked(name, query).into_iter();
    parts.map(move |(text, matches)| {
        let text = MixedTextContent::new(text);
        if matches && !is_highlighted {
            text.color(Color::Yellow).weight(Weight::Bold)
        } else {
            text
        }
    })
}

/// The part of a list to show, with the highlighted entry in the middle where
/// the list goes on at both ends.
pub fn window(count: usize, highlighted: usize, max_visible: usize) -> Range<usize> {
    let visible = count.min(max_visible);
    let start = highlighted
        .saturating_sub(max_visible / 2)
        .min(count - visible);
    start..start + visible
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_entries_around_the_highlighted_one() {
        assert_eq!(window(5, 4, 5), 0..5);
        assert_eq!(window(20, 0, 5), 0..5);
        assert_eq!(window(20, 10, 5), 8..13);
        assert_eq!(window(20, 19, 5), 15..20);
    }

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
        let screen = |selected| view(&rows(), selected, CHOICE).to_string();
        let first = "▶  one\n\n   two (b)\n   three\n\n  the first\n";
        assert_eq!(screen(1), first);
        assert_eq!(screen(2), "   one\n\n▶  two (b)\n   three\n");
    }

    #[test]
    fn finds_the_highlighted_row() {
        let row = |highlight| {
            let screen = view(&rows(), 2, highlight).render(Some(20));
            highlighted_row(&screen)
        };
        assert_eq!([row(CHOICE), row(ANSWER), row(MOVING)], [Some(2); 3]);
        let plain = element!(Text(content: "one")).render(Some(20));
        assert_eq!(highlighted_row(&plain), None);
    }
}
