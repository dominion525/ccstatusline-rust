//! The configuration screen of the status line.

mod styled_line;

use std::io::IsTerminal;
use std::process::ExitCode;

use ccstatusline_rust::settings::Settings;
use ccstatusline_rust::settings_file::{self, Loaded};
use ccstatusline_rust::{preview, width};
use iocraft::prelude::*;

use styled_line::StyledLine;

const INDENT: usize = 2;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let path = settings_file::path_from_args()?;
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("The configuration screen needs a terminal".into());
    }
    let Loaded {
        settings,
        is_fallback,
        ..
    } = settings_file::load(&path).map_err(|error| error.to_string())?;
    let mut screen = element!(App(settings: &settings, is_fallback));
    futures::executor::block_on(screen.render_loop().fullscreen().disable_mouse_capture())
        .map_err(|error| format!("Failed to draw the screen: {error}"))
}

#[derive(Default, Props)]
struct AppProps<'a> {
    settings: Option<&'a Settings>,
    /// Whether these are the defaults because the file is invalid.
    is_fallback: bool,
}

#[component]
fn App<'a>(props: &AppProps<'a>, mut hooks: Hooks) -> impl Into<AnyElement<'a>> {
    let system = hooks.use_context_mut::<SystemContext>();
    let (columns, _) = hooks.use_terminal_size();
    let mut should_exit = hooks.use_state(|| false);
    hooks.use_terminal_events(move |event| {
        if let TerminalEvent::Key(KeyEvent { code, kind, .. }) = event
            && kind != KeyEventKind::Release
            && matches!(code, KeyCode::Char('q') | KeyCode::Esc)
        {
            should_exit.set(true);
        }
    });
    if should_exit.get() {
        system.exit();
    }

    let lines = props
        .settings
        .map(|settings| preview::lines(settings, columns.into()))
        .unwrap_or_default();
    element! {
        View(flex_direction: FlexDirection::Column, width: columns) {
            Text(content: "ccstatusline-rust Configuration", weight: Weight::Bold)
            #(props.is_fallback.then(|| element! {
                Text(content: "⚠ invalid config, showing the defaults", color: Color::Red)
            }))
            View(border_style: BorderStyle::Round, border_color: Color::DarkGrey, padding_left: 1) {
                Text(content: "> Preview")
            }
            #(lines.into_iter().map(|line| element! {
                View(padding_left: INDENT as u16) {
                    StyledLine(content: width::truncate(&line, usize::from(columns).saturating_sub(INDENT)))
                }
            }))
            View(margin_top: 1) {
                Text(content: "q or Esc to exit", weight: Weight::Light)
            }
        }
    }
}
