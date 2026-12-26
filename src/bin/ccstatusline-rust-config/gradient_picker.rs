//! Chooses a gradient: one with a name, or one between two colors.

use std::ops::RangeInclusive;

use ccstatusline_rust::color::{self, ColorLevel, Style};
use ccstatusline_rust::gradient;
use iocraft::prelude::*;

use crate::item_editor::Outcome;
use crate::menu;

pub struct GradientPicker {
    /// The place of the highlighted one. After the named ones, it's for entering
    /// colors.
    selected: usize,
    ends: Option<Ends>,
}

/// Colors that are being entered, the end only once there is the start.
#[derive(Default)]
struct Ends {
    start: String,
    end: Option<String>,
}

impl GradientPicker {
    pub fn new() -> Self {
        GradientPicker {
            selected: 0,
            ends: None,
        }
    }

    pub fn press(&mut self, code: KeyCode) -> Outcome {
        let count = gradient::preset_names().count();
        let Some(ends) = &mut self.ends else {
            match code {
                KeyCode::Enter if self.selected < count => return Outcome::Done,
                KeyCode::Enter => self.ends = Some(Ends::default()),
                KeyCode::Esc => return Outcome::Cancelled,
                _ => {
                    let rows: Vec<_> = (0..=count).collect();
                    self.selected = menu::next(&rows, self.selected, code);
                }
            }
            return Outcome::Open;
        };
        match type_hex(ends.end.as_mut().unwrap_or(&mut ends.start), code) {
            Outcome::Done if ends.end.is_some() => return Outcome::Done,
            Outcome::Done => ends.end = Some(String::new()),
            Outcome::Cancelled => self.ends = None,
            Outcome::Open => {}
        }
        Outcome::Open
    }

    pub fn takes_text(&self) -> bool {
        self.ends.is_some()
    }

    /// The color to set once it is done.
    pub fn color(&self) -> String {
        let name = gradient::preset_names().nth(self.selected);
        let ends = self.ends.as_ref().map(|ends| {
            let end = ends.end.as_deref().unwrap_or_default();
            format!("{}-{end}", ends.start)
        });
        format!("gradient:{}", ends.as_deref().or(name).unwrap_or_default())
    }

    /// The target is what gets the gradient.
    pub fn view(&self, target: &str, level: ColorLevel) -> AnyElement<'static> {
        if let Some(ends) = &self.ends {
            return ends.view(target);
        }
        let named = gradient::preset_names().enumerate().map(|(index, name)| {
            let color = format!("gradient:{name}");
            let is_selected = index == self.selected;
            let style = Style {
                foreground: Some(&color),
                bold: is_selected,
                ..Style::default()
            };
            menu::styled_line(is_selected, color::apply(name, style, level))
        });
        let is_custom = self.selected == gradient::preset_names().count();
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: format!("Select Gradient - {target}"), weight: Weight::Bold)
                View(margin_top: 1) {
                    Text(content: "↑↓ to select, Enter to apply, ESC to cancel", weight: Weight::Light)
                }
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(named)
                    #(menu::styled_line(is_custom, "Custom (enter two hex stops)".into()))
                }
            }
        }
        .into()
    }
}

impl Ends {
    fn view(&self, target: &str) -> AnyElement<'static> {
        let which = if self.end.is_some() { "END" } else { "START" };
        let start = self.end.as_ref().map(|_| format!("Start: #{}", self.start));
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: format!("Custom Gradient - {target}"), weight: Weight::Bold)
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    Text(content: format!("Enter {which} hex color (without #):"))
                    #(start.map(|start| element!(Text(content: start, weight: Weight::Light))))
                    #(view_hex(self.end.as_ref().unwrap_or(&self.start)))
                    View(margin_top: 1) {
                        Text(content: "Press Enter when done, ESC to go back", weight: Weight::Light)
                    }
                }
            }
        }
        .into()
    }
}

/// Takes six digits.
pub fn type_hex(digits: &mut String, code: KeyCode) -> Outcome {
    type_digits(digits, 6..=6, code)
}

/// Takes as many hexadecimal digits as the range allows.
pub fn type_digits(digits: &mut String, count: RangeInclusive<usize>, code: KeyCode) -> Outcome {
    match code {
        KeyCode::Esc => return Outcome::Cancelled,
        KeyCode::Enter if count.contains(&digits.len()) => return Outcome::Done,
        KeyCode::Backspace | KeyCode::Delete => drop(digits.pop()),
        KeyCode::Char(c) if c.is_ascii_hexdigit() && digits.len() < *count.end() => {
            digits.push(c.to_ascii_uppercase());
        }
        _ => {}
    }
    Outcome::Open
}

pub fn view_hex(digits: &str) -> AnyElement<'static> {
    let missing = "_".repeat(6 - digits.len());
    element!(
        MixedText(
            contents: vec![
                MixedTextContent::new(format!("#{digits}")),
                MixedTextContent::new(missing).weight(Weight::Light),
            ],
        )
    )
    .into()
}
