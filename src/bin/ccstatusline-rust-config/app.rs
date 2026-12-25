//! Draws the editor and passes it the keys.

use std::sync::Mutex;
use std::thread;

use ccstatusline_rust::settings::Settings;
use ccstatusline_rust::{preview, width};
use futures::channel::oneshot;
use iocraft::prelude::*;
use serde_json::Value;

use crate::editor::{Editor, FLASH_DURATION, Screen};
use crate::main_menu;
use crate::styled_line::StyledLine;

const INDENT: usize = 2;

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
    hooks.use_terminal_events(move |event| {
        let TerminalEvent::Key(key) = event else {
            return;
        };
        if key.kind == KeyEventKind::Release {
            return;
        }
        let mut editor = editor.write();
        let shown_at = |editor: &Editor| editor.flash.as_ref().map(|flash| flash.shown_at);
        let before = shown_at(&editor);
        editor.press(&key);
        let after = shown_at(&editor);
        if after.is_some() && after != before {
            expire_flash(());
        }
    });

    let editor = editor.read();
    if editor.should_exit {
        system.exit();
    }
    view(&editor, columns, rows)
}

fn view(editor: &Editor, columns: u16, rows: u16) -> AnyElement<'static> {
    let mut title =
        vec![MixedTextContent::new("ccstatusline-rust Configuration").weight(Weight::Bold)];
    title.extend(editor.flash.as_ref().map(|flash| {
        MixedTextContent::new(format!("  {}", flash.text))
            .weight(Weight::Bold)
            .color(flash.color)
    }));
    let warning = editor.warning();
    let path = (editor.has_custom_path()).then(|| format!("Config: {}", editor.path.display()));
    let screen = match &editor.screen {
        Screen::Main => main_menu::view(editor.has_changes(), editor.main_choice),
        Screen::TerminalOptions(screen) => screen.view(&editor.settings),
        Screen::Question(question, _) => question.view(),
        Screen::Notice(notice, _) => notice.view(),
    };
    // A canvas higher than the terminal would scroll it, and iocraft redraws
    // single rows as if it hadn't
    element! {
        View(flex_direction: FlexDirection::Column, width: columns, max_height: rows, overflow: Overflow::Hidden) {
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
            #(preview(&editor.settings, columns.into()))
            View(margin_top: 1) {
                #(screen)
            }
        }
    }
    .into()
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
