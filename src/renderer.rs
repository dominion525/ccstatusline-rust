//! Lays out one status line: widget text, separators, padding and colors.

use std::borrow::Cow;

use crate::color::{self, Style};
use crate::context::Context;
use crate::js;
use crate::settings::{Dim, PaddingSide, Settings, WidgetItem};
use crate::terminal;
use crate::widgets;

struct Element<'a> {
    content: String,
    item: &'a WidgetItem,
}

/// The text of each item.
pub fn widget_texts(
    items: &[WidgetItem],
    settings: &Settings,
    context: &Context,
) -> Vec<Option<String>> {
    let texts = items.iter();
    texts
        .map(|item| widget_text(item, settings, context))
        .collect()
}

pub fn render_line(items: &[WidgetItem], texts: &[Option<String>], settings: &Settings) -> String {
    let elements = build_elements(items, texts, settings);
    join_elements(&elements, settings)
}

/// The widget's text; `None` for separators, unknown widgets and widgets with
/// nothing to show.
fn widget_text(item: &WidgetItem, settings: &Settings, context: &Context) -> Option<String> {
    let widget = widgets::get(&item.kind)?;
    let item = if settings.minimalist_mode {
        Cow::Owned(WidgetItem {
            raw_value: true,
            ..item.clone()
        })
    } else {
        Cow::Borrowed(item)
    };
    let text = widget.render(&item, context)?;
    Some(terminal::sanitize(&text).into_owned()).filter(|text| !text.is_empty())
}

fn build_elements<'a>(
    items: &'a [WidgetItem],
    texts: &[Option<String>],
    settings: &Settings,
) -> Vec<Element<'a>> {
    let mut elements: Vec<Element> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        if item.is_separator() {
            let Some(boundary) = find_boundary(items, texts, index, settings) else {
                continue;
            };
            if boundary.replaces_spacing_separator {
                while elements
                    .last()
                    .is_some_and(|e| is_spacing_separator(e.item, settings))
                {
                    elements.pop();
                }
            }
            let content = render_separator(item, &items[boundary.content_index], settings);
            elements.push(Element { content, item });
        } else if let Some(text) = &texts[index] {
            let style = Style {
                foreground: item.color.as_deref().or(default_color(item)),
                background: item.background_color.as_deref(),
                bold: item.bold,
                dim: item.dim == Dim::All,
            };
            elements.push(Element {
                content: apply_style(text, style, settings),
                item,
            });
        }
    }
    while elements
        .last()
        .is_some_and(|element| element.item.is_separator())
    {
        elements.pop();
    }
    elements
}

struct Boundary {
    /// The widget with content that the separator follows.
    content_index: usize,
    replaces_spacing_separator: bool,
}

/// Where a separator attaches, or `None` when it shouldn't render. Widgets that
/// render nothing don't break its tie to the content before them, but a visible
/// separator in between owns that boundary, and a spacing-only one gives it up.
/// Separators next to each other form one run and all render; only the first of
/// a run replaces the spacing before it.
fn find_boundary(
    items: &[WidgetItem],
    texts: &[Option<String>],
    index: usize,
    settings: &Settings,
) -> Option<Boundary> {
    let mut found_spacing = false;
    let mut follows_separator_in_run = false;
    let mut crossed_empty_widget = false;
    for (previous_index, previous) in items[..index].iter().enumerate().rev() {
        if previous.is_separator() {
            if !crossed_empty_widget {
                follows_separator_in_run = true;
            } else if is_spacing_separator(previous, settings) {
                found_spacing = true;
            } else {
                return None;
            }
        } else if texts[previous_index].is_some() {
            return Some(Boundary {
                content_index: previous_index,
                replaces_spacing_separator: found_spacing && !follows_separator_in_run,
            });
        } else {
            crossed_empty_widget = true;
        }
    }
    None
}

fn separator_character<'a>(item: &'a WidgetItem, settings: &'a Settings) -> &'a str {
    item.character
        .as_deref()
        .or(settings.default_separator.as_deref())
        .unwrap_or("|")
}

fn is_spacing_separator(item: &WidgetItem, settings: &Settings) -> bool {
    item.is_separator() && js::trim(separator_character(item, settings)).is_empty()
}

fn render_separator(item: &WidgetItem, previous: &WidgetItem, settings: &Settings) -> String {
    let has_own_colors =
        non_empty(&item.color).is_some() || non_empty(&item.background_color).is_some();
    let style = if settings.inherit_separator_colors && !has_own_colors {
        inherited_style(previous)
    } else {
        Style {
            foreground: item.color.as_deref().or(Some("brightBlack")),
            background: item.background_color.as_deref(),
            bold: item.bold,
            dim: item.dim == Dim::All,
        }
    };
    apply_style(
        format_separator(separator_character(item, settings)),
        style,
        settings,
    )
}

/// The style a separator takes over from the item before it.
fn inherited_style(previous: &WidgetItem) -> Style<'_> {
    Style {
        foreground: non_empty(&previous.color).or(default_color(previous)),
        background: previous.background_color.as_deref(),
        bold: previous.bold,
        dim: previous.dim == Dim::All,
    }
}

fn format_separator(character: &str) -> &str {
    match character {
        "|" => " | ",
        "," => ", ",
        "-" => " - ",
        other => other,
    }
}

/// The padding before and after a widget.
pub fn padding_sides(settings: &Settings) -> (&str, &str) {
    let padding = settings.default_padding.as_deref().unwrap_or("");
    match settings.default_padding_side {
        PaddingSide::Both => (padding, padding),
        PaddingSide::Left => (padding, ""),
        PaddingSide::Right => ("", padding),
    }
}

fn join_elements(elements: &[Element], settings: &Settings) -> String {
    let separator = non_empty(&settings.default_separator).map(format_separator);
    let has_override = active_override(&settings.override_background_color).is_some()
        || active_override(&settings.override_foreground_color).is_some();
    let (leading, trailing) = padding_sides(settings);

    let mut line = String::new();
    for (index, element) in elements.iter().enumerate() {
        if let (Some(separator), Some(previous)) = (separator, index.checked_sub(1)) {
            if settings.inherit_separator_colors {
                let style = inherited_style(elements[previous].item);
                line.push_str(&apply_style(separator, style, settings));
            } else if has_override {
                line.push_str(&apply_style(separator, Style::default(), settings));
            } else {
                line.push_str(separator);
            }
        }

        if element.item.is_separator() {
            line.push_str(&element.content);
            continue;
        }
        let pad = |side: &str| {
            let background = non_empty(&element.item.background_color);
            if side.is_empty() {
                String::new()
            } else if background.is_some() || has_override {
                apply_style(
                    side,
                    Style {
                        background,
                        ..Default::default()
                    },
                    settings,
                )
            } else {
                // The resets keep terminals from trimming the padding
                color::reset(side, settings.color_level)
            }
        };
        line.push_str(&pad(leading));
        line.push_str(&element.content);
        line.push_str(&pad(trailing));
    }
    line
}

/// Applies a style with the global overrides on top.
fn apply_style(text: &str, style: Style, settings: &Settings) -> String {
    let style = Style {
        foreground: active_override(&settings.override_foreground_color).or(style.foreground),
        background: active_override(&settings.override_background_color).or(style.background),
        bold: settings.global_bold || style.bold,
        dim: style.dim,
    };
    color::apply(text, style, settings.color_level)
}

pub fn default_color(item: &WidgetItem) -> Option<&'static str> {
    widgets::get(&item.kind).map(|widget| widget.default_color())
}

/// JavaScript treats an empty string as unset wherever it tests truthiness.
pub fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

pub fn active_override(color: &Option<String>) -> Option<&str> {
    non_empty(color).filter(|color| *color != "none")
}
