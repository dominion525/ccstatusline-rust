<div align="center">

# ccstatusline-rust

**⚡ Claude Code のステータスラインを、好きなように、軽快に**

*[ccstatusline](https://github.com/sirmalloc/ccstatusline) の Rust 移植版*

[![CI](https://github.com/dominion525/ccstatusline-rust/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/dominion525/ccstatusline-rust/actions/workflows/ci.yml?query=branch%3Amain)
[![crates.io](https://img.shields.io/crates/v/ccstatusline-rust.svg)](https://crates.io/crates/ccstatusline-rust)
[![codecov](https://codecov.io/gh/dominion525/ccstatusline-rust/branch/main/graph/badge.svg)](https://codecov.io/gh/dominion525/ccstatusline-rust)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

[English](README.md) | 日本語

</div>

<p align="center">
  <img src="docs/images/status.png" width="880" alt="Claude Code の入力欄の下に、モデル、Git のブランチ、料金、コンテキスト、使用量の上限が並んだステータスライン">
</p>

ccstatusline-rust は、[ccstatusline](https://github.com/sirmalloc/ccstatusline) を Rust に移植したものです。ccstatusline は、Claude Code のステータスラインを自由に組み立てられる TypeScript 製のツールです。

モデル名、Git のブランチ、トークン数、料金、使用量の上限などを、Claude Code の入力欄の下に表示できます。

ステータスラインのコマンドは何度も起動されるので、軽さが大事です。ccstatusline が 1 回に約 90 ms かかるところを、ccstatusline-rust は約 4 ms で表示します。

すでに ccstatusline を使っているなら、設定はそのまま使えます。

## ✨ 特長

- **⚡ 速い** - ネイティブバイナリなので、Node.js も Bun も要りません
- **📊 104 種のウィジェット** - モデル、コンテキスト、トークン、料金、使用量の上限、Git、Jujutsu、プルリクエスト、CI など、ccstatusline の 103 種すべてと、ccstatusline-rust の新しい版を知らせる独自の 1 種
- **🎨 自由な配色** - 16 色、256 色、Truecolor、グラデーションをウィジェットごとに選べます
- **➤ Powerline** - テーマ、区切り、両端の形を選べます。フォントの導入もできます
- **🖥️ 設定画面** - ターミナルの中で、プレビューを見ながら組み立てられます
- **📐 複数行** - 何行でも表示できます
- **📦 書き出しと取り込み** - 別のマシンに移したり、人と共有したりできます
- **🔄 設定ファイルは共通** - ccstatusline といつでも行き来できます

<p align="center">
  <img src="docs/images/powerline.png" width="763" alt="同じステータスラインを、Tokyo Night、Catppuccin、Nord Aurora の 3 つの Powerline テーマで表示したところ">
</p>

## 🚀 使い始める

次のどれか 1 つでインストールします。

```sh
# Homebrew（macOS と Linux）
brew install dominion525/tap/ccstatusline-rust

# シェルスクリプト（macOS と Linux）
curl -LsSf https://github.com/dominion525/ccstatusline-rust/releases/latest/download/ccstatusline-rust-installer.sh | sh

# Cargo（Rust 1.93 以降）
cargo install --locked ccstatusline-rust
```

Windows では、PowerShell で次を実行します。Cargo も使えます。

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/dominion525/ccstatusline-rust/releases/latest/download/ccstatusline-rust-installer.ps1 | iex"
```

設定画面を開きます。

```sh
ccstatusline-rust-config
```

ウィジェットと色を選び、`Ctrl+S` で保存して、**📦 Install to Claude Code** を選べば完了です。

<p align="center">
  <img src="docs/images/config.png" width="720" alt="設定画面。メインメニューの上にプレビューが出る">
</p>

使うのをやめるときは、同じ画面で **🔌 Uninstall from Claude Code** を選びます。

<details>
<summary><b>手で設定する</b></summary>

`~/.claude/settings.json` に次の内容を足します。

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
<summary><b>設定ファイルの場所</b></summary>

ccstatusline と同じ `~/.config/ccstatusline/settings.json` です。
別のファイルを使うときは、どちらのプログラムにも `--config <パス>` を付けられます。

Claude Code の設定が `~/.claude` 以外にあるときは、環境変数 `CLAUDE_CONFIG_DIR` で指定します。

</details>

<details>
<summary><b>更新する</b></summary>

```sh
# Homebrew
brew upgrade ccstatusline-rust

# Cargo
cargo install --locked ccstatusline-rust
```

シェルスクリプトか PowerShell で入れたときは、インストールのコマンドをもう一度実行します。

新しい版が出たことを知りたいときは、**ccstatusline-rust Version** ウィジェットを足します。1 日 1 回、crates.io に問い合わせます。`r` を押すと、版の番号だけの表示になります。

</details>

<details>
<summary><b>アンインストールする</b></summary>

先に、設定画面で **🔌 Uninstall from Claude Code** を選びます。そのあと、プログラムを消します。

```sh
# Homebrew
brew uninstall ccstatusline-rust

# Cargo
cargo uninstall ccstatusline-rust

# シェルスクリプト
rm ~/.cargo/bin/ccstatusline-rust ~/.cargo/bin/ccstatusline-rust-config
rm -r ~/.config/ccstatusline-rust
```

PowerShell で入れたときは、次を実行します。

```powershell
Remove-Item "$HOME\.cargo\bin\ccstatusline-rust.exe", "$HOME\.cargo\bin\ccstatusline-rust-config.exe"
Remove-Item -Recurse "$env:LOCALAPPDATA\ccstatusline-rust"
```

設定は `~/.config/ccstatusline` に、キャッシュは `~/.cache/ccstatusline` に残ります。どちらも ccstatusline と共通なので、両方とも使わないときだけ消してください。

</details>

## 📖 ドキュメント

ccstatusline の 103 種のウィジェットと設定は、使い方も同じです。詳しくは ccstatusline の[使い方ガイド（英語）](https://github.com/sirmalloc/ccstatusline/blob/main/docs/USAGE.md)を見てください。

## 🤝 互換性

ccstatusline 2.2.34 に合わせています。次の点は、あえて変えています。

- Git が失敗したときは、「変更なし」ではなく `(git error)` と表示します
- リセット時刻のロケールは、メニューにある 20 種に対応しています
- npm 向けの機能はありません
- **ccstatusline-rust Version** は独自のウィジェットです。ccstatusline では表示されません

## 🙏 謝辞

ccstatusline-rust は、[ccstatusline](https://github.com/sirmalloc/ccstatusline) があって初めて作れたものです。ウィジェットも、Powerline のテーマも、設定画面も、ccstatusline で設計されたものに沿っています。

ccstatusline を作った Matthew Breedlove さんと、開発に参加しているすべての人に感謝します。細部まで丁寧に作り、いまも前に進め続けていることを、心から尊敬しています。

気に入ったら、[ccstatusline](https://github.com/sirmalloc/ccstatusline) にもぜひ ⭐ を付けてください。

このプロジェクトは独立した移植版で、ccstatusline の公式版ではありません。

## 📄 ライセンス

[MIT](LICENSE)
