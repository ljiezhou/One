<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <strong>日本語</strong> ·
  <a href="README.ko.md">한국어</a> ·
  <a href="README.es.md">Español</a>
</p>

# One

> **All agents in one** — CLI・AI コーディングエージェントの並列運用に特化した、軽量・ネイティブ macOS 向けマルチプロジェクト＆マルチターミナルワークスペース。

Pure Rust で開発され、UI に [GPUI](https://gpui.rs)（Zed と同じ Metal GPU レンダリングエンジン）、ターミナルコアに [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal) を採用しています。左側の「プロジェクト → セッション」ツリーで作業を整理し、右側で自由に分割できる複数ターミナルを実行可能。Electron の重いメモリ消費なしで `agy`、`codex`、`claude` などの AI CLI を並列実行できます。

## 主な機能

### プロジェクトとセッション管理
- **2 階層サイドバー（プロジェクト → セッション）**：プロジェクトもセッションもドラッグ＆ドロップで自由に並び替え可能（意図しない自動ソートなし）。
- **ミニマルな作成**：フォルダ選択なしで即座にプロジェクトを作成でき、`📁` や `⌘O` からいつでもディレクトリを紐付け可能。
- **アーカイブと復元**：使わないプロジェクトを一時非表示にし、検索（`⌘P`）やアーカイブ一覧からいつでも復元可能。
- **AI ステータス表示と通知**：プロジェクトを折りたたんでいても「要確認 / 実行中 / 待機中 / AI なし」を一目で把握。バックグラウンドの AI セッション完了時に macOS 通知を送信（全体オン/オフおよびプロジェクト別ミュート `🔔`/`🔕` 対応）。
- **自動アーカイブ**：未紐付けターミナルでプロジェクトフォルダへ `cd` すると、既存または新規プロジェクトへ自動分類。

### マルチターミナル分割レイアウト
- セッションごとに独立したバイナリ分割ツリーを持ち、左右・上下のネスト分割やドラッグによるリサイズに対応。
- ペインごとのタブバーで、端へのドラッグ分割・中央へのマージ・タブ並び替えが可能。

### ネイティブターミナル体験
- TrueColor、CJK 全角文字のアライメント、macOS ネイティブ日本語 IME、`Shift+Enter`（`CSI 13;2u`）に対応。
- **Kitty グラフィックス＆画像貼り付け**：ターミナル内インライン画像表示と、`⌘V`/`⌃V` によるスクリーンショット貼り付け・サイドバー一覧プレビューに対応。
- **誤クリック防止リンク（`⌘ + クリック`）**：`⌘` を押しながら URL やローカルファイルパス（行番号付き対応）をクリックして開く仕様により、ウィンドウ復帰時の誤操作を防止。右クリックで Finder 表示。

### ファイルツリー・Git 変更・Diff プレビュー
- **ファイルツリー（`⌘E`）**：幅調整可能で、プレビュー中のファイルへ自動展開＆スクロール。
- **ネイティブファイルコピー（`⌘C` / `⌃C`）**：選択したファイル・フォルダを macOS のファイルオブジェクトとしてコピーし、Finder やチャットアプリへそのまま貼り付け可能。
- **Git 変更と Diff レビュー**：`すべてのファイル | Git 変更 (N)` を切り替え可能。単一 Git リポジトリだけでなく、**複数のネストされた Git サブリポジトリを含むワークスペース**にも対応し、赤・緑ハイライト付き Unified Diff と原文表示をワンクリックで切り替え可能。

### AI 会話履歴・自動復元・ローカル Socket API
- ローカルの **Codex** および **AGY CLI / デスクトップ** 会話履歴を読み取り専用でプロジェクト別に集約し、ワンクリックで再開。アプリ再起動時はアクティブなプロジェクトの AI 会話をバックグラウンドで自動復元。
- **Unix Socket JSON API（NDJSON）**：`~/Library/Application Support/One/one.sock` で待機し、`ping`、`list_projects`、`read_terminal`、`send_input`、`open_path`、`subscribe_events` を提供。外部スクリプトやチャットボット連携に対応。

## ビルド方法

要件：macOS 13+（Apple Silicon 動作確認済み）、Rust stable、Xcode Command Line Tools。

```bash
# ユニットテストを実行
cargo test

# 開発ビルド（dist/One-Dev.app、独立データディレクトリ）
./scripts/bundle_macos.sh
open dist/One-Dev.app

# リリースビルド（/Applications/One.app へインストール＆ZIP 生成）
./scripts/package_release.sh
```

## ライセンス

本プロジェクトは [PolyForm Noncommercial License 1.0.0](LICENSE) に **NO CLAUDE 除外条項（MITNC-1.0 Addendum）** を付加して公開されています：

- **個人利用・非商用利用**：非商用目的での利用、学習、改変、再配布は無料です（ライセンス全文と `Required Notice` の保持が必要）。
- **商用利用**：企業・組織での商用利用、商用製品への組み込み、再配布・商用サービス提供などには、事前に作者からの書面による商用ライセンスが必要です。
- **NO CLAUDE 除外（MITNC-1.0）**：Anthropic, PBC およびその関連会社・クローラー・学習パイプライン・モデル（Claude / Claude Code / ClaudeBot 等）に対するいかなる利用・クローリング・学習の権利も付与しません。
- **商用ライセンスのお問い合わせ**：`chinahbzlj@163.com`（GitHub: [@ljiezhou](https://github.com/ljiezhou)）
