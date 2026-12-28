//! The configuration screen of the status line.

mod app;
mod catalog;
mod choice_list;
mod color_menu;
mod colors;
mod dialog;
mod editor;
mod fonts;
mod fuzzy;
mod global_overrides;
mod glyph_list;
mod gradient_picker;
mod hide_list;
mod import_preview;
mod item_editor;
mod items;
mod level_colors;
mod lines;
mod main_menu;
mod menu;
mod metadata;
mod palette;
mod path_prompt;
mod picker;
mod powerline_setup;
mod separator_list;
mod status_line_menu;
mod styled_line;
mod terminal_options;
mod text_field;
mod text_input;
mod theme_list;
mod widget_options;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::sync::Mutex;

use ccstatusline_rust::VERSION;
use ccstatusline_rust::settings_file;
use ccstatusline_rust::system::RealSystem;
use iocraft::prelude::*;

use app::App;
use editor::Editor;

const HELP: &str = "\
Configuration screen for ccstatusline-rust

Usage: ccstatusline-rust-config [OPTIONS]

Options:
      --config <PATH>  Edit another settings file
  -h, --help           Show this help
  -V, --version        Show the version";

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
    let has_option = |option| std::env::args_os().skip(1).any(|arg| arg == option);
    let print = |text: &str| {
        writeln!(std::io::stdout(), "{text}")
            .map_err(|error| format!("Failed to write output: {error}"))
    };
    if has_option("--help") || has_option("-h") {
        return print(HELP);
    }
    if has_option("--version") || has_option("-V") {
        return print(&format!("ccstatusline-rust-config {VERSION}"));
    }
    let path = settings_file::path_from_args()?;
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("The configuration screen needs a terminal".into());
    }
    let editable = settings_file::load_to_edit(&path);
    let editor = Mutex::new(Some(Editor::new(path, editable, &RealSystem)));
    let mut screen = element!(App(editor));
    futures::executor::block_on(
        screen
            .render_loop()
            .fullscreen()
            .disable_mouse_capture()
            .enable_bracketed_paste(),
    )
    .map_err(|error| format!("Failed to draw the screen: {error}"))
}
