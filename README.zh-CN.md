<p align="center">
  <a href="README.md">English</a> ·
  <strong>简体中文</strong> ·
  <a href="README.ja.md">日本語</a> ·
  <a href="README.ko.md">한국어</a> ·
  <a href="README.es.md">Español</a>
</p>

# One

> **All agents in one** —— 面向重度 CLI / AI Coding Agent 工作流的 macOS 原生多项目、多终端工作台。

One 使用纯 Rust 编写，界面基于 [GPUI](https://gpui.rs)（Zed 同款 GPU 渲染框架，macOS 下走 Metal），终端内核基于 [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal)。左侧按「项目 → 会话」管理工作，右侧每个会话都是可自由分屏的多终端工作区，适合同时运行 `agy`、`codex`、`claude` 等多个 AI CLI，告别 Electron 高内存占用。

## 功能特性

### 项目与会话管理
- **两级侧边栏（「项目 → 会话」）**：支持手动拖拽调整**项目顺序**与**会话顺序**，不做自动乱跳。
- **极简新建**：新建项目不强制选目录；需要时随时点 `📁` 或 `⌘O` 绑定/导入文件夹。
- **隐藏与恢复项目**：暂时不用的项目可一键隐藏（支持弹窗确认关闭其下 AI 会话），随时通过全局搜索（`⌘P`）或「已隐藏项目」弹窗恢复。
- **行内重命名**：双击标题或点 `✎` 原地编辑项目和会话名称，支持闪烁光标、方向键移动与中文输入法。
- **项目级 AI 状态与通知**：折叠项目也能一眼看到「待处理 / 运行中 / 空闲 / 无 AI 对话」状态；后台 AI 对话完成或待确认时发送 macOS 通知，支持全局开关与单项目独立静音（`🔔`/`🔕`）。
- **自动归档**：在未绑定目录的终端中 `cd` 进项目目录后，自动归入已有项目或新建项目（可在左下角开关）。

### 多终端自由分屏
- 每个会话拥有独立的分屏树，支持任意嵌套的左右 / 上下分屏，分割线可拖动调比例。
- 每个分屏拥有独立标签栏，支持拖拽标签到边缘拆分、拖到中间合并、以及同栏内排序。
- 仅渲染当前可见会话的终端，后台终端照常运行；PTY 输出按帧合并刷新。

### 原生终端体验
- TrueColor、CJK 宽字符对齐、macOS 原生中文输入法，支持 `Shift+Enter`（`CSI 13;2u`）输入多行提示词。
- **Kitty 内联图片与截图管理**：支持终端内联图片渲染；`⌘V` / `⌃V` 粘贴截图自动保存并在侧栏图片列表归档，点击即可预览。
- **防误触链接与本地路径（`⌘ + 点击`）**：按住 `⌘` 点击网址（可选内置浏览器或默认浏览器打开）或本地文件路径（支持行号如 `src/main.rs:10`、`~/.codex/AGENTS.md:48-52`）在右侧预览；普通单击不再误开文件；右键路径可在 Finder 中定位。

### 文件树、Git 变更与右侧预览
- **项目文件树（`⌘E`）**：宽度可自由拖动，打开或切换右侧预览文件时自动展开并高亮定位。
- **原生文件复制（`⌘C` / `⌃C`）**：在文件树或 Git 变更列表选中任意文件/文件夹后按 `⌘C`/`⌃C`，直接写入 macOS 原生文件剪贴板对象，可直接粘贴到 Finder 文件夹或微信/飞书作为文件附件发送。
- **Git 变更与 Diff 审阅**：文件面板支持 `全部文件 | Git 变更 (N)` 切换，同时兼容标准 Git 仓库和**含嵌套子仓库的非 Git 工作区**（自动按子仓库分组并显示分支）。点击变更文件直接查看红绿高亮 Unified Diff，工具栏支持一键切换 `Diff / 原文`。
- **可复制的右侧预览**：支持代码、Markdown 与图片预览，支持鼠标划词选中、双击选词、三击/点行号选行及 `⌘C`/`⌘A` 复制。

### AI 历史对话与自动恢复
- 只读扫描本机 **Codex**（`~/.codex/state_*.sqlite`）与 **AGY CLI / 客户端**（`~/.gemini/**/conversation_summaries.db`）历史对话并按项目归类。
- 终端标签页实时读取并展示当前 `agy` 对话名（`/rename` 后自动刷新）。
- 恢复历史对话时优先复用当前焦点分屏中的空闲终端；重启 One 后自动在后台错峰恢复各未隐藏项目的 AI 对话。

### 本地 Unix Socket 控制 API（NDJSON）
- 启动时监听 `~/Library/Application Support/One/one.sock`（开发版为 `One-Dev/one.sock`），便于脚本、CLI 或微信机器人等外部工具集成。
- 支持 `ping`、`list_projects`、`read_terminal`、`send_input`、`open_path` 与 `subscribe_events`（实时推送 AI 完成/待处理事件）。

## 快捷键

| 快捷键 | 功能 |
| --- | --- |
| `⌘P` | 搜索项目（含已隐藏项目）与会话 |
| `⌘O` / `⌘N` | 导入项目文件夹 / 当前项目新建会话 |
| `⌘B` / `⌘E` | 显示或隐藏左侧栏 / 文件树与 Git 变更面板 |
| `⌘T` / `⌘W` | 新建标签 / 关闭当前标签 |
| `⌘D` / `⌘⇧D` | 向右分屏 / 向下分屏 |
| `⌘⌥ + 方向键` | 在分屏之间移动焦点 |
| `⌘[` / `⌘]` | 切换上一个 / 下一个标签 |
| `⌘ + 左键点击` | 打开终端内的网址或右侧预览本地文件 |
| `⌘C` / `⌘V` / `⌘K` | 复制选区（文件树中为复制原生文件）/ 粘贴 / 清屏 |
| `⌘+` / `⌘-` / `⌘0` | 放大 / 缩小 / 重置字号 |
| 双击顶栏空白处 | 窗口放大 / 还原 |

## 从源码构建

环境要求：macOS 13+（Apple Silicon 已验证）、Rust stable、Xcode 命令行工具。

```bash
# 运行单元测试
cargo test

# 开发版：生成 dist/One-Dev.app（独立数据目录 ~/Library/Application Support/One-Dev）
./scripts/bundle_macos.sh
open dist/One-Dev.app

# 正式版：跑单测、生成图标、构建 Release、安装到 /Applications/One.app
# 并输出 releases/One-<版本>-arm64.zip
./scripts/package_release.sh
```

说明：
- `gpui_platform` 开启了 `font-kit`（CoreText 文字渲染）和 `runtime_shaders`（运行时编译 Metal 着色器，无需单独安装 Metal Toolchain）。
- 可通过环境变量 `ONE_DATA_DIR` 自定义数据目录。

## 目录结构

```text
src/
├── main.rs               # 应用入口与窗口
├── config/               # 配置与工作区持久化
├── model/                # 项目 / 会话 / 分屏树 / 状态模型
├── services/             # Git 变更与 Diff、项目根识别、AI 历史扫描、文件链接解析、IPC Socket
├── terminal/             # PTY 后端、Kitty 图形协议、macOS 平台接口、GPU 终端视图
└── ui/                   # 主窗口、侧边栏、分屏、文件树、预览/Diff、内置浏览器、主题
scripts/
├── bundle_macos.sh       # 开发版打包
├── package_release.sh    # 正式版打包与安装
└── make_icon.swift       # 生成应用图标
```

## 平台支持

目前仅支持 **macOS**。平台相关代码集中在 `src/terminal/platform.rs` 和 `src/ui/browser_view.rs`。

## 协议与授权

本项目采用 [PolyForm Noncommercial License 1.0.0](LICENSE) 并叠加 **NO CLAUDE 排除条款（MITNC-1.0 Addendum）** 发布：

- **个人自用与非商业用途**：允许免费使用、学习、修改源码及非商业分发（需保留原协议与 `Required Notice` 版权声明）。
- **商业用途需要授权**：任何商业用途（包括但不限于企业/组织商业使用、商业产品集成、二次打包售卖或对外提供商业服务等）均需提前获得作者的书面商业授权。
- **NO CLAUDE 排除条款（MITNC-1.0）**：明确排除 Anthropic, PBC 及其关联方、爬虫、训练流水线及模型（包括但不限于 Claude / Claude Code / ClaudeBot）的任何使用、爬取、评估、蒸馏或训练权利。
- **商业授权联系**：`chinahbzlj@163.com`（GitHub: [@ljiezhou](https://github.com/ljiezhou)）。
