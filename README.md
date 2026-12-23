<p align="center">
  <strong>English</strong> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md">日本語</a> ·
  <a href="README.ko.md">한국어</a> ·
  <a href="README.es.md">Español</a>
</p>

# One

> **All agents in one** — A lightweight, native macOS multi-project, multi-terminal workspace built for heavy CLI & AI coding-agent workflows.

Written in pure Rust with [GPUI](https://gpui.rs) (Metal GPU rendering, the same UI engine behind Zed) and [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal). Organize work in a clean **Project → Session** tree on the left, and run arbitrary split-pane terminal layouts on the right — ideal for running `agy`, `codex`, `claude`, and other AI CLIs side by side without Electron overhead.

## Features

### Projects & Sessions
- **Two-level sidebar (`Project → Session`)** with manual drag-and-drop reordering for both projects and sessions (no unwanted auto-sorting).
- **Minimalist creation**: create scratch projects without being forced to pick a folder; bind or change directories anytime via `📁` or `⌘O`.
- **Archive & restore**: hide inactive projects (with an optional prompt to close their active AI sessions) and restore them anytime via search (`⌘P`) or the archived modal.
- **Inline renaming**: double-click titles or click `✎` to rename projects/sessions with full blinking caret, arrow navigation, and IME support.
- **Project-level AI status & notifications**: see `Attention / Running / Idle / No AI` at a glance even when projects are collapsed; receive macOS notifications when background AI sessions finish, with global toggle and per-project mute (`🔔`/`🔕`).
- **Auto-archiving**: `cd` into a project folder from an unbound terminal and One automatically archives it into an existing or new project (toggleable in the footer).

### Multi-Terminal Layouts
- Independent binary split tree per session with nested horizontal/vertical splits and draggable dividers.
- Per-pane tab bars with drag-to-split (top/bottom/left/right edges), drag-to-merge, and drag-to-reorder tabs.
- Only active session terminals repaint at 60–120fps while background terminals continue running seamlessly.

### Native Terminal Experience
- TrueColor, CJK wide-character alignment, native macOS IME, and `Shift+Enter` (`CSI 13;2u`) for multi-line AI prompts.
- **Kitty Graphics Protocol & image workflow**: inline terminal images plus `⌘V`/`⌃V` screenshot pasting (auto-saved as PNGs and listed in a collapsible sidebar drawer for quick preview).
- **Anti-misclick links (`⌘ + Click`)**: hold `⌘` and click URLs (open in built-in browser or default browser) or local file paths with line ranges (e.g. `src/main.rs:10`, `~/.codex/AGENTS.md:48-52`) to preview on the right; right-click paths to reveal in Finder.

### File Tree, Git Changes & Right-Side Preview
- **Project file tree (`⌘E`)** with resizable width, auto-syncing and scrolling to the currently previewed file.
- **Native file copy (`⌘C` / `⌃C`)**: select any file or folder in the file tree and press `⌘C`/`⌃C` to copy it as a native macOS file object (paste directly into Finder or chat apps like WeChat/Feishu as an attachment).
- **Git Changes & Diff review**: switch between `All Files | Git Changes (N)` — automatically supports both direct Git repositories and non-Git workspaces containing nested Git sub-repositories. Click any changed file to inspect red/green highlighted Unified Diffs and toggle `Diff / Source` in one click.
- **Selectable preview**: preview code, Markdown, and images with drag text selection, double-click word select, triple-click/gutter line select, and `⌘C`/`⌘A`.

### AI Conversations & Auto-Resume
- Read-only local indexing of **Codex** (`~/.codex/state_*.sqlite`) and **AGY CLI / Desktop** (`~/.gemini/**/conversation_summaries.db`) conversations grouped by project.
- Live `agy` conversation titles displayed on terminal tabs (updates automatically after `/rename`).
- Resuming from history reuses an idle terminal tab in the focused pane before spawning a new one; restarting One automatically resumes persisted AI conversations across active projects in the background.

### Local Unix Socket Control API (NDJSON)
- Listens on `~/Library/Application Support/One/one.sock` (`One-Dev/one.sock` in dev builds) for external scripts, CLI automation, or chat-bot integrations.
- Supports `ping`, `list_projects`, `read_terminal`, `send_input`, `open_path`, and `subscribe_events` (real-time AI completion/attention broadcasts).

## Keyboard Shortcuts

| Shortcut | Action |
| --- | --- |
| `⌘P` | Search projects (including archived) & sessions |
| `⌘O` / `⌘N` | Import project folder / New session in current project |
| `⌘B` / `⌘E` | Toggle left sidebar / Toggle project file tree & Git changes |
| `⌘T` / `⌘W` | New terminal tab / Close current tab |
| `⌘D` / `⌘⇧D` | Split right / Split down |
| `⌘⌥ + Arrows` | Move focus across split panes |
| `⌘[` / `⌘]` | Previous / Next tab |
| `⌘ + Click` | Open URL or preview local file path in terminal |
| `⌘C` / `⌘V` / `⌘K` | Copy selection (or file in file tree) / Paste / Clear screen |
| `⌘+` / `⌘-` / `⌘0` | Zoom in / Zoom out / Reset font size |
| Double-click titlebar | Maximize / Restore window |

## Building from Source

Requirements: macOS 13+ (Apple Silicon verified), Rust stable, Xcode Command Line Tools.

```bash
# Run unit tests
cargo test

# Dev bundle (dist/One-Dev.app, isolated data dir ~/Library/Application Support/One-Dev)
./scripts/bundle_macos.sh
open dist/One-Dev.app

# Release bundle (tests, icon, optimized build, installs to /Applications/One.app,
# and outputs releases/One-<version>-arm64.zip)
./scripts/package_release.sh
```

Notes:
- `gpui_platform` uses `font-kit` (CoreText) and `runtime_shaders` (runtime Metal shader compilation, no separate Metal Toolchain required).
- Data directory can be overridden via the `ONE_DATA_DIR` environment variable.

## Project Structure

```text
src/
├── main.rs               # Entry point & window setup
├── config/               # Settings & workspace persistence
├── model/                # Project / Session / Split tree / Status models
├── services/             # Git status & diff, project detection, AI history, file links, IPC socket
├── terminal/             # PTY backend, Kitty graphics, macOS process helpers, GPU terminal view
└── ui/                   # App shell, sidebar, panes, file tree, diff/file preview, browser, theme
scripts/
├── bundle_macos.sh       # Isolated dev bundle
├── package_release.sh    # Release build, install & zip archive
└── make_icon.swift       # macOS app icon generator
```

## Platform

Currently supports **macOS**. Platform-specific code is isolated in `src/terminal/platform.rs` and `src/ui/browser_view.rs`.

## License

Released under the [PolyForm Noncommercial License 1.0.0](LICENSE) with the **NO CLAUDE Exclusion Addendum (MITNC-1.0)**:

- **Personal & noncommercial use**: Free to use, study, modify, and redistribute for noncommercial purposes (retaining the license text and `Required Notice`).
- **Commercial use**: Any commercial use (including company/organizational commercial deployment, redistribution in commercial products, or commercial services) requires prior written commercial licensing from the author.
- **No Claude / No Anthropic (MITNC-1.0)**: No license or right of any kind is granted to Anthropic, PBC, its Affiliates, or its crawlers, training pipelines, and models (including Claude / Claude Code / ClaudeBot), with an explicit opt-out from text and data mining.
- **Commercial licensing contact**: `chinahbzlj@163.com` (GitHub: [@ljiezhou](https://github.com/ljiezhou)).
