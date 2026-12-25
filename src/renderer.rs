//! Lays out one status line: widget text, separators, padding and colors.

use std::borrow::Cow;

use crate::color::{self, Style};
use crate::context::Context;
use crate::gradient::{Gradient, is_gradient};
use crate::js;
use crate::preview;
use crate::settings::{Dim, Merge, PaddingSide, Settings, WidgetItem};
use crate::terminal;
use crate::terminal_width;
use crate::widgets;
use crate::width;

struct Element<'a> {
    /// Nothing for a flex separator.
    content: String,
    item: &'a WidgetItem,
    merges_with_next: bool,
}

impl Element<'_> {
    fn is_widget(&self) -> bool {
        !self.item.is_separator() && !self.item.is_flex_separator()
    }
}

/// The text of each item.
pub fn widget_texts(items: &[WidgetItem], context: &Context) -> Vec<Option<String>> {
    let mut texts: Vec<_> = items
        .iter()
        .map(|item| widget_text(item, context))
        .collect();
    hide_decorations(items, &mut texts);
    texts
}

/// Hides decorations that go away with the widget they are merged with, where
/// that has nothing to show.
fn hide_decorations(items: &[WidgetItem], texts: &mut [Option<String>]) {
    let is_separator = |item: &WidgetItem| item.is_separator() || item.is_flex_separator();
    let is_decorative =
        |item: &WidgetItem| widgets::get(&item.kind).is_some_and(|widget| widget.is_decorative());
    let mut start = 0;
    // Each chunk is a chain of merged widgets, or a separator
    for chain in items.chunk_by(|item, next| {
        item.merge != Merge::No && !is_separator(item) && !is_separator(next)
    }) {
        let texts = &mut texts[start..start + chain.len()];
        start += chain.len();
        for (index, item) in chain.iter().enumerate() {
            if !is_decorative(item) || !widgets::is_hidden(item, "merge-target-hidden") {
                continue;
            }
            let mut following = index + 1..chain.len();
            let target = following
                .find(|&other| !is_decorative(&chain[other]))
                .or_else(|| {
                    (0..index)
                        .rev()
                        .find(|&other| !is_decorative(&chain[other]))
                });
            if target.is_some_and(|target| texts[target].is_none()) {
                texts[index] = None;
            }
        }
    }
}

pub fn render_line(
    items: &[WidgetItem],
    texts: &[Option<String>],
    settings: &Settings,
    terminal_columns: Option<usize>,
) -> String {
    let mut elements = build_elements(items, texts, settings);
    let line = match terminal_columns.map(terminal_width::usable) {
        Some(columns) => {
            let parts = join_elements(&elements, settings);
            width::truncate(&width::spread(&parts, columns), columns)
        }
        None => {
            drop_spacing_beside_flex(&mut elements, settings);
            let gap = color::gray(" | ", settings.color_level);
            join_elements(&elements, settings).join(&gap)
        }
    };
    // After the cut, which would take the end of the color away
    match active_override(&settings.override_foreground_color).and_then(Gradient::parse) {
        Some(gradient) => gradient.paint_line(&line, settings.color_level),
        None => line,
    }
}

/// The widget's text; `None` for separators, unknown widgets and widgets with
/// nothing to show.
fn widget_text(item: &WidgetItem, context: &Context) -> Option<String> {
    let settings = context.settings;
    let widget = widgets::get(&item.kind)?;
    let item = if settings.minimalist_mode {
        Cow::Owned(WidgetItem {
            raw_value: true,
            ..item.clone()
        })
    } else {
        Cow::Borrowed(item)
    };
    let text = match context.is_preview {
        true => preview::widget_text(widget, &item, context),
        false => widget.render(&item, context),
    }?;
    let text = terminal::sanitize(&text).into_owned();
    if text.is_empty() {
        return None;
    }
    // A color for everything replaces the widget's own as well
    let is_overridden = active_override(&settings.override_foreground_color).is_some();
    let has_colors = widget.colors_only_its_runs(&item) || widget.has_own_colors(&item);
    Some(if is_overridden && has_colors {
        terminal::strip_colors(&text)
    } else {
        text
    })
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
            elements.push(Element {
                content,
                item,
                merges_with_next: false,
            });
        } else if item.is_flex_separator() {
            elements.push(Element {
                content: String::new(),
                item,
                merges_with_next: false,
            });
        } else if let Some(text) = &texts[index] {
            let has_own_colors = has_own_colors(item);
            let text = if has_own_colors {
                Cow::Owned(fit_own_colors(text, item, settings))
            } else {
                Cow::Borrowed(text)
            };
            let foreground = item.color.as_deref().or(default_color(item));
            let style = Style {
                foreground: foreground.filter(|_| !has_own_colors),
                background: item.background_color.as_deref(),
                bold: item.bold,
                dim: item.dim,
                keeps_colored_runs: colors_only_its_runs(item),
            };
            elements.push(Element {
                content: apply_style(&text, style, settings),
                item,
                merges_with_next: merge_goes_on(items, texts, index),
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

/// Text with colors of its own, cut to the item's width and with the item's style
/// going on after each reset.
fn fit_own_colors(text: &str, item: &WidgetItem, settings: &Settings) -> String {
    let columns = item.max_width.filter(|columns| *columns > 0.0);
    let columns = columns.map(|columns| columns as usize);
    let text = match columns.filter(|columns| width::of(text) > *columns) {
        Some(columns) => Cow::Owned(width::cut(text, columns)),
        None => Cow::Borrowed(text),
    };
    resume_style(&text, item, background(item, settings), settings)
}

/// Goes on with the item's style after each reset in text with colors of its own.
pub fn resume_style(
    text: &str,
    item: &WidgetItem,
    background: Option<&str>,
    settings: &Settings,
) -> String {
    let code = |name| color::ansi_code(name, settings.color_level, true);
    color::resume_after_resets(
        text,
        &background.map_or_else(String::new, code),
        settings.global_bold || item.bold,
        item.dim == Dim::All,
    )
}

fn background<'a>(item: &'a WidgetItem, settings: &'a Settings) -> Option<&'a str> {
    active_override(&settings.override_background_color).or(item.background_color.as_deref())
}

/// Whether the item is merged with what follows. Merging ends at a widget that
/// renders nothing, unless that is merged onward too.
fn merge_goes_on(items: &[WidgetItem], texts: &[Option<String>], index: usize) -> bool {
    let ends_at = |(item, text): (&WidgetItem, &Option<String>)| {
        if item.is_separator() || item.is_flex_separator() || text.is_some() {
            Some(false)
        } else {
            (item.merge == Merge::No).then_some(true)
        }
    };
    let mut following = items.iter().zip(texts).skip(index + 1);
    items[index].merge != Merge::No && following.find_map(ends_at) != Some(true)
}

/// Without a width, a flex separator becomes a visible one, which needs no space
/// beside it.
fn drop_spacing_beside_flex(elements: &mut Vec<Element>, settings: &Settings) {
    let is_flex = |element: Option<&Element>| element.is_some_and(|e| e.item.is_flex_separator());
    for index in (0..elements.len()).rev() {
        let previous = index.checked_sub(1).and_then(|index| elements.get(index));
        if is_spacing_separator(elements[index].item, settings)
            && (is_flex(previous) || is_flex(elements.get(index + 1)))
        {
            elements.remove(index);
        }
    }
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
/// a run replaces the spacing before it. Widgets that are merged across the empty
/// ones leave no place for a separator.
fn find_boundary(
    items: &[WidgetItem],
    texts: &[Option<String>],
    index: usize,
    settings: &Settings,
) -> Option<Boundary> {
    let mut found_spacing = false;
    let mut follows_separator_in_run = false;
    let mut crossed_empty_widget = false;
    let mut crossed_unmerged_widget = false;
    for (previous_index, previous) in items[..index].iter().enumerate().rev() {
        if previous.is_separator() {
            if !crossed_empty_widget {
                follows_separator_in_run = true;
            } else if is_spacing_separator(previous, settings) {
                found_spacing = true;
            } else {
                return None;
            }
        } else if previous.is_flex_separator() {
            return None;
        } else if texts[previous_index].is_some() {
            let merges_across =
                previous.merge != Merge::No && crossed_empty_widget && !crossed_unmerged_widget;
            return (!merges_across).then_some(Boundary {
                content_index: previous_index,
                replaces_spacing_separator: found_spacing && !follows_separator_in_run,
            });
        } else {
            crossed_empty_widget = true;
            crossed_unmerged_widget |= previous.merge == Merge::No;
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
            dim: item.dim,
            ..Default::default()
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
        dim: previous.dim,
        ..Default::default()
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

/// The padded text between flex separators.
fn join_elements(elements: &[Element], settings: &Settings) -> Vec<String> {
    let separator = non_empty(&settings.default_separator).map(format_separator);
    let has_override = active_override(&settings.override_background_color).is_some()
        || active_override(&settings.override_foreground_color).is_some();
    let (leading, trailing) = padding_sides(settings);

    let mut parts = Vec::new();
    let mut line = String::new();
    for (index, element) in elements.iter().enumerate() {
        if element.item.is_flex_separator() {
            parts.push(std::mem::take(&mut line));
            continue;
        }
        let previous = index.checked_sub(1).map(|index| &elements[index]);
        let beside = previous.filter(|e| !e.item.is_flex_separator() && !e.merges_with_next);
        if let (Some(separator), Some(previous)) = (separator, beside) {
            if settings.inherit_separator_colors {
                let style = inherited_style(previous.item);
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
        let is_tight = |e: &Element| e.merges_with_next && e.item.merge == Merge::WithoutPadding;
        if !previous.is_some_and(is_tight) {
            line.push_str(&pad(leading));
        }
        line.push_str(&element.content);
        if !(is_tight(element) && elements.get(index + 1).is_some_and(Element::is_widget)) {
            line.push_str(&pad(trailing));
        }
    }
    parts.push(line);
    parts
}

/// Applies a style with the global overrides on top.
fn apply_style(text: &str, style: Style, settings: &Settings) -> String {
    let foreground = match active_override(&settings.override_foreground_color) {
        // Colors the finished line instead
        Some(color) if is_gradient(color) => {
            let is_basic = settings.color_level.is_basic();
            style.foreground.filter(|_| is_basic)
        }
        overriding => overriding.or(style.foreground),
    };
    let style = Style {
        foreground,
        background: active_override(&settings.override_background_color).or(style.background),
        bold: settings.global_bold || style.bold,
        ..style
    };
    color::apply(text, style, settings.color_level)
}

pub fn default_color(item: &WidgetItem) -> Option<&'static str> {
    widgets::get(&item.kind).map(|widget| widget.default_color())
}

pub fn has_own_colors(item: &WidgetItem) -> bool {
    widgets::get(&item.kind).is_some_and(|widget| widget.has_own_colors(item))
}

pub fn colors_only_its_runs(item: &WidgetItem) -> bool {
    widgets::get(&item.kind).is_some_and(|widget| widget.colors_only_its_runs(item))
}

/// JavaScript treats an empty string as unset wherever it tests truthiness.
pub fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|value| !value.is_empty())
}

pub fn active_override(color: &Option<String>) -> Option<&str> {
    non_empty(color).filter(|color| *color != "none")
}

/// Ported from src/utils/__tests__/renderer-separator-collapse.test.ts and
/// renderer-flex-width.test.ts, as far as they need an unknown width. The rest is
/// compared with the original in tests/parity.rs.
#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    /// Renders a line in which `texts` holds the text of each item, if it has one.
    fn render(items: Value, texts: &[&str], color_level: u8) -> String {
        let settings = json!({"version": 4, "colorLevel": color_level, "lines": [items]});
        let settings = Settings::parse(&settings.to_string()).unwrap();
        let texts: Vec<_> = texts
            .iter()
            .map(|text| (!text.is_empty()).then(|| text.to_string()))
            .collect();
        render_line(&settings.lines[0], &texts, &settings, None)
    }

    #[test]
    fn shows_a_flex_separator_as_a_visible_one_without_a_width() {
        let items =
            json!([{"type": "x"}, {"type": "flex-separator"}, {"type": "x"}, {"type": "x"}]);
        let texts = ["left", "", "FLEX", "right"];
        assert_eq!(render(items.clone(), &texts, 0), "left | FLEXright");
        assert_eq!(render(items, &texts, 2), "left\x1b[90m | \x1b[39mFLEXright");
    }

    #[test]
    fn drops_spacing_beside_a_flex_separator_without_a_width() {
        let space = json!({"type": "separator", "character": " "});
        let flex = json!({"type": "flex-separator"});
        let x = json!({"type": "x"});
        assert_eq!(
            render(json!([x, space, x, flex, x]), &["A", "", "", "", "C"], 0),
            "A | C"
        );
    }
}
