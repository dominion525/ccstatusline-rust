//! The bars that widgets can show a percentage as.

use crate::js;
use crate::number_format::{NumberFormat, format_percent};
use crate::settings::WidgetItem;

/// Whether the item's `display` names a bar.
pub fn is_shown(item: &WidgetItem) -> bool {
    let display = item.metadata.get("display").map(String::as_str);
    matches!(
        display,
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
    let bar = |width, filled, empty| bar(percent, width, [filled, empty], cursor);
    match item.metadata.get("display").map(String::as_str) {
        Some("progress") => format!("[{}] {text}", bar(32, '█', '░')),
        Some("progress-short") => format!("[{}] {text}", bar(16, '█', '░')),
        Some("line") => format!("{} {text}", bar(16, '━', '─')),
        Some("slider") => format!("{} {text}", bar(10, '▓', '░')),
        Some("slider-only") => bar(10, '▓', '░'),
        _ => text,
    }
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
