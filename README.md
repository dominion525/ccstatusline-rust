# ccstatusline-rust

Claude Code 用ステータスラインツール [ccstatusline](https://github.com/sirmalloc/ccstatusline) の Rust 移植です。

## 目的

ステータスラインのコマンドは、表示を更新するたびに起動されます。
ネイティブバイナリにすることで、JavaScript ランタイムの起動とスクリプトの読み込みにかかる時間をなくします。

## 方針

- 仕様と機能は ccstatusline と等価にする
- ccstatusline の設定ファイルをそのまま読み取る
- 設定ファイルの読み取りと表示を先に実装する。設定の作成と変更には ccstatusline の TUI を使う

## 状態

開発中です。動作するバイナリはまだありません。

## 謝辞

移植元の ccstatusline は [sirmalloc/ccstatusline](https://github.com/sirmalloc/ccstatusline) で MIT License のもとに公開されています。
