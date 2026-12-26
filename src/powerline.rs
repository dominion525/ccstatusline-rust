//! Powerline mode: widgets as blocks of background color, joined by separators
//! that take their colors from the blocks on both sides.

pub mod themes;

use std::borrow::Cow;
use std::ops::RangeInclusive;

use crate::color::{self, ColorLevel, ansi_code};
use crate::gradient::{Gradient, is_gradient};
use crate::renderer::{
    active_override, colors_only_its_runs, default_color, has_own_colors, non_empty, padding_sides,
    resume_style,
};
use crate::settings::{Dim, Merge, PowerlineConfig, Settings, WidgetItem};
use crate::terminal_width;
use crate::width;

const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const END_INTENSITY: &str = "\x1b[22m";
const END_DIM_ONLY: &str = "\x1b[22;1m";
const END_FOREGROUND: &str = "\x1b[39m";
const END_ALL: &str = "\x1b[0m";
const END_BACKGROUND: &str = "\x1b[49m";

/// A widget that renders something.
struct Block<'a> {
    item: &'a WidgetItem,
    /// The padded text.
    content: String,
    merges_with_next: bool,
    /// The flex separators between it and the block before it.
    flex_before: usize,
}

struct Line<'a> {
    blocks: Vec<Block<'a>>,
    /// The flex separators after the last block.
    flex_after: usize,
}

/// How far the separators, theme colors and caps, which are used in turn, are
/// used up.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Position {
    separators: usize,
    colors: usize,
    segments: usize,
}

pub struct Powerline<'a> {
    settings: &'a Settings,
    config: &'a PowerlineConfig,
    theme: Option<themes::Colors>,
    lines: Vec<Line<'a>>,
    /// The columns a line may take, if known.
    columns: Option<usize>,
}

impl<'a> Powerline<'a> {
    /// `texts` holds the text of each widget of each line. All lines are needed
    /// at once to align their blocks.
    pub fn new(
        settings: &'a Settings,
        texts: &[Vec<Option<String>>],
        terminal_columns: Option<usize>,
    ) -> Self {
        let config = &settings.powerline;
        let lines = settings.lines.iter().zip(texts);
        let mut lines: Vec<_> = lines
            .map(|(items, texts)| Line::new(items, texts, settings))
            .collect();
        if config.auto_align {
            align(&mut lines);
        }
        let theme = config.theme.as_deref();
        Powerline {
            settings,
            config,
            theme: theme.and_then(|name| themes::get(name, settings.color_level)),
            lines,
            columns: terminal_columns.map(terminal_width::usable),
        }
    }

    /// The line, and the position that the line after it continues from.
    pub fn render_line(&self, index: usize, start: Position) -> (String, Position) {
        let line = &self.lines[index];
        let mut position = start;
        if !self.config.continue_theme_across_lines {
            position.colors = 0;
        }
        let colors: Vec<_> = line
            .blocks
            .iter()
            .map(|block| self.block_colors(block, &mut position))
            .collect();

        let mut gradient = self.text_gradient(line);

        // The text between flex separators
        let mut parts = vec![String::new()];
        for (i, block) in line.blocks.iter().enumerate() {
            if i == 0 || block.flex_before > 0 {
                parts.extend((0..block.flex_before).map(|_| String::new()));
                let cap = in_turn(&self.config.start_caps, position.segments);
                self.push_cap(last(&mut parts), cap, colors[i].background);
            }
            let result = last(&mut parts);
            let next = line.blocks.get(i + 1);
            let ends_segment = next.is_none_or(|next| next.flex_before > 0);
            let end_cap = in_turn(&self.config.end_caps, position.segments);
            let has_end_cap = ends_segment && !end_cap.is_empty();
            let has_separator =
                next.is_some() && !block.merges_with_next && !self.config.separators.is_empty();

            let bold = self.settings.global_bold || block.item.bold;
            let dim = block.item.dim == Dim::All;
            self.push_block(result, block, colors[i], gradient.as_mut());
            // Bold goes on through what follows, dim doesn't
            let bold_goes_on = has_separator || has_end_cap;
            if self.shows_own_colors(block.item) {
                // The block ended with a full reset
            } else if dim && bold && bold_goes_on {
                result.push_str(END_DIM_ONLY);
            } else if dim || (bold && !bold_goes_on) {
                result.push_str(END_INTENSITY);
            }

            if ends_segment {
                self.push_cap(result, end_cap, colors[i].background);
                // Closed once more before a gap, as the original does
                let closes = if next.is_some() || line.flex_after > 0 {
                    bold
                } else {
                    has_end_cap && (bold || dim)
                };
                if closes {
                    result.push_str(END_INTENSITY);
                }
                position.segments += 1;
            } else if has_separator {
                self.push_separator(result, position.separators, colors[i], colors[i + 1]);
                if bold || dim {
                    result.push_str(END_INTENSITY);
                }
                position.separators += 1;
            }
        }
        if !line.blocks.is_empty() {
            parts.extend((0..line.flex_after).map(|_| String::new()));
        }

        let result = match self.columns {
            Some(columns) => width::truncate(&width::spread(&parts, columns), columns),
            None => parts.join(" "),
        };
        (result, position)
    }

    fn block_colors(&self, block: &'a Block, position: &mut Position) -> BlockColors<'a> {
        let item = block.item;
        let mut colors = BlockColors {
            foreground: item.color.as_deref().or(default_color(item)),
            background: non_empty(&item.background_color),
        };
        if let Some(theme) = self.theme {
            let index = position.colors % theme.foregrounds.len();
            colors.foreground = Some(theme.foregrounds[index]);
            colors.background = Some(theme.backgrounds[index]);
        }
        if !block.merges_with_next {
            position.colors += 1;
        }
        // Separators keep their colors under a gradient
        let overriding = active_override(&self.settings.override_foreground_color);
        let overriding = overriding.filter(|color| !is_gradient(color));
        colors.foreground = overriding.or(colors.foreground);
        colors
    }

    /// The gradient over the text of all blocks, if the settings have one.
    fn text_gradient(&self, line: &Line) -> Option<TextGradient> {
        let color = active_override(&self.settings.override_foreground_color)?;
        let gradient = Gradient::parse(color)?;
        let widths = line.blocks.iter().map(|block| width::of(&block.content));
        let total = widths.sum();
        (total > 1 && !self.settings.color_level.is_basic()).then_some(TextGradient {
            gradient,
            column: 0,
            total,
        })
    }

    /// Whether the item's text is in its own colors, which a color for everything
    /// replaces.
    fn shows_own_colors(&self, item: &WidgetItem) -> bool {
        has_own_colors(item) && active_override(&self.settings.override_foreground_color).is_none()
    }

    fn code(&self, color: Option<&str>, background: bool) -> String {
        color.map_or_else(String::new, |name| {
            ansi_code(name, self.settings.color_level, background)
        })
    }

    fn push_block(
        &self,
        result: &mut String,
        block: &Block,
        colors: BlockColors,
        gradient: Option<&mut TextGradient>,
    ) {
        let bold = self.settings.global_bold || block.item.bold;
        if bold {
            result.push_str(BOLD);
        }
        if block.item.dim == Dim::All {
            result.push_str(DIM);
        }
        let shows_own_colors = self.shows_own_colors(block.item);
        let foreground = match gradient {
            None if !shows_own_colors => self.code(colors.foreground, false),
            _ => String::new(),
        };
        result.push_str(&foreground);
        result.push_str(&self.code(colors.background, true));
        let mut content = Cow::Borrowed(&block.content);
        if shows_own_colors {
            let (item, background) = (block.item, colors.background);
            content = Cow::Owned(resume_style(&content, item, background, self.settings));
        }
        if block.item.dim == Dim::Parentheses {
            content = Cow::Owned(color::dim_parentheses(&content, bold));
        }
        if !foreground.is_empty() && colors_only_its_runs(block.item) {
            content = Cow::Owned(color::resume_after_runs(&content, &foreground));
        }
        match gradient {
            Some(gradient) => result.push_str(&gradient.paint(&content, self.settings.color_level)),
            None => result.push_str(&content),
        }
        if shows_own_colors {
            result.push_str(END_ALL);
            return;
        }
        result.push_str(END_BACKGROUND);
        result.push_str(END_FOREGROUND);
    }

    /// A cap has the background of its block as its foreground.
    fn push_cap(&self, result: &mut String, cap: &str, background: Option<&str>) {
        if cap.is_empty() {
            return;
        }
        let Some(background) = background else {
            result.push_str(cap);
            return;
        };
        result.push_str(&self.code(Some(&to_foreground(background)), false));
        result.push_str(cap);
        result.push_str(END_FOREGROUND);
    }

    fn push_separator(
        &self,
        result: &mut String,
        index: usize,
        left: BlockColors,
        right: BlockColors,
    ) {
        let index = index % self.config.separators.len();
        let separator = &self.config.separators[index];
        let inverted = self.config.separator_invert_background.get(index) == Some(&true);
        // The block that the separator's shape belongs to, and the one behind it
        let (shape, behind) = if inverted {
            (right, left)
        } else {
            (left, right)
        };

        match (shape.background, behind.background) {
            (Some(shape_color), Some(behind_color)) => {
                if shape_color == behind_color {
                    // It wouldn't be seen in the color of the blocks
                    result.push_str(&self.code(shape.foreground, false));
                } else {
                    result.push_str(&self.code(Some(&to_foreground(shape_color)), false));
                }
                result.push_str(&self.code(Some(behind_color), true));
                result.push_str(separator);
                result.push_str(END_FOREGROUND);
                result.push_str(END_BACKGROUND);
            }
            (Some(background), None) | (None, Some(background)) => {
                result.push_str(&self.code(Some(&to_foreground(background)), false));
                result.push_str(separator);
                result.push_str(END_FOREGROUND);
            }
            (None, None) => result.push_str(separator),
        }
    }
}

struct TextGradient {
    gradient: Gradient,
    /// Where the next block's text starts.
    column: usize,
    total: usize,
}

impl TextGradient {
    fn paint(&mut self, text: &str, level: ColorLevel) -> String {
        let painted = self
            .gradient
            .paint_columns(text, level, self.column, self.total);
        self.column = painted.1;
        painted.0
    }
}

#[derive(Debug, Clone, Copy)]
struct BlockColors<'a> {
    foreground: Option<&'a str>,
    background: Option<&'a str>,
}

impl<'a> Line<'a> {
    fn new(items: &'a [WidgetItem], texts: &[Option<String>], settings: &Settings) -> Self {
        let (leading, trailing) = padding_sides(settings);
        let mut blocks: Vec<Block> = Vec::new();
        let mut flex = 0;
        for (index, item) in items.iter().enumerate() {
            if item.is_flex_separator() {
                flex += 1;
            }
            let Some(text) = &texts[index] else {
                continue;
            };
            let merges_with_next = merges_with_next(items, texts, index);
            let joins_previous = blocks.last().is_some_and(|previous| {
                previous.merges_with_next && previous.item.merge == Merge::WithoutPadding
            });
            let joins_next = merges_with_next && item.merge == Merge::WithoutPadding;
            let leading = if joins_previous { "" } else { leading };
            let trailing = if joins_next { "" } else { trailing };
            blocks.push(Block {
                item,
                content: format!("{leading}{text}{trailing}"),
                merges_with_next,
                flex_before: std::mem::take(&mut flex),
            });
        }
        Line {
            blocks,
            flex_after: flex,
        }
    }

    /// The groups of merged blocks that are aligned with those of other lines.
    fn columns(&self) -> Vec<RangeInclusive<usize>> {
        let mut columns = Vec::new();
        let mut start = 0;
        while let Some(block) = self.blocks.get(start) {
            if block.item.exclude_from_auto_align {
                break;
            }
            let merged = self.blocks[start..].iter();
            let end = start + merged.take_while(|block| block.merges_with_next).count();
            columns.push(start..=end);
            start = end + 1;
        }
        columns
    }

    fn column_width(&self, column: &RangeInclusive<usize>) -> usize {
        let blocks = self.blocks[column.clone()].iter();
        blocks.map(|block| width::of(&block.content)).sum()
    }
}

/// Whether the item is merged with a widget that renders something. Widgets that
/// render nothing in between have to be merged onward too.
fn merges_with_next(items: &[WidgetItem], texts: &[Option<String>], index: usize) -> bool {
    if items[index].merge == Merge::No {
        return false;
    }
    for (item, text) in items.iter().zip(texts).skip(index + 1) {
        if item.is_separator() || item.is_flex_separator() {
            return false;
        }
        if text.is_some() {
            return true;
        }
        if item.merge == Merge::No {
            return false;
        }
    }
    false
}

/// Pads each column to its width in the line where it's widest.
fn align(lines: &mut [Line]) {
    let mut widths: Vec<usize> = Vec::new();
    for line in &*lines {
        for (position, column) in line.columns().iter().enumerate() {
            let width = line.column_width(column);
            match widths.get_mut(position) {
                Some(widest) => *widest = width.max(*widest),
                None => widths.push(width),
            }
        }
    }
    for line in lines {
        for (column, widest) in line.columns().iter().zip(&widths) {
            let missing = widest - line.column_width(column);
            let content = &mut line.blocks[*column.end()].content;
            content.push_str(&" ".repeat(missing));
        }
    }
}

fn in_turn(values: &[String], index: usize) -> &str {
    match values.len() {
        0 => "",
        length => &values[index % length],
    }
}

fn last(parts: &mut [String]) -> &mut String {
    parts.last_mut().expect("a line has at least one part")
}

/// The name of the foreground color that looks like a background color.
fn to_foreground(background: &str) -> String {
    if let Some(name) = background.strip_prefix("bgBright") {
        let name = name.to_lowercase();
        format!("bright{}", with_first(&name, char::to_ascii_uppercase))
    } else if let Some(name) = background.strip_prefix("bg") {
        with_first(name, char::to_ascii_lowercase)
    } else {
        background.to_owned()
    }
}

fn with_first(text: &str, change: impl Fn(&char) -> char) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| change(&c));
    first.into_iter().chain(chars).collect()
}

#[cfg(test)]
mod tests;
