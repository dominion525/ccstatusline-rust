//! Chooses one of the 256 colors from a grid: the 16 basic colors, the cube of 6
//! levels each of red, green and blue as six blocks side by side, and the 24 grays.

use ccstatusline_rust::color::{self, ColorLevel, Rgb, Style};
use ccstatusline_rust::js;
use iocraft::prelude::*;

use crate::colors;
use crate::item_editor::Outcome;
use crate::styled_line::StyledLine;

const CUBE: u8 = 16;
const GRAYS: u8 = 232;
const ROWS: usize = 8;

/// The columns that cells of two characters need.
const WIDE_COLUMNS: usize = 76;

/// What terminals often have for the basic colors. Only to pick a marker that can
/// be read on them.
#[rustfmt::skip]
const BASIC: [Rgb; 16] = [
    (0, 0, 0), (128, 0, 0), (0, 128, 0), (128, 128, 0),
    (0, 0, 128), (128, 0, 128), (0, 128, 128), (192, 192, 192),
    (128, 128, 128), (255, 0, 0), (0, 255, 0), (255, 255, 0),
    (0, 0, 255), (255, 0, 255), (0, 255, 255), (255, 255, 255),
];

pub struct Palette {
    /// The highlighted color.
    index: u8,
    /// The digits of a number that is being typed.
    typed: String,
    /// Whether a color was chosen here, and it isn't just where it starts.
    pub is_chosen: bool,
}

impl Palette {
    /// With the color highlighted, or one near it.
    pub fn new(color: &str, level: ColorLevel) -> Self {
        Palette {
            index: start(color, level),
            typed: String::new(),
            is_chosen: false,
        }
    }

    pub fn color(&self) -> String {
        format!("ansi256:{}", self.index)
    }

    pub fn press(&mut self, code: KeyCode) -> Outcome {
        match code {
            KeyCode::Enter => return Outcome::Done,
            KeyCode::Esc => return Outcome::Cancelled,
            KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right => {
                self.typed.clear();
                self.index = moved(self.index, code);
                self.is_chosen = true;
            }
            KeyCode::Backspace | KeyCode::Delete => {
                self.typed.pop();
                self.index = self.typed.parse().unwrap_or(self.index);
            }
            KeyCode::Char(c @ '0'..='9') => {
                self.typed.push(c);
                if self.typed.len() > 3 || self.typed.parse::<u8>().is_err() {
                    // It starts another number
                    self.typed = c.into();
                }
                self.index = self.typed.parse().unwrap_or(self.index);
                self.is_chosen = true;
            }
            _ => {}
        }
        Outcome::Open
    }

    pub fn view(&self, title: String, columns: usize) -> AnyElement<'static> {
        let (blank, marker) = match columns >= WIDE_COLUMNS {
            true => ("  ", "[]"),
            false => (" ", "*"),
        };
        let line = |row: usize| {
            let cells = cells(row).map(|cell| {
                let is_highlighted = cell == self.index;
                let background = format!("ansi256:{cell}");
                let style = Style {
                    foreground: is_highlighted.then(|| marker_color(cell)),
                    background: Some(&background),
                    ..Style::default()
                };
                let text = if is_highlighted { marker } else { blank };
                color::apply(text, style, ColorLevel::Ansi256)
            });
            element!(StyledLine(content: cells.collect::<String>()))
        };
        let mut current = vec![MixedTextContent::new(label(self.index))];
        if !self.typed.is_empty() {
            let typed = format!("    typed: {}", self.typed);
            current.push(MixedTextContent::new(typed).weight(Weight::Light));
        }
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: title, weight: Weight::Bold)
                View(margin_top: 1) {
                    Text(
                        content: "←→↑↓ move, type a number to jump, Enter apply, ESC cancel",
                        weight: Weight::Light,
                    )
                }
                View(margin_top: 1) {
                    #(line(0))
                }
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #((1..ROWS - 1).map(line))
                }
                View(margin_top: 1) {
                    #(line(ROWS - 1))
                }
                View(margin_top: 1) {
                    MixedText(contents: current)
                }
            }
        }
        .into()
    }
}

/// The colors of a row.
fn cells(row: usize) -> impl ExactSizeIterator<Item = u8> {
    let count = match row {
        0 => 16,
        _ if row == ROWS - 1 => 24,
        _ => 36,
    };
    (0..count).map(move |column: u8| match row {
        0 => column,
        _ if row == ROWS - 1 => GRAYS + column,
        _ => CUBE + column / 6 * 36 + (row as u8 - 1) * 6 + column % 6,
    })
}

fn position(index: u8) -> (usize, usize) {
    let (row, column) = match index {
        0..CUBE => (0, index),
        GRAYS.. => (ROWS as u8 - 1, index - GRAYS),
        _ => {
            let place = index - CUBE;
            (place / 6 % 6 + 1, place / 36 * 6 + place % 6)
        }
    };
    (row.into(), column.into())
}

/// Goes on at the other end.
fn moved(index: u8, code: KeyCode) -> u8 {
    let (row, column) = position(index);
    let count = cells(row).len();
    let (row, column) = match code {
        KeyCode::Left => (row, (column + count - 1) % count),
        KeyCode::Right => (row, (column + 1) % count),
        _ => {
            let step = if code == KeyCode::Up { ROWS - 1 } else { 1 };
            let row = (row + step) % ROWS;
            // The first and the last cells of all rows are below each other
            let scale = (cells(row).len() - 1) as f64 / (count - 1) as f64;
            (row, js::round(column as f64 * scale) as usize)
        }
    };
    cells(row).nth(column).unwrap_or(index)
}

fn rgb(index: u8) -> Rgb {
    match index {
        0..CUBE => BASIC[usize::from(index)],
        _ => color::palette_rgb(index),
    }
}

fn label(index: u8) -> String {
    let name = match index {
        0..CUBE => colors::name(&colors::FOREGROUNDS[usize::from(index) + 1]),
        _ => {
            let (r, g, b) = rgb(index);
            format!("#{r:02X}{g:02X}{b:02X}")
        }
    };
    format!("ANSI {index}  {name}")
}

fn marker_color(index: u8) -> &'static str {
    let (r, g, b) = rgb(index);
    let brightness = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
    if brightness > 128.0 { "black" } else { "white" }
}

/// What the color is drawn with, or the nearest to it. The first for one without
/// such.
fn start(color: &str, level: ColorLevel) -> u8 {
    if let Some(index) = color.strip_prefix("ansi256:") {
        return index.parse().unwrap_or(0);
    }
    if color.starts_with("gradient:") {
        return 0;
    }
    let code = color::ansi_code(color, level, false);
    let code = code.trim_start_matches("\x1b[").trim_end_matches('m');
    let mut values = code
        .split(';')
        .skip(1)
        .map_while(|value| value.parse().ok());
    match (values.next(), values.next(), values.next(), values.next()) {
        (Some(5), Some(index), ..) => index,
        (Some(2), Some(r), Some(g), Some(b)) => color::nearest_palette_index((r, g, b)),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Recorded {
        cells: Vec<Cell>,
        starts: Vec<Start>,
    }

    #[derive(Deserialize)]
    struct Cell {
        label: String,
        marker: String,
        /// Up, down, left and right.
        moves: [u8; 4],
    }

    #[derive(Deserialize)]
    struct Start {
        color: String,
        palette: u8,
        truecolor: u8,
    }

    #[test]
    fn does_what_the_original_does() {
        let recorded = include_str!("../../../tests/fixtures/palette.json");
        let recorded: Recorded = serde_json::from_str(recorded).unwrap();
        assert_eq!(recorded.cells.len(), 256);
        for (index, cell) in (0..=255).zip(recorded.cells) {
            assert_eq!(label(index), cell.label);
            assert_eq!(marker_color(index), cell.marker, "{index}");
            let moves = [Up, Down, Left, Right].map(|code| moved(index, code));
            assert_eq!(moves, cell.moves, "{index}");
            let (row, column) = position(index);
            assert_eq!(cells(row).nth(column), Some(index));
        }
        for Start {
            color,
            palette,
            truecolor,
        } in recorded.starts
        {
            assert_eq!(start(&color, ColorLevel::Ansi256), palette, "{color}");
            assert_eq!(start(&color, ColorLevel::Truecolor), truecolor, "{color}");
        }
    }

    #[test]
    fn jumps_to_a_typed_number() {
        let mut palette = Palette::new("ansi256:3", ColorLevel::Ansi256);
        let mut press = |code| {
            assert_eq!(palette.press(code), Outcome::Open);
            palette.index
        };
        assert_eq!(
            ["2", "5", "5"].map(|c| press(Char(c.parse().unwrap()))),
            [2, 25, 255]
        );
        assert_eq!(press(Char('6')), 6);
        assert_eq!(
            [press(Char('0')), press(Backspace), press(Backspace)],
            [60, 6, 6]
        );
        assert_eq!(
            [press(Char('x')), press(Right), press(Char('1'))],
            [6, 7, 1]
        );
        assert_eq!(palette.press(Enter), Outcome::Done);
        assert_eq!(palette.color(), "ansi256:1");
    }

    #[test]
    fn draws_the_grid() {
        let palette = Palette::new("ansi256:21", ColorLevel::Ansi256);
        for (columns, marker, width) in [(100, "[]", 72), (60, "*", 36)] {
            let screen = palette.view("Title".into(), columns).render(Some(columns));
            // Below the title, the help and the basic colors
            let row = 6;
            assert_eq!(screen.get_text(0, row, columns, 1).trim(), marker);
            let background = |x| screen.cell(x, row).unwrap().background_color;
            assert_eq!(background(0), Some(Color::AnsiValue(16)));
            assert_eq!(background(width - 1), Some(Color::AnsiValue(201)));
            assert_eq!(background(width), None);
        }
    }
}
