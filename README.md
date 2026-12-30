<div align="center">

# ccstatusline-rust

**⚡ The customizable status line for Claude Code, now a native binary**

*A Rust port of [ccstatusline](https://github.com/sirmalloc/ccstatusline)*

[![CI](https://github.com/dominion525/ccstatusline-rust/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/dominion525/ccstatusline-rust/actions/workflows/ci.yml?query=branch%3Amain)
[![crates.io](https://img.shields.io/crates/v/ccstatusline-rust.svg)](https://crates.io/crates/ccstatusline-rust)
[![codecov](https://codecov.io/gh/dominion525/ccstatusline-rust/branch/main/graph/badge.svg)](https://codecov.io/gh/dominion525/ccstatusline-rust)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

English | [日本語](README.ja.md)

</div>

<p align="center">
  <img src="docs/images/status.png" width="880" alt="The status line below the Claude Code prompt, showing the model, Git branch, cost, context and usage limits">
</p>

ccstatusline-rust is a Rust port of [ccstatusline](https://github.com/sirmalloc/ccstatusline), a TypeScript tool for building your own Claude Code status line.

It shows the model, Git branch, token usage, cost, usage limits and much more below your Claude Code prompt.

Claude Code runs the status line command over and over, so ccstatusline-rust keeps it light: about 4 ms per run, where ccstatusline takes about 90 ms.

Already using ccstatusline? Your settings work as they are.

## ✨ Features

- **⚡ Fast** - A native binary. No Node.js or Bun needed
- **📊 104 widgets** - All 103 of ccstatusline, for the model, context, tokens, cost, usage limits, Git, Jujutsu, pull requests, CI and more, and one that tells you when there is a new version of ccstatusline-rust
- **🎨 Your colors** - 16 colors, 256 colors, truecolor and gradients, for each widget
- **➤ Powerline** - Themes, separators and caps, with font installation built in
- **🖥️ Configuration screen** - Build your status line in the terminal with a live preview
- **📐 Multiple lines** - As many status lines as you like
- **📦 Import and export** - Take your setup to another machine, or share it
- **🔄 Same settings file** - Switch between ccstatusline and ccstatusline-rust freely

<p align="center">
  <img src="docs/images/powerline.png" width="763" alt="The same status line in three Powerline themes: Tokyo Night, Catppuccin and Nord Aurora">
</p>

## 🚀 Quick Start

Install it with one of these:

```sh
# Homebrew (macOS and Linux)
brew install dominion525/tap/ccstatusline-rust

# Shell script (macOS and Linux)
curl -LsSf https://github.com/dominion525/ccstatusline-rust/releases/latest/download/ccstatusline-rust-installer.sh | sh

# Cargo, with Rust 1.93 or later
cargo install --locked ccstatusline-rust
```

On Windows, run this in PowerShell, or use Cargo:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/dominion525/ccstatusline-rust/releases/latest/download/ccstatusline-rust-installer.ps1 | iex"
```

Then open the configuration screen:

```sh
ccstatusline-rust-config
```

Pick your widgets and colors, press `Ctrl+S` to save, and choose **📦 Install to Claude Code**. That's it!

<p align="center">
  <img src="docs/images/config.png" width="720" alt="The configuration screen, with a live preview above the main menu">
</p>

To stop using it, choose **🔌 Uninstall from Claude Code** on the same screen.

<details>
<summary><b>Set it up by hand</b></summary>

Add this to `~/.claude/settings.json`:

```json
{
  "statusLine": {
    "type": "command",
    "command": "ccstatusline-rust",
    "padding": 0
  }
}
```

</details>

<details>
<summary><b>Where are my settings?</b></summary>

In `~/.config/ccstatusline/settings.json`, the same file that ccstatusline uses.
To use another file, pass `--config <path>` to either program.

If your Claude Code configuration isn't in `~/.claude`, set `CLAUDE_CONFIG_DIR`.

</details>

<details>
<summary><b>Update</b></summary>

```sh
# Homebrew
brew upgrade ccstatusline-rust

# Cargo
cargo install --locked ccstatusline-rust
```

If you used the shell or PowerShell script, run the install command again.

To see when there is a new version, add the **ccstatusline-rust Version** widget. It asks crates.io once a day. Press `r` on it to show the version alone.

</details>

<details>
<summary><b>Uninstall</b></summary>

First, choose **🔌 Uninstall from Claude Code** on the configuration screen. Then remove the programs:

```sh
# Homebrew
brew uninstall ccstatusline-rust

# Cargo
cargo uninstall ccstatusline-rust

# Shell script
rm ~/.cargo/bin/ccstatusline-rust ~/.cargo/bin/ccstatusline-rust-config
rm -r ~/.config/ccstatusline-rust
```

If you used the PowerShell script:

```powershell
Remove-Item "$HOME\.cargo\bin\ccstatusline-rust.exe", "$HOME\.cargo\bin\ccstatusline-rust-config.exe"
Remove-Item -Recurse "$env:LOCALAPPDATA\ccstatusline-rust"
```

Your settings stay in `~/.config/ccstatusline`, and cached data in `~/.cache/ccstatusline`. ccstatusline uses both too, so delete them only if you use neither.

</details>

## 📖 Documentation

The 103 widgets of ccstatusline and their options work the same here, so its [usage guide](https://github.com/sirmalloc/ccstatusline/blob/main/docs/USAGE.md) covers them.

## 🤝 Compatibility

ccstatusline-rust follows ccstatusline 2.2.34. A few things are different on purpose:

- If Git fails, you see `(git error)` rather than a clean working tree
- Reset times support the 20 locales in the menu
- npm features are left out
- The **ccstatusline-rust Version** widget is an addition. ccstatusline skips it

## 🙏 Acknowledgments

ccstatusline-rust exists because of [ccstatusline](https://github.com/sirmalloc/ccstatusline). The widgets, the Powerline themes and the configuration screen were all designed there, and this port follows that work.

Thank you to Matthew Breedlove, who created ccstatusline, and to everyone who contributes to it. We have great respect for the care they put into it and for how they keep moving it forward.

If you like this tool, please give [ccstatusline](https://github.com/sirmalloc/ccstatusline) a ⭐ too!

This is an independent port, not an official ccstatusline release.

## 📄 License

[MIT](LICENSE)
