//! The screen for the colors of the widgets of a line.

use ccstatusline_rust::color::{self, ColorLevel, Style};
use ccstatusline_rust::settings::WidgetItem;
use ccstatusline_rust::{gradient, renderer};
use iocraft::prelude::*;
use serde_json::Value;

use crate::catalog;
use crate::colors::{self, BACKGROUNDS, FOREGROUNDS};
use crate::dialog;
use crate::item_editor::{Outcome, set_own};
use crate::menu;
use crate::palette::Palette;
use crate::styled_line::StyledLine;

/// Entered instead of the name of a gradient.
const CUSTOM_GRADIENT: &str = "Custom (enter two hex stops)";

pub struct ColorMenu {
    line: usize,
    /// The place of the widget in the line, or `None` for the way back.
    selected: Option<usize>,
    edits_background: bool,
    shows_separators: bool,
    mode: Mode,
}

enum Mode {
    Choosing,
    /// The digits so far.
    Hex(String),
    Palette(Palette),
    /// The place of the highlighted gradient.
    Gradient(usize),
    /// Its ends, the second only once there is the first.
    GradientEnds(String, Option<String>),
    /// It asks whether to reset all colors.
    Clearing {
        is_yes: bool,
    },
}

impl ColorMenu {
    pub fn new(line: usize, settings: &Value) -> Self {
        let mut menu = ColorMenu {
            line,
            selected: None,
            edits_background: false,
            shows_separators: false,
            mode: Mode::Choosing,
        };
        menu.selected = menu.listed(settings).first().copied();
        menu
    }

    /// The places of the widgets that can be colored.
    fn listed(&self, settings: &Value) -> Vec<usize> {
        let is_listed = |item: &Value| match item["type"].as_str() {
            Some("separator") => self.shows_separators,
            _ => !renderer::has_own_colors(&as_widget(item)),
        };
        let items = items(settings, self.line).iter().enumerate();
        items
            .filter(|(_, item)| is_listed(item))
            .map(|(index, _)| index)
            .collect()
    }

    fn color_key(&self) -> &'static str {
        if self.edits_background {
            "backgroundColor"
        } else {
            "color"
        }
    }

    /// The color that is set of the item, or its default. Empty for no background.
    fn color(&self, item: &Value) -> String {
        match item[self.color_key()].as_str() {
            Some(color) => color.to_owned(),
            None if self.edits_background => String::new(),
            None => default_color(item).to_owned(),
        }
    }

    /// Whether the screen stays open.
    pub fn press(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        if self.listed(settings).is_empty() {
            return false;
        }
        if let Mode::Choosing = self.mode {
            return self.press_while_choosing(code, settings);
        }
        let new_color = match &mut self.mode {
            Mode::Choosing => None,
            Mode::Hex(digits) => match type_hex(digits, code) {
                Outcome::Open => return true,
                Outcome::Cancelled => None,
                Outcome::Done => Some(format!("hex:{digits}")),
            },
            Mode::Palette(palette) => match palette.press(code) {
                Outcome::Open => return true,
                Outcome::Cancelled => None,
                Outcome::Done => Some(palette.color()),
            },
            Mode::Gradient(selected) => {
                let names: Vec<_> = gradient::preset_names().collect();
                match code {
                    KeyCode::Enter => match names.get(*selected) {
                        Some(name) => Some(format!("gradient:{name}")),
                        None => {
                            self.mode = Mode::GradientEnds(String::new(), None);
                            return true;
                        }
                    },
                    KeyCode::Esc => None,
                    _ => {
                        let rows: Vec<_> = (0..=names.len()).collect();
                        *selected = menu::next(&rows, *selected, code);
                        return true;
                    }
                }
            }
            Mode::GradientEnds(start, end) => {
                match (type_hex(end.as_mut().unwrap_or(start), code), &end) {
                    (Outcome::Open, _) => return true,
                    (Outcome::Done, None) => {
                        *end = Some(String::new());
                        return true;
                    }
                    (Outcome::Done, Some(end)) => Some(format!("gradient:{start}-{end}")),
                    (Outcome::Cancelled, _) => {
                        self.mode = Mode::Gradient(gradient::preset_names().count());
                        return true;
                    }
                }
            }
            Mode::Clearing { is_yes } => {
                match dialog::answer(is_yes, code) {
                    None => return true,
                    Some(true) => items_mut(settings, self.line).for_each(reset),
                    Some(false) => {}
                }
                None
            }
        };
        self.mode = Mode::Choosing;
        if let (Some(color), Some(selected)) = (new_color, self.selected) {
            self.set_color(settings, selected, color);
        }
        true
    }

    /// Leaves the item as it is if that is its default.
    fn set_color(&self, settings: &mut Value, index: usize, color: String) {
        if let Some(item) = items_mut(settings, self.line).nth(index)
            && self.color(item) != color
        {
            item[self.color_key()] = color.into();
        }
    }

    fn press_while_choosing(&mut self, code: KeyCode, settings: &mut Value) -> bool {
        let level = colors::level(settings);
        let can_show_separators = can_show_separators(settings);
        let code = match code {
            KeyCode::Char(c) => KeyCode::Char(c.to_ascii_lowercase()),
            code => code,
        };
        match code {
            KeyCode::Esc if self.edits_background => self.edits_background = false,
            KeyCode::Esc => return false,
            KeyCode::Enter => return self.selected.is_some(),
            KeyCode::Up | KeyCode::Down => {
                let listed = self.listed(settings).into_iter().map(Some);
                let rows: Vec<_> = listed.chain([None]).collect();
                self.selected = menu::next(&rows, self.selected, code);
            }
            KeyCode::Char('s') if can_show_separators => {
                self.shows_separators = !self.shows_separators;
                let listed = self.listed(settings);
                if self.selected.is_some_and(|index| !listed.contains(&index)) {
                    self.selected = listed.first().copied();
                }
            }
            KeyCode::Char('f') => self.edits_background = !self.edits_background,
            KeyCode::Char('c') => self.mode = Mode::Clearing { is_yes: true },
            _ => {}
        }
        let selected = self.selected;
        let item = selected.and_then(|index| items_mut(settings, self.line).nth(index));
        let Some(item) = item else {
            return true;
        };
        match code {
            KeyCode::Char('h') if level == ColorLevel::Truecolor => {
                self.mode = Mode::Hex(String::new());
            }
            KeyCode::Char('a') if !level.is_basic() => {
                self.mode = Mode::Palette(Palette::new(&self.color(item), level));
            }
            KeyCode::Char('g') if !level.is_basic() && !self.edits_background => {
                self.mode = Mode::Gradient(0);
            }
            KeyCode::Char('b') => item["bold"] = (item["bold"] != true).into(),
            KeyCode::Char('d') => {
                let next = match &item["dim"] {
                    Value::Bool(true) => Some("parens".into()),
                    Value::String(_) => None,
                    _ => Some(true.into()),
                };
                set_own(item, "dim", next);
            }
            KeyCode::Char('r') => reset(item),
            KeyCode::Left | KeyCode::Right => {
                let is_forward = code == KeyCode::Right;
                let color = self.color(item);
                if self.edits_background {
                    let next = colors::next(&BACKGROUNDS, &color, is_forward);
                    let next = (!next.is_empty()).then(|| next.into());
                    set_own(item, "backgroundColor", next);
                } else {
                    // An older name of the default
                    let color = match color.as_str() {
                        "dim" => default_color(item),
                        color => color,
                    };
                    item["color"] = colors::next(&FOREGROUNDS, color, is_forward).into();
                }
            }
            _ => {}
        }
        true
    }

    /// The settings with the color that is highlighted in the grid.
    pub fn previewed(&self, settings: &Value) -> Option<Value> {
        let (Mode::Palette(palette), Some(selected)) = (&self.mode, self.selected) else {
            return None;
        };
        let mut settings = settings.clone();
        // It starts on the nearest, which would show as a change
        let item = &items(&settings, self.line)[selected];
        let start = Palette::new(&self.color(item), colors::level(&settings));
        if palette.color() != start.color() {
            self.set_color(&mut settings, selected, palette.color());
        }
        Some(settings)
    }

    pub fn view(&self, settings: &Value, columns: usize) -> AnyElement<'static> {
        let listed = self.listed(settings);
        let line = self.line + 1;
        let title = format!("Configure Colors - Line {line}");
        if listed.is_empty() {
            return element! {
                View(flex_direction: FlexDirection::Column) {
                    Text(content: title, weight: Weight::Bold)
                    View(margin_top: 1) {
                        Text(content: "No colorable widgets in the status line.", weight: Weight::Light)
                    }
                    Text(content: "Add a widget first to continue.", weight: Weight::Light)
                    View(margin_top: 1) {
                        Text(content: "Press any key to go back...")
                    }
                }
            }
            .into();
        }
        let item = self
            .selected
            .map(|index| &items(settings, self.line)[index]);
        let name = item.map(name).unwrap_or_default();
        let level = colors::level(settings);
        match &self.mode {
            Mode::Palette(palette) => {
                let title = format!("Select ANSI 256 Color - {name} ({})", self.ground());
                return palette.view(title, columns);
            }
            Mode::Gradient(selected) => return view_gradients(&name, *selected, level),
            Mode::GradientEnds(start, end) => return view_gradient_ends(&name, start, end),
            Mode::Clearing { is_yes } => return view_clearing(*is_yes),
            Mode::Choosing | Mode::Hex(_) => {}
        }

        let mut title = vec![MixedTextContent::new(title).weight(Weight::Bold)];
        if self.edits_background {
            title.push(MixedTextContent::new(" [Background Mode]").color(Color::Yellow));
        }
        title.extend(active_overrides(settings).map(|grounds| {
            let text = format!(".  ⚠ Global override for {grounds} active");
            MixedTextContent::new(text).color(Color::Yellow)
        }));
        let above: Vec<AnyElement> = match &self.mode {
            Mode::Hex(digits) => {
                let note = "Press Enter when done, ESC to cancel";
                vec![
                    element!(Text(content: "Enter 6-digit hex color code (without #):")).into(),
                    view_hex(digits),
                    element!(View(margin_top: 1) { Text(content: note, weight: Weight::Light) })
                        .into(),
                ]
            }
            _ => self.view_help(settings, item, level),
        };
        let rows = listed.iter().enumerate().map(|(place, index)| {
            let item = &items(settings, self.line)[*index];
            let widget = as_widget(item);
            let style = Style {
                foreground: Some(widget.color.as_deref().unwrap_or(default_color(item))),
                background: widget.background_color.as_deref(),
                bold: widget.bold,
                dim: widget.dim,
                keeps_colored_runs: false,
            };
            let label = format!("{}: {}", place + 1, self::name(item));
            let label = color::apply(&label, style, level);
            view_row(self.selected == Some(*index), label)
        });
        let rows: Vec<_> = rows.collect();
        element! {
            View(flex_direction: FlexDirection::Column) {
                MixedText(contents: title)
                #(above)
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    #(rows)
                    #(view_row(self.selected.is_none(), "← Back".into()))
                }
                View(margin_top: 1, flex_direction: FlexDirection::Column) {
                    Text(content: "⚠ VSCode Users: ", color: Color::Yellow)
                    Text(
                        content: "If colors appear incorrect in the VSCode integrated terminal, the \
                                  \"Terminal › Integrated: Minimum Contrast Ratio\" \
                                  (`terminal.integrated.minimumContrastRatio`) setting is forcing a \
                                  minimum contrast between foreground and background colors. You can \
                                  adjust this setting to 1 to disable the contrast enforcement, or \
                                  use a standalone terminal for accurate colors.",
                        weight: Weight::Light,
                    )
                }
            }
        }
        .into()
    }

    fn ground(&self) -> &'static str {
        if self.edits_background {
            "background"
        } else {
            "foreground"
        }
    }

    /// The keys, and what is set of the highlighted widget.
    fn view_help(
        &self,
        settings: &Value,
        item: Option<&Value>,
        level: ColorLevel,
    ) -> Vec<AnyElement<'static>> {
        let ground = self.ground();
        let mut help =
            format!("↑↓ to select, ←→ to cycle {ground}, (f) to toggle bg/fg, (b)old, (d)im,");
        for (is_possible, text) in [
            (level == ColorLevel::Truecolor, " (h)ex,"),
            (!level.is_basic(), " (a)nsi256,"),
            (!level.is_basic() && !self.edits_background, " (g)radient,"),
            (true, " (r)eset, (c)lear all, ESC to go back"),
        ] {
            if is_possible {
                help += text;
            }
        }
        let mut view = vec![element!(Text(content: help, weight: Weight::Light)).into()];
        if can_show_separators(settings) {
            let (state, color) = match self.shows_separators {
                true => ("ON", Color::Green),
                false => ("OFF", Color::DarkGrey),
            };
            let contents = vec![
                MixedTextContent::new("(s)how separators: ").weight(Weight::Light),
                MixedTextContent::new(state).color(color),
            ];
            view.push(element!(MixedText(contents)).into());
        }
        let Some(item) = item else {
            view.push(element!(View(margin_top: 1) { Text(content: " ") }).into());
            return view;
        };

        let color = self.color(item);
        let known: &[String] = if self.edits_background {
            &BACKGROUNDS
        } else {
            &FOREGROUNDS
        };
        let number = match known.iter().position(|name| *name == color) {
            Some(index) => format!("{}/{}", index + 1, known.len()),
            None => "custom".to_owned(),
        };
        let shown = match (color.is_empty(), self.edits_background) {
            (true, true) => "\x1b[90m(no background)\x1b[39m".to_owned(),
            (true, false) => "\x1b[90m(default)\x1b[39m".to_owned(),
            (false, false) => colors::paint(&colors::name(&color), &color, level),
            (false, true) => {
                let style = Style {
                    background: Some(&color),
                    ..Style::default()
                };
                color::apply(&format!(" {} ", colors::name(&color)), style, level)
            }
        };
        let mut current = format!("Current {ground} ({number}): {shown}");
        if item["bold"] == true {
            current += " [BOLD]";
        }
        current += match &item["dim"] {
            Value::Bool(true) => " [DIM]",
            Value::String(_) => " [DIM ()]",
            _ => "",
        };
        view.push(element!(View(margin_top: 1) { StyledLine(content: current) }).into());
        if !self.edits_background && renderer::colors_only_its_runs(&as_widget(item)) {
            let note = "  This widget sets some of its own colors (see its options in Edit Lines); \
                        this foreground colors the rest.";
            view.push(element!(Text(content: note, weight: Weight::Light)).into());
        }
        view
    }
}

fn items(settings: &Value, line: usize) -> &[Value] {
    settings["lines"][line]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

fn items_mut(settings: &mut Value, line: usize) -> impl Iterator<Item = &mut Value> {
    let items = settings["lines"][line].as_array_mut();
    items.into_iter().flatten()
}

fn as_widget(item: &Value) -> WidgetItem {
    serde_json::from_value(item.clone()).expect("an item of valid settings")
}

fn default_color(item: &Value) -> &'static str {
    renderer::default_color(&as_widget(item)).unwrap_or("white")
}

fn name(item: &Value) -> String {
    let kind = item["type"].as_str().unwrap_or_default();
    if kind == "separator" {
        let text = item["character"].as_str().unwrap_or("|");
        return format!("Separator: {}", if text == " " { "space" } else { text });
    }
    catalog::get(kind).map_or_else(|| format!("Unknown: {kind}"), |entry| entry.name.clone())
}

fn reset(item: &mut Value) {
    for key in ["color", "backgroundColor", "bold", "dim"] {
        set_own(item, key, None);
    }
}

fn has_powerline(settings: &Value) -> bool {
    settings["powerline"]["enabled"] == true
}

fn can_show_separators(settings: &Value) -> bool {
    let default = settings["defaultSeparator"].as_str().unwrap_or_default();
    !has_powerline(settings) && default.is_empty()
}

/// Which of the colors one for the whole status line takes the place of.
fn active_overrides(settings: &Value) -> Option<&'static str> {
    let is_set = |key: &str| {
        settings[key]
            .as_str()
            .is_some_and(|color| !color.is_empty())
    };
    // With Powerline, the widgets keep their backgrounds
    let has_background = is_set("overrideBackgroundColor") && !has_powerline(settings);
    match (is_set("overrideForegroundColor"), has_background) {
        (true, true) => Some("FG and BG"),
        (true, false) => Some("FG"),
        (false, true) => Some("BG"),
        (false, false) => None,
    }
}

/// Takes six digits.
fn type_hex(digits: &mut String, code: KeyCode) -> Outcome {
    match code {
        KeyCode::Esc => return Outcome::Cancelled,
        KeyCode::Enter if digits.len() == 6 => return Outcome::Done,
        KeyCode::Backspace | KeyCode::Delete => drop(digits.pop()),
        KeyCode::Char(c) if c.is_ascii_hexdigit() && digits.len() < 6 => {
            digits.push(c.to_ascii_uppercase());
        }
        _ => {}
    }
    Outcome::Open
}

fn view_hex(digits: &str) -> AnyElement<'static> {
    let missing = "_".repeat(6 - digits.len());
    element!(MixedText(contents: vec![
        MixedTextContent::new(format!("#{digits}")),
        MixedTextContent::new(missing).weight(Weight::Light),
    ]))
    .into()
}

/// A line of a list whose text has colors of its own.
fn view_row(is_selected: bool, text: String) -> AnyElement<'static> {
    element! {
        View {
            View(width: 3, flex_shrink: 0.0) {
                #(menu::line(is_selected, menu::CHOICE, vec![], vec![]))
            }
            View(flex_grow: 1.0) {
                StyledLine(content: text)
            }
        }
    }
    .into()
}

fn view_gradients(name: &str, selected: usize, level: ColorLevel) -> AnyElement<'static> {
    let presets = gradient::preset_names().enumerate().map(|(index, name)| {
        let color = format!("gradient:{name}");
        let style = Style {
            foreground: Some(&color),
            bold: index == selected,
            ..Style::default()
        };
        view_row(index == selected, color::apply(name, style, level))
    });
    let count = gradient::preset_names().count();
    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: format!("Select Gradient - {name}"), weight: Weight::Bold)
            View(margin_top: 1) {
                Text(content: "↑↓ to select, Enter to apply, ESC to cancel", weight: Weight::Light)
            }
            View(margin_top: 1, flex_direction: FlexDirection::Column) {
                #(presets)
                #(view_row(selected == count, CUSTOM_GRADIENT.into()))
            }
        }
    }
    .into()
}

fn view_gradient_ends(name: &str, start: &str, end: &Option<String>) -> AnyElement<'static> {
    let which = if end.is_some() { "END" } else { "START" };
    let start_note = end.as_ref().map(|_| format!("Start: #{start}"));
    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: format!("Custom Gradient - {name}"), weight: Weight::Bold)
            View(margin_top: 1, flex_direction: FlexDirection::Column) {
                Text(content: format!("Enter {which} hex color (without #):"))
                #(start_note.map(|note| element!(Text(content: note, weight: Weight::Light))))
                #(view_hex(end.as_deref().unwrap_or(start)))
                View(margin_top: 1) {
                    Text(content: "Press Enter when done, ESC to go back", weight: Weight::Light)
                }
            }
        }
    }
    .into()
}

fn view_clearing(is_yes: bool) -> AnyElement<'static> {
    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: "⚠ Confirm Clear All Colors", weight: Weight::Bold, color: Color::Yellow)
            View(margin_top: 1, flex_direction: FlexDirection::Column) {
                Text(content: "This will reset the colors of all widgets of this line to their defaults.")
                Text(content: "This action cannot be undone!", color: Color::Red)
            }
            View(margin_top: 1) {
                Text(content: "Continue?")
            }
            View(margin_top: 1) {
                #(dialog::view_answers(is_yes))
            }
        }
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyCode::*;
    use serde_json::json;

    struct Test {
        settings: Value,
        menu: ColorMenu,
    }

    impl Test {
        fn new(level: u8, items: Value) -> Self {
            let settings = json!({"colorLevel": level, "lines": [[], items]});
            let menu = ColorMenu::new(1, &settings);
            Test { settings, menu }
        }

        fn press(&mut self, codes: &[KeyCode]) -> &mut Self {
            for code in codes {
                assert!(self.menu.press(*code, &mut self.settings), "{code:?}");
            }
            self
        }

        fn type_in(&mut self, text: &str) -> &mut Self {
            let codes: Vec<_> = text.chars().map(Char).collect();
            self.press(&codes)
        }

        fn item(&self, index: usize) -> &Value {
            &self.settings["lines"][1][index]
        }

        fn view(&self) -> String {
            self.menu.view(&self.settings, 200).to_string()
        }
    }

    fn two(level: u8) -> Test {
        let items = json!([{"type": "model"}, {"type": "separator"}, {"type": "version"}]);
        Test::new(level, items)
    }

    #[test]
    fn cycles_through_named_colors() {
        let mut test = two(2);
        assert!(test.view().contains("Current foreground (8/17): Cyan\n"));
        test.press(&[Right]);
        assert_eq!(test.item(0)["color"], "white");
        test.settings["lines"][1][0]["color"] = "dim".into();
        test.press(&[Left]);
        assert_eq!(test.item(0)["color"], "magenta");
        test.settings["lines"][1][0]["color"] = "black".into();
        test.press(&[Left]);
        assert_eq!(test.item(0)["color"], "");
        assert!(test.view().contains("(1/17): (default)\n"));

        test.press(&[Down, Char('F'), Left]);
        assert_eq!(test.item(2)["backgroundColor"], "bgBrightWhite");
        assert!(test.view().contains("[Background Mode]"));
        assert!(
            test.view()
                .contains("Current background (17/17):  Bright White \n")
        );
        test.press(&[Right]);
        assert_eq!(*test.item(2), json!({"type": "version"}));
        // The first one only leaves the backgrounds
        test.press(&[Esc]);
        assert!(!test.menu.press(Esc, &mut test.settings));
    }

    #[test]
    fn switches_styles_and_resets_them() {
        let mut test = two(2);
        test.press(&[Char('b'), Char('d')]);
        assert_eq!(
            *test.item(0),
            json!({"type": "model", "bold": true, "dim": true})
        );
        assert!(test.view().contains("Cyan [BOLD] [DIM]\n"));
        test.press(&[Char('b'), Char('d')]);
        assert_eq!(
            *test.item(0),
            json!({"type": "model", "bold": false, "dim": "parens"})
        );
        assert!(test.view().contains("Cyan [DIM ()]\n"));
        test.press(&[Char('d')]);
        assert_eq!(test.item(0).get("dim"), None);
        test.press(&[Right, Char('r')]);
        assert_eq!(*test.item(0), json!({"type": "model"}));

        test.press(&[Right, Down, Right]);
        test.settings["lines"][1][1]["color"] = "red".into();
        test.press(&[Char('c'), Esc]);
        assert_eq!(test.item(0)["color"], "white");
        test.press(&[Char('c')]);
        assert!(test.view().contains("Confirm Clear All Colors"));
        test.press(&[Enter]);
        assert_eq!(test.settings["lines"], two(2).settings["lines"]);
    }

    #[test]
    fn takes_a_hex_color() {
        let mut test = two(3);
        test.press(&[Char('h')]).type_in("ff88g0").press(&[Enter]);
        assert!(test.view().contains("#FF880_\n"));
        test.type_in("01").press(&[Enter]);
        assert_eq!(test.item(0)["color"], "hex:FF8800");
        assert!(test.view().contains("(custom): #FF8800\n"));
        test.press(&[Char('h'), Char('1'), Esc]);
        assert_eq!(test.item(0)["color"], "hex:FF8800");
    }

    #[test]
    fn chooses_from_the_grid() {
        let mut test = two(2);
        let before = test.settings.clone();
        test.press(&[Char('a')]);
        assert!(
            test.view()
                .starts_with("Select ANSI 256 Color - Model (foreground)\n")
        );
        assert_eq!(test.menu.previewed(&test.settings).as_ref(), Some(&before));
        test.type_in("208");
        let previewed = test.menu.previewed(&test.settings).unwrap();
        assert_eq!(previewed["lines"][1][0]["color"], "ansi256:208");
        assert_eq!(test.settings, before);
        test.press(&[Enter]);
        assert_eq!(test.settings, previewed);
        test.press(&[Char('a'), Right, Esc]);
        assert_eq!(test.settings, previewed);
        test.press(&[Char('a'), Enter]);
        assert_eq!(test.settings, previewed);
    }

    #[test]
    fn chooses_a_gradient() {
        let mut test = two(2);
        test.press(&[Char('g'), Down, Enter]);
        assert_eq!(test.item(0)["color"], "gradient:cristal");
        assert!(test.view().contains("(custom): Gradient: cristal\n"));
        test.press(&[Char('g'), Up, Enter])
            .type_in("ff0000")
            .press(&[Enter]);
        assert!(
            test.view()
                .contains("END hex color (without #):\nStart: #FF0000\n#______\n")
        );
        test.type_in("00ff00").press(&[Enter]);
        assert_eq!(test.item(0)["color"], "gradient:FF0000-00FF00");
        // Goes back a step at a time
        test.press(&[Char('g'), Up, Enter, Esc]);
        assert!(test.view().contains("▶  Custom (enter two hex stops)\n"));
        test.press(&[Esc, Char('f'), Char('g')]);
        assert!(matches!(test.menu.mode, Mode::Choosing));
    }

    #[test]
    fn offers_only_what_the_color_level_shows() {
        for (level, keys) in [(0, ""), (1, ""), (2, "ag"), (3, "hag")] {
            for key in "hag".chars() {
                let mut test = two(level);
                test.press(&[Char(key)]);
                let is_open = !matches!(test.menu.mode, Mode::Choosing);
                assert_eq!(is_open, keys.contains(key), "{key} at {level}");
            }
        }
    }

    #[test]
    fn shows_separators_when_asked() {
        let mut test = two(2);
        assert!(
            test.view()
                .contains("▶  1: Model\n   2: Version\n   ← Back\n")
        );
        test.press(&[Char('s'), Down]);
        assert!(
            test.view()
                .contains("   1: Model\n▶  2: Separator: |\n   3: Version\n")
        );
        test.press(&[Right, Char('s')]);
        assert_eq!(test.item(1)["color"], "brightBlack");
        assert!(test.view().contains("▶  1: Model\n   2: Version\n"));
        test.settings["defaultSeparator"] = "|".into();
        test.press(&[Char('s')]);
        assert!(!test.view().contains("eparator"));
    }

    #[test]
    fn leaves_out_widgets_with_their_own_colors() {
        let command = json!({"type": "custom-command", "preserveColors": true});
        let mut test = Test::new(2, json!([command]));
        assert!(
            test.view()
                .contains("No colorable widgets in the status line.")
        );
        assert!(!test.menu.press(Char('x'), &mut test.settings));
        let effort = json!({"type": "thinking-effort", "metadata": {"levelColors": "true"}});
        let mut test = Test::new(2, json!([command, effort, {"type": "from-the-future"}]));
        assert!(
            test.view()
                .contains("This widget sets some of its own colors")
        );
        assert!(test.view().contains("2: Unknown: from-the-future\n"));
        test.press(&[Up]);
        assert!(!test.menu.press(Enter, &mut test.settings));
    }

    #[test]
    fn says_what_overrides_the_colors() {
        let mut test = two(2);
        test.settings["overrideBackgroundColor"] = "bgRed".into();
        assert!(test.view().contains("⚠ Global override for BG active"));
        test.settings["overrideForegroundColor"] = "red".into();
        assert!(test.view().contains("for FG and BG active"));
        test.settings["powerline"] = json!({"enabled": true});
        assert!(test.view().contains("for FG active"));
    }
}
