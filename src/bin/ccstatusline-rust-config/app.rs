//! Draws the editor and passes it the keys.

use std::sync::Mutex;
use std::thread;

use ccstatusline_rust::settings::Settings;
use ccstatusline_rust::{preview, width};
use futures::channel::oneshot;
use iocraft::prelude::*;
use serde_json::Value;

use crate::editor::{Editor, FLASH_DURATION, Screen};
use crate::styled_line::StyledLine;
use crate::{fonts, main_menu, menu};

const INDENT: usize = 2;

/// The rows that the screen below the preview gets even if they cover that.
const MIN_SCREEN_ROWS: usize = 10;

/// The rows to show below the highlighted one.
const ROWS_BELOW: usize = 2;

#[derive(Default, Props)]
pub struct AppProps {
    /// Taken when the app starts.
    pub editor: Mutex<Option<Editor>>,
}

#[component]
pub fn App(props: &AppProps, mut hooks: Hooks) -> impl Into<AnyElement<'static>> {
    let system = hooks.use_context_mut::<SystemContext>();
    let (columns, rows) = hooks.use_terminal_size();
    let mut editor = hooks.use_state(|| {
        let mut editor = props.editor.lock().expect("no panic with the editor");
        editor.take().expect("an editor")
    });
    let expire_flash = hooks.use_async_handler(move |()| async move {
        let (sender, receiver) = oneshot::channel();
        thread::spawn(move || {
            thread::sleep(FLASH_DURATION);
            let _ = sender.send(());
        });
        let _ = receiver.await;
        editor.write().expire_flash();
    });
    let install_fonts = hooks.use_async_handler(move |()| async move {
        let system = editor.read().system;
        let (sender, receiver) = oneshot::channel();
        thread::spawn(move || {
            let _ = sender.send(fonts::install(system));
        });
        if let Ok(result) = receiver.await {
            editor.write().finish_font_install(result);
        }
    });
    hooks.use_terminal_events(move |event| {
        let is_input = match &event {
            TerminalEvent::Key(key) => key.kind != KeyEventKind::Release,
            event => matches!(event, TerminalEvent::BracketedPaste(_)),
        };
        if !is_input {
            return;
        }
        let mut editor = editor.write();
        let shown_at = |editor: &Editor| editor.flash.as_ref().map(|flash| flash.shown_at);
        let before = shown_at(&editor);
        let was_installing = editor.is_installing_fonts();
        editor.size = (columns.into(), rows.into());
        match event {
            TerminalEvent::Key(key) => editor.press(&key),
            TerminalEvent::BracketedPaste(text) => editor.paste(&text),
            _ => {}
        }
        let after = shown_at(&editor);
        if after.is_some() && after != before {
            expire_flash(());
        }
        if editor.is_installing_fonts() && !was_installing {
            install_fonts(());
        }
    });

    let editor = editor.read();
    if editor.should_exit {
        system.exit();
    }
    view(&editor, columns, rows)
}

/// Shown beside the title, which it fills to exactly 80 columns.
const CREDIT: &str = "by dominion525, based on sirmalloc/ccstatusline";

fn view(editor: &Editor, columns: u16, rows: u16) -> AnyElement<'static> {
    if let Screen::ImportPreview(screen) = &editor.screen
        && screen.is_confirming()
    {
        return screen.view_confirming(&editor.settings, (columns.into(), rows.into()));
    }
    let mut title =
        vec![MixedTextContent::new("ccstatusline-rust Configuration").weight(Weight::Bold)];
    title.push(match &editor.flash {
        Some(flash) => MixedTextContent::new(format!("  {}", flash.text))
            .weight(Weight::Bold)
            .color(flash.color),
        None => MixedTextContent::new(format!("  {CREDIT}")).weight(Weight::Light),
    });
    let warning = editor.warning();
    let path = (editor.has_custom_path()).then(|| format!("Config: {}", editor.path.display()));
    let previewed = editor.previewed();
    let mut top: AnyElement = element! {
        View(flex_direction: FlexDirection::Column, width: columns, padding_bottom: 1, flex_shrink: 0.0) {
            MixedText(contents: title)
            #(warning.map(|(text, color)| element!(Text(content: text, color))))
            #(path.map(|path| element!(Text(content: path, weight: Weight::Light))))
            View(margin_top: 1, border_style: BorderStyle::Round, border_color: Color::DarkGrey, padding_left: 1) {
                MixedText(contents: vec![
                    MixedTextContent::new(">"),
                    MixedTextContent::new(" Preview  (ctrl+s to save configuration at any time)")
                        .weight(Weight::Light),
                ])
            }
            #(preview(previewed.as_ref().unwrap_or(&editor.settings), columns.into()))
        }
    }
    .into();

    let (_, top_rows) = top.measure(Some(columns.into()));
    let mut screen = match &editor.screen {
        Screen::Main => main_menu::view(
            editor.has_changes(),
            editor.is_installed,
            editor.main_choice,
        ),
        Screen::Lines(screen) => screen.view(&editor.settings),
        Screen::Items(screen) => {
            let rows = free_rows(rows.into(), top_rows);
            screen.view(&editor.settings, columns.into(), rows)
        }
        Screen::Colors(screen) => screen.view(&editor.settings, columns.into()),
        Screen::TerminalOptions(screen) => screen.view(&editor.settings),
        Screen::GlobalOverrides(screen) => screen.view(&editor.settings),
        Screen::StatusLine(screen) => screen.view(&editor.settings),
        Screen::Powerline(screen) => screen.view(&editor.settings),
        Screen::Path(screen) => screen.view(),
        Screen::ImportPreview(screen) => screen.view(&editor.settings),
        Screen::Question(question, _) => question.view(),
        Screen::Notice(notice, _) => notice.view(),
    };

    // A canvas higher than the terminal would scroll it, and iocraft redraws
    // single rows as if it hadn't
    let drawn_screen = screen.render(Some(columns.into()));
    let part = visible_part(
        usize::from(rows),
        top_rows,
        drawn_screen.height(),
        menu::highlighted_row(&drawn_screen).unwrap_or(0),
    );
    element! {
        View(flex_direction: FlexDirection::Column, width: columns) {
            View(max_height: part.top_rows as u32, overflow: Overflow::Hidden) {
                #(top)
            }
            View(height: part.screen_rows as u32, overflow: Overflow::Hidden) {
                View(margin_top: -(part.first_screen_row as i32), width: columns, flex_shrink: 0.0) {
                    #(screen)
                }
            }
        }
    }
    .into()
}

/// The rows for the screen below the preview.
fn free_rows(rows: usize, top_rows: usize) -> usize {
    (rows.saturating_sub(top_rows))
        .max(MIN_SCREEN_ROWS)
        .min(rows)
}

#[derive(Debug, PartialEq)]
struct VisiblePart {
    top_rows: usize,
    first_screen_row: usize,
    screen_rows: usize,
}

/// What fits in the terminal, with the highlighted row of the screen.
fn visible_part(
    rows: usize,
    top_rows: usize,
    screen_rows: usize,
    highlighted: usize,
) -> VisiblePart {
    let visible = screen_rows.min(free_rows(rows, top_rows));
    let first = (highlighted + ROWS_BELOW + 1).saturating_sub(visible);
    VisiblePart {
        top_rows: top_rows.min(rows - visible),
        // Not past the end, and never past the highlighted row
        first_screen_row: first.min(screen_rows - visible).min(highlighted),
        screen_rows: visible,
    }
}

fn preview(settings: &Value, columns: usize) -> Vec<AnyElement<'static>> {
    let settings = match Settings::from_value(settings.clone()) {
        Ok(settings) => settings,
        // The status line fails with the same message
        Err(error) => {
            return vec![element!(Text(content: error.to_string(), color: Color::Red)).into()];
        }
    };
    let lines = preview::lines(&settings, columns).into_iter();
    lines
        .map(|line| {
            let content = width::truncate(&line, columns.saturating_sub(INDENT));
            element!(View(padding_left: INDENT as u16) { StyledLine(content) }).into()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_highlighted_row() {
        let part = |rows, highlighted| {
            let part = visible_part(rows, 9, 20, highlighted);
            (part.top_rows, part.first_screen_row, part.screen_rows)
        };
        // All of it
        assert_eq!(part(40, 19), (9, 0, 20));
        assert_eq!(part(29, 19), (9, 0, 20));
        // Below the preview
        assert_eq!(part(24, 2), (9, 0, 15));
        assert_eq!(part(24, 12), (9, 0, 15));
        assert_eq!(part(24, 13), (9, 1, 15));
        assert_eq!(part(24, 19), (9, 5, 15));
        // Over the preview
        assert_eq!(part(14, 15), (4, 8, 10));
        assert_eq!(part(1, 15), (0, 15, 1));
        assert_eq!(part(0, 0), (0, 0, 0));
    }
}
