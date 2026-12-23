//! Ported from the Powerline tests in src/utils/__tests__: renderer-powerline-separators,
//! renderer-flex-width, renderer-exclude-auto-align, renderer-padding-side, renderer-dim,
//! separator-index and powerline-theme-index. What they check with widgets that color
//! their own text belongs to those widgets.

use serde_json::{Value, json};

use super::*;

const A: &str = "\x1b[38;2;170;187;204m";
const A_BACK: &str = "\x1b[48;2;17;34;51m";
const A_BACK_AS_FORE: &str = "\x1b[38;2;17;34;51m";
const B: &str = "\x1b[38;2;221;238;255m";
const B_BACK: &str = "\x1b[48;2;68;85;102m";
const B_BACK_AS_FORE: &str = "\x1b[38;2;68;85;102m";
const RESET: &str = "\x1b[49m\x1b[39m";

/// An item that renders its `text`, if it has one.
fn a(extra: Value) -> Value {
    item("A", "hex:AABBCC", extra)
}

fn b(extra: Value) -> Value {
    item("B", "hex:DDEEFF", extra)
}

fn item(text: &str, color: &str, extra: Value) -> Value {
    let mut item = json!({"type": "x", "text": text, "color": color});
    let fields = item.as_object_mut().unwrap();
    fields.extend(extra.as_object().unwrap().clone());
    item
}

fn empty(extra: Value) -> Value {
    item("", "white", extra)
}

fn flex() -> Value {
    json!({"type": "flex-separator"})
}

fn separator() -> Value {
    json!({"type": "separator"})
}

/// Renders lines of items, and the position after each.
fn render(
    lines: Value,
    powerline: Value,
    settings: Value,
    terminal_columns: Option<usize>,
) -> Vec<(String, Position)> {
    let texts: Vec<Vec<Option<String>>> = lines
        .as_array()
        .unwrap()
        .iter()
        .map(|line| {
            let items = line.as_array().unwrap().iter();
            let texts = items.map(|item| item["text"].as_str().unwrap_or_default());
            texts
                .map(|text| (!text.is_empty()).then(|| text.to_owned()))
                .collect()
        })
        .collect();
    let mut all = json!({"version": 4, "colorLevel": 3, "lines": lines});
    let fields = all.as_object_mut().unwrap();
    fields.extend(settings.as_object().unwrap().clone());
    let mut config = json!({"enabled": true, "separators": [">"]});
    let config_fields = config.as_object_mut().unwrap();
    config_fields.extend(powerline.as_object().unwrap().clone());
    fields.insert("powerline".into(), config);

    let settings = Settings::parse(&all.to_string()).unwrap();
    let powerline = Powerline::new(&settings, &texts, terminal_columns);
    let mut position = Position::default();
    (0..settings.lines.len())
        .map(|index| {
            let (line, next) = powerline.render_line(index, position);
            position = next;
            (line, position)
        })
        .collect()
}

/// One line in a terminal of unknown width.
fn render_one(line: Value, powerline: Value) -> String {
    render(json!([line]), powerline, json!({}), None)
        .remove(0)
        .0
}

/// The lines without colors.
fn plain(lines: Value, powerline: Value, terminal_columns: Option<usize>) -> Vec<String> {
    let settings = json!({"colorLevel": 0});
    render(lines, powerline, settings, terminal_columns)
        .into_iter()
        .map(|(line, _)| {
            let mut parts = line.split("\x1b[");
            let first = parts.next().unwrap().to_owned();
            first
                + &parts
                    .map(|part| part.split_once('m').unwrap().1)
                    .collect::<String>()
        })
        .collect()
}

#[test]
fn colors_a_separator_by_the_blocks_around_it() {
    let (left, right) = (Some("hex:112233"), Some("hex:445566"));
    let both = "\x1b[39m\x1b[49m";
    for (inverted, backgrounds, expected) in [
        (
            false,
            (left, right),
            format!("{A_BACK_AS_FORE}{B_BACK}>{both}"),
        ),
        (false, (left, left), format!("{A}{A_BACK}>{both}")),
        (false, (left, None), format!("{A_BACK_AS_FORE}>\x1b[39m")),
        (false, (None, right), format!("{B_BACK_AS_FORE}>\x1b[39m")),
        (false, (None, None), ">".into()),
        (
            true,
            (left, right),
            format!("{B_BACK_AS_FORE}{A_BACK}>{both}"),
        ),
        (true, (left, left), format!("{B}{A_BACK}>{both}")),
        (true, (left, None), format!("{A_BACK_AS_FORE}>\x1b[39m")),
        (true, (None, right), format!("{B_BACK_AS_FORE}>\x1b[39m")),
        (true, (None, None), ">".into()),
    ] {
        let line = json!([
            a(json!({"backgroundColor": backgrounds.0.unwrap_or_default()})),
            b(json!({"backgroundColor": backgrounds.1.unwrap_or_default()}))
        ]);
        let rendered = render_one(line, json!({"separatorInvertBackground": [inverted]}));
        let start = rendered.find(RESET).unwrap() + RESET.len();
        let rest = &rendered[start..];
        assert!(
            rest.starts_with(&format!("{expected}{B}")),
            "{inverted} {backgrounds:?}: {rest:?}"
        );
    }
}

#[test]
fn leaves_caps_uncolored_without_a_background() {
    let caps = json!({"startCaps": ["["], "endCaps": ["]"]});
    let line = json!([a(json!({})), flex(), b(json!({}))]);
    assert_eq!(
        render_one(line, caps),
        format!("[{A}A{RESET}] [{B}B{RESET}]")
    );
}

#[test]
fn ends_bold_and_dim_where_the_block_ends() {
    let bold = json!({"bold": true});
    let line = json!([a(bold.clone()), flex(), b(json!({}))]);
    assert_eq!(
        render_one(line, json!({})),
        format!("\x1b[1m{A}A{RESET}\x1b[22m {B}B{RESET}")
    );
    assert_eq!(
        render_one(json!([a(bold)]), json!({"endCaps": ["]"]})),
        format!("\x1b[1m{A}A{RESET}]\x1b[22m")
    );
    let line = json!([a(json!({"bold": true, "dim": true})), b(json!({}))]);
    assert_eq!(
        render_one(line, json!({})),
        format!("\x1b[1m\x1b[2m{A}A{RESET}\x1b[22;1m>\x1b[22m{B}B{RESET}")
    );
    let line = json!([a(json!({"dim": "parens", "text": "A (1)"}))]);
    assert_eq!(
        render_one(line, json!({})),
        format!("{A}A \x1b[2m(1)\x1b[22m{RESET}")
    );
}

#[test]
fn merges_across_an_empty_widget_only_if_it_is_merged_too() {
    let line = |merge: bool| {
        json!([
            a(json!({"merge": true})),
            empty(json!({"merge": merge})),
            b(json!({}))
        ])
    };
    assert_eq!(
        render_one(line(true), json!({})),
        format!("{A}A{RESET}{B}B{RESET}")
    );
    let unmerged = json!([a(json!({})), empty(json!({})), b(json!({}))]);
    for powerline in [json!({}), json!({"theme": "nord-aurora"})] {
        assert_eq!(
            render_one(line(false), powerline.clone()),
            render_one(unmerged.clone(), powerline)
        );
    }
}

#[test]
fn drops_the_padding_inside_a_merge_without_padding() {
    let tight = json!({"merge": "no-padding"});
    for (side, line, expected) in [
        ("both", json!([a(tight.clone()), b(json!({}))]), ".AB."),
        ("left", json!([a(tight.clone()), b(json!({}))]), ".AB"),
        ("right", json!([a(tight.clone()), b(json!({}))]), "AB."),
        (
            "both",
            json!([a(json!({"merge": true})), b(json!({}))]),
            ".A..B.",
        ),
        ("both", json!([a(tight.clone()), empty(json!({}))]), ".A."),
        (
            "both",
            json!([a(tight.clone()), flex(), b(json!({}))]),
            ".A. .B.",
        ),
        (
            "both",
            json!([a(tight), separator(), b(json!({}))]),
            ".A.>.B.",
        ),
    ] {
        let settings = json!({"colorLevel": 0, "defaultPadding": ".", "defaultPaddingSide": side});
        let (rendered, _) = render(json!([line]), json!({}), settings, None).remove(0);
        assert_eq!(super::width::of(&rendered), expected.len());
        let text: String = rendered.replace("\x1b[49m\x1b[39m", "");
        assert_eq!(text, expected, "{side} {line}");
    }
}

#[test]
fn aligns_the_blocks_of_every_line() {
    let text = |text: &str, extra: Value| item(text, "white", extra);
    let none = || json!({});
    let merged = || json!({"merge": true});
    let excluded = || json!({"excludeFromAutoAlign": true});
    for (lines, expected) in [
        (
            json!([
                [text("A", merged()), text("B", none()), text("C", none())],
                [text("WIDE5", none()), text("D", none())]
            ]),
            ["AB   >C", "WIDE5>D"],
        ),
        (
            json!([
                [text("a", none()), text("y", excluded()), text("z", none())],
                [
                    text("AAA", none()),
                    text("BBB", none()),
                    text("CCC", none())
                ]
            ]),
            ["a  >y>z", "AAA>BBB>CCC"],
        ),
        // Only the first of merged widgets can be excluded
        (
            json!([
                [
                    text("a", merged()),
                    text("b", excluded()),
                    text("c", none())
                ],
                [text("AAA", none()), text("CCC", none())]
            ]),
            ["ab >c  ", "AAA>CCC"],
        ),
        (
            json!([
                [
                    text("a", json!({"merge": true, "excludeFromAutoAlign": true})),
                    text("LONG", none())
                ],
                [text("x", none()), text("y", none())]
            ]),
            ["aLONG", "x>y"],
        ),
        (
            json!([
                [text("中", none()), text("b", none())],
                [text("\u{1b}[31mabc\u{1b}[39m", none()), text("d", none())]
            ]),
            ["中 >b", "abc>d"],
        ),
    ] {
        assert_eq!(plain(lines, json!({"autoAlign": true}), None), expected);
    }
}

#[test]
fn fills_the_terminal_with_the_space_of_flex_separators() {
    let left = || a(json!({"text": "LEFT"}));
    let right = || b(json!({"text": "RIGHT"}));
    let caps = json!({"startCaps": ["<", "[", "{"], "endCaps": [">", "]", "}"]});
    for (line, columns, expected) in [
        (
            json!([left(), flex(), right()]),
            Some(25),
            "<LEFT>       [RIGHT]",
        ),
        (
            json!([left(), empty(json!({})), flex(), right()]),
            Some(25),
            "<LEFT>       [RIGHT]",
        ),
        (
            json!([left(), flex(), flex(), right()]),
            Some(25),
            "<LEFT>       [RIGHT]",
        ),
        (
            json!([left(), flex(), right(), flex(), left()]),
            Some(27),
            "<LEFT>  [RIGHT] {LEFT}",
        ),
        (json!([flex(), right()]), Some(15), "   <RIGHT>"),
        (json!([right(), flex()]), Some(15), "<RIGHT>   "),
        (json!([left(), flex(), right()]), None, "<LEFT> [RIGHT]"),
        (json!([left(), flex(), right()]), Some(15), "<LEFT>[..."),
        (json!([left(), flex(), right()]), Some(5), ""),
        (json!([left(), flex(), right()]), Some(3), ""),
        (json!([flex()]), Some(15), ""),
    ] {
        assert_eq!(
            plain(json!([line]), caps.clone(), columns),
            [expected],
            "{line} in {columns:?}"
        );
    }
}

#[test]
fn takes_separators_caps_and_colors_in_turn_over_the_lines() {
    let powerline = json!({
        "separators": ["1", "2"], "startCaps": ["<", "[", "{"], "endCaps": [">", "]"],
        "theme": "nord", "continueThemeAcrossLines": true
    });
    let lines = json!([
        [a(json!({})), empty(json!({})), b(json!({}))],
        [
            a(json!({})),
            b(json!({})),
            a(json!({})),
            flex(),
            b(json!({"merge": true})),
            a(json!({}))
        ],
        [a(json!({}))]
    ]);
    assert_eq!(
        plain(lines.clone(), powerline.clone(), None),
        ["<A1B>", "[A2B1A] {BA>", "<A]"]
    );
    let position = |separators, colors, segments| Position {
        separators,
        colors,
        segments,
    };
    let positions = render(lines.clone(), powerline, json!({}), None).into_iter();
    let positions: Vec<_> = positions.map(|(_, position)| position).collect();
    assert_eq!(
        positions,
        [position(1, 2, 1), position(3, 6, 3), position(3, 7, 4)]
    );

    for (continues, background) in [
        (true, "\x1b[48;2;76;86;106m"),
        (false, "\x1b[48;2;136;192;208m"),
    ] {
        let powerline = json!({"theme": "nord", "continueThemeAcrossLines": continues});
        let rendered = render(lines.clone(), powerline, json!({}), None);
        assert!(rendered[2].0.contains(background), "{continues}");
    }
}

#[test]
fn counts_separators_and_colors_of_merged_widgets_once() {
    let item = || a(json!({}));
    let merged = || a(json!({"merge": true}));
    for (line, separators, colors) in [
        (json!([]), 0, 0),
        (json!([item()]), 0, 1),
        (json!([merged(), item(), item()]), 1, 2),
        (json!([item(), flex(), item()]), 0, 2),
        (json!([item(), item(), flex(), item(), item()]), 2, 4),
        (json!([item(), separator(), item()]), 1, 2),
        (json!([merged(), separator(), item()]), 1, 2),
        (
            json!([merged(), empty(json!({"merge": true})), item()]),
            0,
            1,
        ),
        (json!([merged(), empty(json!({})), item()]), 1, 2),
        (json!([merged()]), 0, 1),
    ] {
        let (_, position) = render(json!([line]), json!({}), json!({}), None).remove(0);
        assert_eq!(
            (position.separators, position.colors),
            (separators, colors),
            "{line}"
        );
    }
}

#[test]
fn turns_a_background_name_into_a_foreground_name() {
    for (background, foreground) in [
        ("bgRed", "red"),
        ("bgBrightRed", "brightRed"),
        ("bgBrightRED", "brightRed"),
        ("bg", ""),
        ("red", "red"),
        ("hex:112233", "hex:112233"),
        ("ansi256:5", "ansi256:5"),
    ] {
        assert_eq!(to_foreground(background), foreground);
    }
}
