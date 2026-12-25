//! What can be set of a widget besides what all of them have: the keys for it,
//! and what the list of widgets says of it. Items are those of the settings
//! being edited.

use ccstatusline_rust::js;
use serde_json::Value;

use crate::catalog;
use crate::item_editor::{self, NumberPart, Part, TextPart};
use crate::metadata::{
    self, cycle, get, is_on, next_of, one_of, remove, set, toggle, toggle_present,
};

pub struct Key {
    pub key: char,
    pub label: &'static str,
    pub effect: Effect,
}

pub enum Effect {
    Change(fn(&mut Value)),
    /// Opens an editor.
    Edit(Part),
}

fn key(key: char, label: &'static str, change: fn(&mut Value)) -> Key {
    Key {
        key,
        label,
        effect: Effect::Change(change),
    }
}

fn edit(key: char, label: &'static str, part: Part) -> Key {
    Key {
        key,
        label,
        effect: Effect::Edit(part),
    }
}

/// The first is that it shows no bar.
const BARS: [&str; 6] = [
    "time",
    "progress",
    "progress-short",
    "slider",
    "slider-only",
    "line",
];
const CONTEXT_BARS: [&str; 5] = [
    "progress-short",
    "progress",
    "slider",
    "slider-only",
    "line",
];
const PERCENTAGE_BARS: [&str; 4] = ["none", "slider", "slider-only", "line"];

const BRACKETS: [&str; 5] = ["", "()", "[]", "{}", "<>"];
const CONFLICTS_AT_ZERO: [&str; 2] = ["count", "clean"];
const DIRECTORY_LINKS: [&str; 5] = ["", "file", "vscode", "cursor", "zed"];
const EDITOR_LINKS: [&str; 4] = ["", "vscode", "cursor", "zed"];
const METRICS: [&str; 5] = ["count", "auto", "manual", "unknown", "reclaimed"];
const SKILL_VIEWS: [&str; 3] = ["current", "count", "list"];

/// What a widget of the usage limits shows. The widgets share their options.
#[derive(Clone, Copy, PartialEq)]
enum Usage {
    Percentage {
        has_time_cursor: bool,
    },
    Forecast,
    /// How long until a limit is hit.
    LimitTimer,
    BlockTimer,
    ResetTimer,
    WeeklyResetTimer,
}

fn usage(kind: &str) -> Option<Usage> {
    Some(match kind {
        "session-usage"
        | "weekly-usage"
        | "weekly-sonnet-usage"
        | "weekly-opus-usage"
        | "fable-weekly-usage" => Usage::Percentage {
            has_time_cursor: true,
        },
        "extra-usage-utilization" | "spend-limit-usage" => Usage::Percentage {
            has_time_cursor: false,
        },
        "block-forecast" => Usage::Forecast,
        "block-limit-timer" | "weekly-limit-timer" | "fable-weekly-limit-timer" => {
            Usage::LimitTimer
        }
        "block-timer" => Usage::BlockTimer,
        "reset-timer" => Usage::ResetTimer,
        "weekly-reset-timer" => Usage::WeeklyResetTimer,
        _ => return None,
    })
}

fn kind(item: &Value) -> &str {
    item["type"].as_str().unwrap_or_default()
}

/// The keys that do something for the item now.
pub fn keys(item: &Value) -> Vec<Key> {
    let Some(entry) = catalog::get(kind(item)) else {
        return vec![];
    };
    let mut keys = own_keys(item);
    if !entry.glyphs.is_empty() && shows_glyphs(item) {
        keys.push(edit('g', "(g)lyph", Part::Glyphs));
    }
    if entry.supports_number_format {
        keys.push(key('.', "(.) precision", cycle_number_style));
    }
    if !entry.hideable.is_empty() {
        keys.push(edit('h', "(h)ide…", Part::Hidden));
    }
    if item["rawValue"] != true && default_label(item).is_some() {
        keys.push(edit('e', "(e)dit label…", Part::Text(TextPart::Label)));
    }
    keys
}

/// Whether the glyphs that can be changed are in what it shows now.
fn shows_glyphs(item: &Value) -> bool {
    match kind(item) {
        "remote-control-status" => has_icon(item) && is_on(item, "nerdFont"),
        "compaction-counter" => one_of(item, "metric", &METRICS) == METRICS[0],
        _ => true,
    }
}

/// What is before the value, unless the item says otherwise.
pub fn default_label(item: &Value) -> Option<String> {
    let kind = kind(item);
    let label = catalog::get(kind)?.label.as_deref();
    let label = match kind {
        "context-percentage" | "context-percentage-usable" if is_on(item, "inverse") => {
            return Some(label?.replace("Used", "Left"));
        }
        "block-timer" | "reset-timer" | "weekly-reset-timer" if has_bar(item) => {
            return Some(label?.replace(':', ""));
        }
        "remote-control-status" if format(item).starts_with("label-") => Some("remote "),
        _ => label,
    };
    label.map(str::to_owned)
}

/// For a widget of the usage limits.
fn has_bar(item: &Value) -> bool {
    one_of(item, "display", &BARS) != BARS[0]
}

fn own_keys(item: &Value) -> Vec<Key> {
    let kind = kind(item);
    let max_width = || edit('w', "(w)idth", Part::Number(NumberPart::MaxWidth));
    if let Some(usage) = usage(kind) {
        return usage_keys(item, usage);
    }
    match kind {
        "git-branch" => vec![
            key('l', "(l)ink to repo", toggle_branch_link),
            key('f', "(f)ish style", |item| {
                toggle_present(item, "fishStyle")
            }),
            max_width(),
        ],
        "git-worktree" => vec![key('f', "(f)ish style", |item| {
            toggle_present(item, "fishStyle");
        })],
        "git-root-dir" => vec![
            key('l', "(l)ink to IDE", |item| {
                let next = EDITOR_LINKS
                    .iter()
                    .position(|editor| *editor == editor_link(item));
                let next = next.map_or(0, |index| index + 1) % EDITOR_LINKS.len();
                remove(item, &["linkToIDE", "linkToCursor"]);
                if next > 0 {
                    set(item, "linkToIDE", EDITOR_LINKS[next]);
                }
            }),
            max_width(),
        ],
        "git-conflicts" => vec![key('z', "(z)ero conflicts display", |item| {
            cycle(item, "zeroDisplay", &CONFLICTS_AT_ZERO);
        })],
        "git-origin-owner"
        | "git-origin-repo"
        | "git-origin-owner-repo"
        | "git-upstream-owner"
        | "git-upstream-repo"
        | "git-upstream-owner-repo" => {
            let mut keys = vec![key('l', "(l)ink to repo", |item| {
                toggle(item, "linkToRepo")
            })];
            if kind == "git-origin-owner-repo" {
                keys.push(key('o', "(o)wner only when fork", |item| {
                    toggle(item, "ownerOnlyWhenFork");
                }));
            }
            keys
        }
        "current-working-dir" => vec![
            key('h', "(h)ome ~", |item| {
                toggle_present(item, "abbreviateHome");
                if is_on(item, "abbreviateHome") {
                    remove(item, &["fishStyle"]);
                }
            }),
            edit('s', "(s)egments", Part::Number(NumberPart::Segments)),
            key('f', "(f)ish style", |item| {
                toggle_present(item, "fishStyle");
                remove(item, &["segments"]);
                if is_on(item, "fishStyle") {
                    remove(item, &["abbreviateHome"]);
                }
            }),
            key('l', "(l)ink mode", |item| {
                cycle(item, "linkTo", &DIRECTORY_LINKS)
            }),
        ],
        "cache-hit-rate" | "cache-read" | "cache-write" => {
            vec![key('t', "(t)urn/session", |item| {
                toggle(item, "cacheScopeSession")
            })]
        }
        "context-percentage" | "context-percentage-usable" => vec![
            key('u', "(u)sed/remaining", |item| toggle(item, "inverse")),
            key('p', "(p)rogress toggle", |item| {
                cycle(item, "display", &PERCENTAGE_BARS);
            }),
        ],
        "context-bar" => vec![key('p', "(p)rogress toggle", |item| {
            set(item, "display", next_of(item, "display", &CONTEXT_BARS));
        })],
        "session-cost-rate" => {
            let label = match is_on(item, "clockTime") {
                true => "(t)ime: use active time",
                false => "(t)ime: use clock time",
            };
            vec![key('t', label, |item| toggle(item, "clockTime"))]
        }
        "extra-usage-daily-budget" => {
            let label = match is_on(item, "weekdaysOnly") {
                true => "(w) count weekends",
                false => "(w)eekdays only",
            };
            vec![key('w', label, |item| toggle(item, "weekdaysOnly"))]
        }
        "custom-text" => vec![edit('e', "(e)dit text", Part::Text(TextPart::Custom))],
        "custom-symbol" => vec![edit('e', "(e)dit symbol", Part::Symbol)],
        "custom-command" => vec![
            edit('e', "(e)dit cmd", Part::Text(TextPart::Command)),
            max_width(),
            edit('t', "(t)imeout", Part::Number(NumberPart::Timeout)),
            key('p', "(p)reserve colors", |item| {
                item["preserveColors"] = (item["preserveColors"] != true).into();
            }),
        ],
        "link" => vec![
            edit('u', "(u)rl", Part::Text(TextPart::Url)),
            edit('e', "(e)dit text", Part::Text(TextPart::Link)),
        ],
        "input-speed" | "output-speed" | "total-speed" => {
            vec![edit('w', "(w)indow", Part::Number(NumberPart::Window))]
        }
        "claude-status" => vec![
            key('h', "(h)istory toggle", |item| toggle(item, "history")),
            key('l', "(l)ink to status page", |item| {
                toggle(item, "linkToStatusPage")
            }),
        ],
        "skills" => {
            let mut keys = vec![key('v', "(v)iew: last/count/list", |item| {
                let next = next_of(item, "mode", &SKILL_VIEWS);
                if next != "list" {
                    remove(item, &["listLimit"]);
                }
                set(item, "mode", next);
            })];
            if one_of(item, "mode", &SKILL_VIEWS) == "list" {
                keys.push(edit('l', "(l)imit", Part::Number(NumberPart::Limit)));
            }
            keys
        }
        "thinking-effort" => {
            vec![
                key('b', "(b)rackets", |item| cycle(item, "brackets", &BRACKETS)),
                edit('l', "(l)evel colors", Part::LevelColors),
            ]
        }
        "cache-timer" => vec![
            key('t', "(t)tl", |item| match cache_ttl(item) {
                300 => set(item, "ttlSeconds", "3600"),
                _ => remove(item, &["ttlSeconds"]),
            }),
            key('s', "(s)hort time", |item| toggle(item, "compact")),
        ],
        "compaction-counter" => {
            let mut keys = vec![key('v', "(v)alue", |item| cycle(item, "metric", &METRICS))];
            // The rest is about the count
            if one_of(item, "metric", &METRICS) == METRICS[0] {
                keys.extend(format_keys(item));
                keys.push(key('s', "(s)plit by trigger", |item| {
                    toggle(item, "showTriggers")
                }));
                keys.push(key('t', "(t)okens reclaimed", |item| {
                    toggle(item, "showReclaimed");
                }));
            }
            keys
        }
        _ => format_keys(item),
    }
}

fn usage_keys(item: &Value, usage: Usage) -> Vec<Key> {
    let has_bar = has_bar(item);
    let is_inverted = is_on(item, "invert");
    let compact = key('s', "(s)hort time", |item| toggle(item, "compact"));
    let bars = key('p', "(p)rogress toggle", next_bar);
    let direction_label = match is_inverted {
        true => "(u) show used",
        false => "(u) show remaining",
    };
    let direction = key('u', direction_label, |item| toggle(item, "invert"));
    match usage {
        Usage::Percentage { has_time_cursor } => {
            let mut keys = vec![bars, direction];
            if has_time_cursor && has_bar {
                keys.push(key('t', "(t)ime cursor", |item| toggle(item, "cursor")));
            }
            return keys;
        }
        Usage::Forecast => return vec![direction],
        Usage::LimitTimer => return vec![compact],
        _ if has_bar => {
            return vec![
                bars,
                key('v', "in(v)ert fill", |item| toggle(item, "invert")),
            ];
        }
        _ => {}
    }
    let mut keys = vec![bars, compact];
    if usage == Usage::BlockTimer {
        return keys;
    }
    keys.push(key('t', "(t)imestamp", |item| toggle(item, "absolute")));
    let is_weekly = usage == Usage::WeeklyResetTimer;
    if is_on(item, "absolute") {
        keys.push(key('f', "12/24 (f)ormat", |item| toggle(item, "hour12")));
        if is_weekly {
            keys.push(key('w', "(w)eekday", |item| toggle(item, "weekday")));
        }
        keys.push(edit('z', "time(z)one", Part::TimeZone));
        keys.push(edit('l', "(l)ocale", Part::Locale));
    } else if is_weekly {
        keys.push(key('o', "(o)nly hours", |item| toggle(item, "hours")));
    }
    keys
}

/// Drops what has no effect with the next bar, or without one.
fn next_bar(item: &mut Value) {
    let next = next_of(item, "display", &BARS);
    let usage = usage(kind(item));
    let is_percentage = matches!(usage, Some(Usage::Percentage { .. }));
    remove(
        item,
        match usage {
            _ if next == BARS[0] && is_percentage => &["cursor"],
            _ if next == BARS[0] => &["invert", "cursor"],
            Some(Usage::BlockTimer) => &["compact"],
            Some(Usage::ResetTimer) => &["compact", "absolute"],
            Some(Usage::WeeklyResetTimer) => &["compact", "hours", "absolute"],
            _ => &[],
        },
    );
    set(item, "display", next);
}

/// How the widgets with a choice of formats show their value. The first is the
/// default.
fn formats(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "sandbox-status" => &["glyph", "text", "word"],
        "vim-mode" => &["icon-dash-letter", "icon-letter", "icon", "letter", "word"],
        "voice-status" => &["icon", "icon-text", "text", "word"],
        "fast-mode" => &["icon-text", "icon", "text", "word"],
        "remote-control-status" => &[
            "icon",
            "icon-text",
            "text",
            "word",
            "label-check",
            "label-mark",
        ],
        "compaction-counter" => &["icon-space-number", "text-and-number", "number"],
        _ => return None,
    })
}

fn format(item: &Value) -> &'static str {
    formats(kind(item)).map_or("", |formats| one_of(item, "format", formats))
}

/// Whether the format has an icon that a Nerd Font has too.
fn has_icon(item: &Value) -> bool {
    match format(item) {
        // Its raw value has no icon
        "icon-text" => item["rawValue"] != true,
        format => format == "glyph" || format.starts_with("icon"),
    }
}

fn format_keys(item: &Value) -> Vec<Key> {
    let mut keys = vec![];
    if formats(kind(item)).is_some() {
        keys.push(key('f', "(f)ormat", |item| {
            cycle(item, "format", formats(kind(item)).unwrap_or(&[""]));
            if !has_icon(item) {
                remove(item, &["nerdFont"]);
            }
        }));
        if has_icon(item) {
            keys.push(key('n', "(n)erd font", |item| {
                toggle_present(item, "nerdFont")
            }));
        }
    }
    keys
}

fn has_branch_link(item: &Value) -> bool {
    match get(item, "linkToRepo") {
        // An older name of it
        None => is_on(item, "linkToGitHub"),
        Some(link) => link == "true",
    }
}

fn toggle_branch_link(item: &mut Value) {
    let had_link = has_branch_link(item);
    remove(item, &["linkToRepo", "linkToGitHub"]);
    if !had_link {
        set(item, "linkToRepo", "true");
    }
}

fn editor_link(item: &Value) -> &'static str {
    match one_of(item, "linkToIDE", &EDITOR_LINKS) {
        // An older name of it
        "" if is_on(item, "linkToCursor") => "cursor",
        editor => editor,
    }
}

/// In seconds.
fn cache_ttl(item: &Value) -> i64 {
    let ttl = get(item, "ttlSeconds").and_then(js::parse_int);
    ttl.filter(|seconds| *seconds > 5).unwrap_or(300)
}

/// From all digits to `compact` to `whole`. A number of decimals stays.
fn cycle_number_style(item: &mut Value) {
    let next = match item["numberFormat"]["style"].as_str() {
        Some("compact") => Some("whole"),
        Some("whole") => None,
        _ => Some("compact"),
    };
    let decimals = item["numberFormat"].get("decimals").cloned();
    let mut format = serde_json::Map::new();
    format.extend(next.map(|style| ("style".to_owned(), style.into())));
    format.extend(decimals.map(|decimals| ("decimals".to_owned(), decimals)));
    if format.is_empty() {
        if let Some(item) = item.as_object_mut() {
            item.shift_remove("numberFormat");
        }
    } else {
        item["numberFormat"] = format.into();
    }
}

/// The widget's name, with the content of those that are for the user's own.
pub fn name(item: &Value) -> String {
    let name = catalog::get(kind(item)).map_or("", |entry| &entry.name);
    let text = |key: &str, default| item[key].as_str().unwrap_or(default).to_owned();
    let content = match kind(item) {
        "custom-text" => text("customText", "Empty"),
        "custom-symbol" => text("customSymbol", "?"),
        "custom-command" => shortened(&text("commandPath", "No command"), 20),
        "link" => {
            let (url, text) = link(item);
            let label = [text, url, "no url"]
                .into_iter()
                .find(|label| !label.is_empty());
            let icon = if item["rawValue"] == true {
                ""
            } else {
                "🔗 "
            };
            format!("{icon}{}", label.unwrap_or_default())
        }
        _ => return name.to_owned(),
    };
    format!("{name} ({content})")
}

/// The URL and the text of a link.
fn link(item: &Value) -> (&str, &str) {
    let text = |key| js::trim(get(item, key).unwrap_or_default());
    (text("url"), text("text"))
}

fn shortened(text: &str, max: usize) -> String {
    match text.chars().count() > max {
        true => text.chars().take(max - 3).chain("...".chars()).collect(),
        false => text.to_owned(),
    }
}

/// What the list says after the name about what is set.
pub fn states(item: &Value) -> String {
    let Some(entry) = catalog::get(kind(item)) else {
        return String::new();
    };
    let mut states = String::new();
    let own = own_states(item);
    if !own.is_empty() {
        states += &format!(" ({})", own.join(", "));
    }
    if let (true, Some(style @ ("compact" | "whole"))) = (
        entry.supports_number_format,
        item["numberFormat"]["style"].as_str(),
    ) {
        states += &format!(" ({style})");
    }
    let hidden = hidden_states(item);
    if !hidden.is_empty() {
        states += &format!(" (hide: {})", hidden.join(", "));
    }
    let has_label = default_label(item).is_some();
    if let (true, Some(label)) = (has_label && item["rawValue"] != true, get(item, "label")) {
        states += &format!(" (label: {})", Value::from(label));
    }
    states
}

/// The keys of the states in which the item is hidden.
pub fn hidden_states(item: &Value) -> Vec<&'static str> {
    let hidden = get(item, "hide").map(|keys| keys.split(',').map(js::trim).collect::<Vec<_>>());
    let states = catalog::get(kind(item)).map_or(&[][..], |entry| &entry.hideable);
    let is_hidden = |state: &&catalog::Hideable| match &hidden {
        Some(hidden) => hidden.contains(&state.key.as_str()),
        None => state.default_enabled,
    };
    states
        .iter()
        .filter(is_hidden)
        .map(|state| state.key.as_str())
        .collect()
}

fn own_states(item: &Value) -> Vec<String> {
    let kind = kind(item);
    if let Some(usage) = usage(kind) {
        return usage_states(item, usage);
    }
    let mut states: Vec<String> = Vec::new();
    let mut add = |is_shown: bool, state: &str| {
        if is_shown {
            states.push(state.to_owned());
        }
    };
    let has_width = matches!(item["maxWidth"].as_f64(), Some(width) if width != 0.0);
    let width = format!("max:{}", item["maxWidth"]);
    match kind {
        "git-branch" => {
            add(has_branch_link(item), "repo link");
            add(is_on(item, "fishStyle"), "fish-style");
            add(has_width, &width);
        }
        "git-worktree" => add(is_on(item, "fishStyle"), "fish-style"),
        "git-root-dir" => {
            let editor = editor_link(item);
            add(!editor.is_empty(), &format!("link-{editor}"));
            add(has_width, &width);
        }
        "git-conflicts" => {
            let at_zero = one_of(item, "zeroDisplay", &CONFLICTS_AT_ZERO);
            add(at_zero == "clean", "clean when zero");
        }
        "git-origin-owner"
        | "git-origin-repo"
        | "git-origin-owner-repo"
        | "git-upstream-owner"
        | "git-upstream-repo"
        | "git-upstream-owner-repo" => {
            add(is_on(item, "linkToRepo"), "link");
            let is_owner_only = is_on(item, "ownerOnlyWhenFork");
            add(
                kind == "git-origin-owner-repo" && is_owner_only,
                "owner only when fork",
            );
        }
        "current-working-dir" => {
            let segments = get(item, "segments").and_then(js::parse_int).unwrap_or(0);
            let is_fish_style = is_on(item, "fishStyle");
            add(is_on(item, "abbreviateHome"), "~");
            add(is_fish_style, "fish-style");
            add(
                !is_fish_style && segments > 0,
                &format!("segments: {segments}"),
            );
            let link = match one_of(item, "linkTo", &DIRECTORY_LINKS) {
                "vscode" => "VS Code",
                "cursor" => "Cursor",
                "zed" => "Zed",
                link => link,
            };
            add(!link.is_empty(), &format!("link: {link}"));
        }
        "cache-hit-rate" | "cache-read" | "cache-write" => {
            add(is_on(item, "cacheScopeSession"), "session");
        }
        "context-percentage" | "context-percentage-usable" => {
            let bar = bar_name(one_of(item, "display", &PERCENTAGE_BARS));
            add(is_on(item, "inverse"), "remaining");
            add(!bar.is_empty(), bar);
        }
        "context-bar" => {
            let bar = one_of(item, "display", &CONTEXT_BARS);
            add(bar != "progress", bar_name(bar));
        }
        "session-cost-rate" => add(
            true,
            match is_on(item, "clockTime") {
                true => "clock time",
                false => "active time",
            },
        ),
        "extra-usage-daily-budget" => add(is_on(item, "weekdaysOnly"), "weekdays"),
        "custom-command" => {
            let timeout = &item["timeout"];
            let is_default = matches!(timeout.as_f64(), None | Some(0.0 | 1000.0));
            add(has_width, &width);
            add(!is_default, &format!("timeout:{timeout}ms"));
            add(item["preserveColors"] == true, "preserve");
        }
        "link" => {
            let (url, text) = link(item);
            add(!text.is_empty() && !url.is_empty(), &shortened(url, 28));
        }
        "claude-status" => {
            add(is_on(item, "history"), "history");
            add(is_on(item, "linkToStatusPage"), "status link");
        }
        "skills" => {
            let view = one_of(item, "mode", &SKILL_VIEWS);
            let limit = item_editor::list_limit(item);
            add(view == "current", "last used");
            add(view == "count", "total count");
            add(view == "list", "unique list");
            add(view == "list" && limit > 0, &format!("limit: {limit}"));
        }
        "thinking-effort" => {
            let brackets = one_of(item, "brackets", &BRACKETS);
            add(!brackets.is_empty(), &format!("brackets {brackets}"));
            add(is_on(item, "levelColors"), "level colors");
        }
        "cache-timer" => {
            let ttl = cache_ttl(item);
            let shown = match ttl % 3600 {
                0 => format!("ttl {}h", ttl / 3600),
                _ => format!("ttl {}m", (ttl + 30) / 60),
            };
            add(ttl != 300, &shown);
            add(is_on(item, "compact"), "compact");
        }
        "input-speed" | "output-speed" | "total-speed" => match item_editor::window(item) {
            0 => add(true, "session avg"),
            seconds => add(true, &format!("{seconds}s window")),
        },
        _ => {
            let metric = match kind {
                "compaction-counter" => one_of(item, "metric", &METRICS),
                _ => METRICS[0],
            };
            if metric != METRICS[0] {
                add(true, &format!("{metric} value"));
            } else if formats(kind).is_some() {
                add(true, format(item));
                add(has_icon(item) && is_on(item, "nerdFont"), "nerd font");
                if kind == "compaction-counter" {
                    add(is_on(item, "showTriggers"), "trigger split");
                    add(is_on(item, "showReclaimed"), "reclaimed");
                }
            }
        }
    }
    states
}

fn bar_name(bar: &str) -> &'static str {
    match bar {
        "progress" => "long bar",
        "progress-short" => "medium bar",
        "slider" => "short bar",
        "slider-only" => "short bar only",
        "line" => "line bar",
        _ => "",
    }
}

fn usage_states(item: &Value, usage: Usage) -> Vec<String> {
    let mut states = Vec::new();
    // The item may still have the options of a widget it was before
    let has_bars = !matches!(usage, Usage::Forecast | Usage::LimitTimer);
    let bar = match has_bars {
        true => one_of(item, "display", &BARS),
        false => BARS[0],
    };
    let is_inverted = is_on(item, "invert");
    if bar != BARS[0] {
        states.push(bar_name(bar).to_owned());
    }
    match usage {
        Usage::Percentage { .. } | Usage::Forecast => {
            states.push(if is_inverted { "remaining" } else { "used" }.to_owned());
        }
        _ if has_bars && is_inverted => states.push("inverted".to_owned()),
        _ => {}
    }
    if let Usage::Percentage { has_time_cursor } = usage {
        if has_time_cursor && bar != BARS[0] && is_on(item, "cursor") {
            states.push("time cursor".to_owned());
        }
        return states;
    }

    let is_weekly = usage == Usage::WeeklyResetTimer;
    let shows_time = bar == BARS[0] || (!is_weekly && bar.starts_with("slider"));
    if usage == Usage::Forecast || !shows_time {
        return states;
    }
    let mut add = |is_shown: bool, state: &str| {
        if is_shown {
            states.push(state.to_owned());
        }
    };
    add(is_on(item, "compact"), "compact");
    if !matches!(usage, Usage::ResetTimer | Usage::WeeklyResetTimer) {
        return states;
    }
    if is_on(item, "absolute") {
        add(true, "date");
        add(is_on(item, "hour12"), "12hr");
        add(is_weekly && is_on(item, "weekday"), "weekday");
        for (key, name) in [("timezone", "tz"), ("locale", "locale")] {
            let value = metadata::get(item, key).unwrap_or_default();
            add(!value.is_empty(), &format!("{name}: {value}"));
        }
    } else {
        add(is_weekly && is_on(item, "hours"), "hours only");
    }
    states
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::Deserialize;

    use super::*;
    use crate::hide_list::HideList;
    use crate::item_editor::ItemEditor;

    #[derive(Deserialize)]
    struct Recorded {
        item: Value,
        /// What the list says of it.
        shown: String,
        /// The default label, where it can be changed.
        label: Option<String>,
        /// The labels of the keys.
        keys: Vec<String>,
        /// The item after each key.
        after: BTreeMap<char, Value>,
        /// The item after another state is hidden or shown.
        hidden: Vec<Value>,
    }

    #[test]
    fn does_what_the_original_does() {
        let recorded = include_str!("../../../tests/fixtures/widget_options.json");
        let recorded: Vec<Recorded> = serde_json::from_str(recorded).unwrap();
        assert!(recorded.len() > 1000);
        for Recorded {
            item,
            shown,
            label,
            keys,
            after,
            hidden,
        } in recorded
        {
            // The original says so of a cursor that this widget never shows
            let shown = match item["type"] == "spend-limit-usage" {
                true => shown.replace(", time cursor", ""),
                false => shown,
            };
            assert_eq!(name(&item) + &states(&item), shown, "{item}");
            let found = super::keys(&item);
            let labels: Vec<_> = found.iter().map(|key| key.label).collect();
            assert_eq!(labels, keys, "{item}");
            let default_label = default_label(&item).filter(|_| item["rawValue"] != true);
            assert_eq!(default_label, label, "{item}");
            let mut changed = BTreeMap::new();
            for Key { key, effect, .. } in found {
                if let Effect::Change(change) = effect {
                    let mut item = item.clone();
                    change(&mut item);
                    changed.insert(key, item);
                }
            }
            assert_eq!(changed, after, "{item}");
            for (index, hidden) in hidden.into_iter().enumerate() {
                let mut item = item.clone();
                let mut list = HideList::new(&item);
                list.toggle(index);
                list.apply(&mut item);
                assert_eq!(item, hidden);
            }
        }
    }

    #[test]
    fn does_nothing_for_widgets_it_does_not_know() {
        let item = serde_json::json!({"type": "from-the-future", "metadata": {"hide": "zero"}});
        assert!(keys(&item).is_empty());
        assert_eq!(states(&item), "");
    }
}
