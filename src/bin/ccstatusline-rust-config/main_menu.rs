//! The screen that leads to the others.

use iocraft::prelude::*;

use crate::menu::{self, Entry, Row};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Choice {
    Lines,
    Colors,
    Powerline,
    TerminalOptions,
    GlobalOverrides,
    StatusLine,
    Export,
    Import,
    Installation,
    Save,
    Exit,
    StarOnGithub,
}

pub fn rows(has_changes: bool, is_installed: bool) -> Vec<Row<Choice>> {
    let mut rows =
        vec![
        Some(Entry::new(Choice::Lines, "📝 Edit Lines").described(
            "Configure any number of status lines with various widgets like model info, git \
             status, and token usage",
        )),
        Some(Entry::new(Choice::Colors, "🎨 Edit Colors").described(
            "Customize colors for each widget including foreground, background, and bold styling",
        )),
        Some(
            Entry::new(Choice::Powerline, "⚡ Powerline Setup")
                .described("Install Powerline fonts and set up separators, caps, and themes for your status line"),
        ),
        None,
        Some(
            Entry::new(Choice::TerminalOptions, "💻 Terminal Options")
                .described("Configure terminal-specific settings for optimal display"),
        ),
        Some(Entry::new(Choice::GlobalOverrides, "🌐 Global Overrides").described(
            "Set global padding, separators, and color overrides that apply to all widgets",
        )),
        Some(Entry::new(Choice::StatusLine, "🔧 Configure Status Line").described(
            "Set ccstatusline's cache TTLs, and Claude Code's refresh interval once ccstatusline is \
             installed",
        )),
        None,
        Some(
            Entry::new(Choice::Export, "📤 Export Config").described(
                "Save your current configuration to a JSON file for backup or sharing",
            ),
        ),
        Some(
            Entry::new(Choice::Import, "📥 Import Config")
                .described("Load configuration from a previously exported JSON file"),
        ),
        None,
        Some(match is_installed {
            true => Entry::new(Choice::Installation, "🔌 Uninstall from Claude Code")
                .described("Remove ccstatusline-rust from your Claude Code settings"),
            false => Entry::new(Choice::Installation, "📦 Install to Claude Code")
                .described("Add ccstatusline-rust to your Claude Code settings for automatic status line rendering"),
        }),
        None,
    ];
    if has_changes {
        rows.extend([
            Some(
                Entry::new(Choice::Save, "💾 Save & Exit")
                    .described("Save all changes and exit the configuration tool"),
            ),
            Some(
                Entry::new(Choice::Exit, "❌ Exit without saving")
                    .described("Exit without saving your changes"),
            ),
        ]);
    } else {
        rows.push(Some(
            Entry::new(Choice::Exit, "🚪 Exit").described("Exit the configuration tool"),
        ));
    }
    rows.extend([
        None,
        Some(
            Entry::new(
                Choice::StarOnGithub,
                "⭐ Like ccstatusline? Star it on GitHub",
            )
            .described(
                "Open the GitHub repository of ccstatusline, which this is a port of, in your \
                 browser so you can star the project",
            ),
        ),
    ]);
    rows
}

pub fn view(has_changes: bool, is_installed: bool, selected: Choice) -> AnyElement<'static> {
    element! {
        View(flex_direction: FlexDirection::Column) {
            Text(content: "Main Menu", weight: Weight::Bold)
            View(margin_top: 1) {
                #(menu::view(&rows(has_changes, is_installed), selected, menu::CHOICE))
            }
        }
    }
    .into()
}
