//! The bars that widgets can show a percentage as.

use super::is_flag_enabled;
use crate::js;
use crate::number_format::{NumberFormat, format_percent};
use crate::settings::WidgetItem;

/// The way of showing a percentage that the item names.
pub fn display(item: &WidgetItem) -> Option<&str> {
    item.metadata.get("display").map(String::as_str)
}

/// Whether the item's `display` names a bar.
pub fn is_shown(item: &WidgetItem) -> bool {
    matches!(
        display(item),
        Some("progress" | "progress-short" | "line" | "slider" | "slider-only")
    )
}

/// The percentage as text, after or as the bar that the item's `display` names.
/// The cursor is a percentage too, marked on the bar.
pub fn render(
    item: &WidgetItem,
    percent: f64,
    format: NumberFormat,
    cursor: Option<f64>,
) -> String {
    let text = format_percent(percent, format);
    beside(display(item), percent, &text, cursor).unwrap_or(text)
}

/// The used share of a limit or the elapsed one of a time, or what remains if the
/// item asks for that. It runs down, and so does the time left it is shown against.
pub fn render_used(
    item: &WidgetItem,
    used_percent: f64,
    format: NumberFormat,
    elapsed_percent: Option<f64>,
) -> String {
    let used_percent = used_percent.clamp(0.0, 100.0);
    if is_flag_enabled(item, "invert") {
        let time_left = elapsed_percent.map(|percent| 100.0 - percent);
        render(item, 100.0 - used_percent, format, time_left)
    } else {
        render(item, used_percent, format, elapsed_percent)
    }
}

/// The bar that `display` names and the text, or `None` if it names none.
pub fn beside(
    display: Option<&str>,
    percent: f64,
    text: &str,
    cursor: Option<f64>,
) -> Option<String> {
    let bar = |width, filled, empty| bar(percent, width, [filled, empty], cursor);
    Some(match display? {
        "progress" => format!("[{}] {text}", bar(32, '█', '░')),
        "progress-short" => format!("[{}] {text}", bar(16, '█', '░')),
        "line" => format!("{} {text}", bar(16, '━', '─')),
        "slider" => format!("{} {text}", bar(10, '▓', '░')),
        "slider-only" => bar(10, '▓', '░'),
        _ => return None,
    })
}

fn bar(percent: f64, width: usize, [filled, empty]: [char; 2], cursor: Option<f64>) -> String {
    let cells = |percent: f64| percent.clamp(0.0, 100.0) / 100.0 * width as f64;
    let filled_width = js::round(cells(percent)) as usize;
    let cursor = cursor.map(|percent| (cells(percent) as usize).min(width - 1));
    (0..width)
        .map(|index| match index {
            _ if cursor == Some(index) => '│',
            _ if index < filled_width => filled,
            _ => empty,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_the_bar_to_the_nearest_cell() {
        for (percent, expected) in [
            (-1.0, "░░░░"),
            (12.4, "░░░░"),
            (12.5, "▓░░░"),
            (50.0, "▓▓░░"),
            (101.0, "▓▓▓▓"),
        ] {
            assert_eq!(bar(percent, 4, ['▓', '░'], None), expected, "{percent}");
        }
    }

    #[test]
    fn marks_the_cell_the_cursor_is_in() {
        for (cursor, expected) in [
            (-1.0, "│▓░░"),
            (24.9, "│▓░░"),
            (25.0, "▓│░░"),
            (100.0, "▓▓░│"),
        ] {
            assert_eq!(bar(50.0, 4, ['▓', '░'], Some(cursor)), expected, "{cursor}");
        }
    }
}
