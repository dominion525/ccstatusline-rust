//! A line of text that has color codes and hyperlinks, which iocraft's own
//! components take out.

use std::sync::Arc;

use ccstatusline_rust::terminal::{self, Part};
use ccstatusline_rust::width;
use iocraft::prelude::*;
use iocraft::taffy;

#[derive(Default, Props)]
pub struct StyledLineProps {
    pub content: String,
}

/// Cut where it doesn't fit.
#[derive(Default)]
pub struct StyledLine {
    runs: Vec<Run>,
}

impl Component for StyledLine {
    type Props<'a> = StyledLineProps;

    fn new(_props: &Self::Props<'_>) -> Self {
        Self::default()
    }

    fn update(
        &mut self,
        props: &mut Self::Props<'_>,
        _hooks: Hooks,
        updater: &mut ComponentUpdater,
    ) {
        self.runs = runs(&props.content);
        updater.set_layout_style(taffy::Style {
            size: taffy::Size {
                width: taffy::Dimension::Percent(1.0),
                height: taffy::Dimension::Length(1.0),
            },
            flex_shrink: 0.0,
            ..Default::default()
        });
    }

    fn draw(&mut self, drawer: &mut ComponentDrawer<'_>) {
        let mut canvas = drawer.canvas();
        let mut x = 0;
        for run in &self.runs {
            let columns = width::of(&run.text);
            if let Some(color) = run.look.background {
                canvas.set_background_color(x, 0, columns, 1, color);
            }
            canvas.set_text(x, 0, &run.text, run.look.text_style());
            if run.look.link.is_some() {
                canvas.set_hyperlink(x, 0, columns, 1, run.look.link.clone());
            }
            x += columns as isize;
        }
    }
}

/// Text that looks the same throughout.
#[derive(Debug, PartialEq)]
struct Run {
    text: String,
    look: Look,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Look {
    foreground: Option<Color>,
    background: Option<Color>,
    is_bold: bool,
    is_dim: bool,
    is_italic: bool,
    is_underlined: bool,
    is_inverted: bool,
    link: Option<Arc<str>>,
}

impl Look {
    fn text_style(&self) -> CanvasTextStyle {
        let mut style = CanvasTextStyle::default();
        style.color = self.foreground;
        // iocraft has no weight for both
        style.weight = match (self.is_bold, self.is_dim) {
            (true, _) => Weight::Bold,
            (false, true) => Weight::Light,
            (false, false) => Weight::Normal,
        };
        style.italic = self.is_italic;
        style.underline = self.is_underlined;
        style.invert = self.is_inverted;
        style
    }

    /// Changes it as a color code or the start or end of a hyperlink says.
    fn apply(&mut self, sequence: &str) {
        if let Some(link) = sequence.strip_prefix("\x1b]8;") {
            let url = link.split_once(';').map_or("", |(_, url)| url);
            let url = url.trim_end_matches(['\x07', '\x1b', '\\']);
            self.link = (!url.is_empty()).then(|| url.into());
            return;
        }
        let codes = sequence.trim_start_matches("\x1b[").trim_end_matches('m');
        // An empty one is a 0
        let mut codes = codes
            .split([';', ':'])
            .map(|code| code.parse::<u8>().unwrap_or(0));
        while let Some(code) = codes.next() {
            match code {
                0 => {
                    *self = Look {
                        link: self.link.take(),
                        ..Look::default()
                    }
                }
                1 => self.is_bold = true,
                2 => self.is_dim = true,
                3 => self.is_italic = true,
                4 => self.is_underlined = true,
                7 => self.is_inverted = true,
                22 => (self.is_bold, self.is_dim) = (false, false),
                23 => self.is_italic = false,
                24 => self.is_underlined = false,
                27 => self.is_inverted = false,
                30..=37 => self.foreground = Some(Color::AnsiValue(code - 30)),
                38 => self.foreground = extended_color(&mut codes),
                39 => self.foreground = None,
                40..=47 => self.background = Some(Color::AnsiValue(code - 40)),
                48 => self.background = extended_color(&mut codes),
                49 => self.background = None,
                90..=97 => self.foreground = Some(Color::AnsiValue(code - 90 + 8)),
                100..=107 => self.background = Some(Color::AnsiValue(code - 100 + 8)),
                _ => {}
            }
        }
    }
}

/// The color that follows a 38 or 48.
fn extended_color(codes: &mut impl Iterator<Item = u8>) -> Option<Color> {
    match codes.next()? {
        5 => Some(Color::AnsiValue(codes.next()?)),
        2 => Some(Color::Rgb {
            r: codes.next()?,
            g: codes.next()?,
            b: codes.next()?,
        }),
        _ => None,
    }
}

fn runs(line: &str) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut look = Look::default();
    for part in terminal::characters(line) {
        match part {
            Part::Sequence(sequence) => look.apply(&sequence),
            Part::Character(c) => match runs.last_mut() {
                Some(run) if run.look == look => run.text.push(c),
                _ => runs.push(Run {
                    text: c.into(),
                    look: look.clone(),
                }),
            },
        }
    }
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draw(content: &str, columns: usize) -> Canvas {
        element!(StyledLine(content: content)).render(Some(columns))
    }

    #[test]
    fn keeps_colors_and_weights() {
        let line = "\x1b[1m\x1b[38;5;203ma\x1b[39m\x1b[22mb\x1b[38;2;1;2;3;48;5;26mc\x1b[0md\
                    \x1b[31;102me\x1b[mf\x1b[2;3;4;7mg";
        let canvas = draw(line, 10);
        let looks: Vec<_> = (0..7)
            .map(|x| {
                let cell = canvas.cell(x, 0).unwrap();
                let style = cell.text_style().unwrap();
                (cell.text().unwrap(), style.color, cell.background_color)
            })
            .collect();
        let palette = |index| Some(Color::AnsiValue(index));
        let rgb = Some(Color::Rgb { r: 1, g: 2, b: 3 });
        assert_eq!(
            looks,
            [
                ("a", palette(203), None),
                ("b", None, None),
                ("c", rgb, palette(26)),
                ("d", None, None),
                ("e", palette(1), palette(10)),
                ("f", None, None),
                ("g", None, None),
            ]
        );
        let style = |x| *canvas.cell(x, 0).unwrap().text_style().unwrap();
        assert_eq!(style(0).weight, Weight::Bold);
        assert_eq!(style(1).weight, Weight::Normal);
        assert_eq!(style(6).weight, Weight::Light);
        assert!(style(6).italic && style(6).underline && style(6).invert);
    }

    #[test]
    fn keeps_links() {
        for end in ["\x07", "\x1b\\"] {
            let line = format!("a\x1b]8;;https://x.test/{end}b\x1b]8;;{end}c");
            let canvas = draw(&line, 10);
            let link = |x| canvas.cell(x, 0).unwrap().hyperlink.as_deref();
            let links = [link(0), link(1), link(2)];
            assert_eq!(links, [None, Some("https://x.test/"), None]);
            assert_eq!(canvas.get_text(0, 0, 10, 1), "abc");
        }
    }

    #[test]
    fn places_what_follows_wide_characters() {
        let canvas = draw("日本\x1b[31m⎇ x\x1b[39m🎉y", 20);
        let text = |x| canvas.cell(x, 0).unwrap().text();
        assert_eq!(
            (text(0), text(4), text(6)),
            (Some("日"), Some("⎇"), Some("x"))
        );
        assert_eq!((text(7), text(9)), (Some("🎉"), Some("y")));
    }

    #[test]
    fn takes_one_row_however_long() {
        let canvas = draw(&"x".repeat(50), 10);
        assert_eq!((canvas.width(), canvas.height()), (10, 1));
    }
}
