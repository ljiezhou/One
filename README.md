# One

> All agents in one —— 面向重度 CLI / AI Agent 工作流的 macOS 原生多项目、多终端工作台。

One 使用 Rust 编写，界面基于 [GPUI](https://gpui.rs)（Zed 同款 GPU 渲染框架，macOS 下走 Metal），终端内核基于 [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal)。左侧按「项目 → 会话」管理工作，右侧每个会话都是一个可自由分屏的多终端工作区，适合同时跑 `agy`、`codex`、`claude` 等多个 AI CLI。

## 功能

### 项目与会话
- 左侧「项目 → 会话」两级树，项目可折叠、可拖拽调整顺序（不会自动重排）。
- 新建项目不强制选目录；需要时点项目右侧 📁 绑定或更换目录，`⌘O` 可直接导入文件夹。
- 双击或点 ✎ 行内重命名项目和会话，支持中文输入法。
- 显示项目 Git 分支（直接读 `.git/HEAD`，不启动子进程）。
- 会话状态点：运行中 / 待关注（响铃）/ 就绪 / 已退出，并显示前台进程名。
- 自动归档：在未绑定目录的会话里 `cd` 进某个项目目录后，会自动归入已有项目或新建项目；已绑定项目的会话切到别的项目时，顶栏会给出「归档到…」一键操作。可在左下角开关。

### 多终端布局
- 每个会话有独立的分屏树，支持任意嵌套的左右 / 上下分屏，分割线可拖动调比例。
- 每个分屏有自己的标签栏；把标签拖到其他分屏的上 / 下 / 左 / 右边缘即可拆分，拖到中间或标签栏即可合并，同栏内可拖动排序。
- 只渲染当前可见会话的终端，后台终端照常运行；PTY 输出按帧合并刷新。

### 终端体验
- TrueColor、CJK 宽字符对齐、macOS 原生中文输入法。
- `⌘V` 可粘贴截图 / 剪贴板图片（自动保存为 PNG 并粘贴路径），也可粘贴 Finder 复制的文件或直接拖入文件；粘贴的图片会在光标上方显示缩略图，点击可在右侧预览。
- `Shift+Enter` 发送 `CSI 13;2u`，方便 AI CLI 输入多行。
- 链接识别：OSC 8 超链接、`http(s)://` 网址、本地文件路径（如 `~/.codex/AGENTS.md:48-52`、`src/main.rs:10`）。
  - 网址：可选择在 One 内置浏览器分屏打开或用默认浏览器打开（左下角可设为询问 / 始终内置 / 始终外部）。
  - 本地文件：左键在右侧分屏预览并高亮目标行，右键在 Finder 中显示所在位置。

### AI 历史对话
- 只读扫描本机 Codex（`~/.codex/state_*.sqlite`）、AGY CLI 与 AGY 客户端（`~/.gemini/**/conversation_summaries.db`）的对话记录，按项目目录归类。
- 点项目右侧「历史 N」打开弹窗；选择 Codex / AGY 对话会在当前项目新开终端并自动执行 `codex resume <id>` / `agy --resume <id>`。

### 持久化
- 项目、折叠状态、会话、分屏比例、标签和各终端工作目录自动保存，重启后恢复。
- 正式版数据：`~/Library/Application Support/One/workspace.json`
- 开发版数据：`~/Library/Application Support/One-Dev/workspace.json`（也可用环境变量 `ONE_DATA_DIR` 指定）

## 快捷键

| 快捷键 | 功能 |
| --- | --- |
| `⌘O` / `⌘N` | 导入项目文件夹 / 当前项目新建会话 |
| `⌘B` | 显示 / 隐藏左侧栏 |
| `⌘T` / `⌘W` | 新建标签 / 关闭当前标签 |
| `⌘D` / `⌘⇧D` | 向右分屏 / 向下分屏 |
| `⌘⌥ + 方向键` | 在分屏之间移动焦点 |
| `⌘[` / `⌘]` | 切换上一个 / 下一个标签 |
| `⌘C` / `⌘V` / `⌘K` | 复制选区 / 粘贴 / 清屏 |
| `⌘+` / `⌘-` / `⌘0` | 放大 / 缩小 / 重置字号 |
| 双击顶栏空白处 | 窗口放大 / 还原 |

## 构建

环境要求：macOS 13+（Apple Silicon 已验证）、Rust stable、Xcode 命令行工具。

```bash
# 运行单元测试
cargo test

# 开发版：生成 dist/One-Dev.app，使用独立的 One-Dev 数据目录，不影响正式版
./scripts/bundle_macos.sh
open dist/One-Dev.app

# 正式版：跑测试、生成图标、构建 Release，安装到 /Applications/One.app，
# 并输出 releases/One-<版本>-arm64.zip
./scripts/package_release.sh
```

说明：
- `gpui_platform` 开启了 `font-kit`（CoreText 文字渲染）和 `runtime_shaders`（运行时编译 Metal 着色器，无需单独安装 Metal Toolchain）。
- 应用为本地 ad-hoc 签名，`Info.plist` 允许内置浏览器加载 HTTP 页面。

## 目录结构

```text
src/
├── main.rs               # 应用入口与窗口
├── config/               # 配置与工作区持久化
├── model/                # 项目 / 会话 / 分屏树 / 状态模型
├── services/             # Git 分支、项目根识别、AI 历史扫描、文件链接解析
├── terminal/             # PTY 后端、平台接口、GPU 终端视图
└── ui/                   # 主窗口、侧边栏、分屏、内置浏览器、文件预览、主题
scripts/
├── bundle_macos.sh       # 开发版打包
├── package_release.sh    # 正式版打包与安装
└── make_icon.swift       # 生成应用图标
```

## 平台

目前只支持 macOS。平台相关代码集中在 `src/terminal/platform.rs` 和 `src/ui/browser_view.rs`，后续计划扩展到 Linux 与 Windows。

## 协议与授权

本项目采用 [PolyForm Noncommercial License 1.0.0](LICENSE)（SPDX: `PolyForm-Noncommercial-1.0.0`）发布：

- **个人自用与非商业用途**：允许免费使用、学习、修改源码及非商业分发（需保留原协议与 `Required Notice` 版权声明）。
- **商业用途需要授权**：任何商业用途（包括但不限于企业/组织商业使用、商业产品集成、二次打包售卖或对外提供商业服务等）均需提前获得作者的书面商业授权。
- **商业授权联系**：`chinahbzlj@163.com`（GitHub: [@ljiezhou](https://github.com/ljiezhou)）。
