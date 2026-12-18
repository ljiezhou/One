# One 后续演进路线图（Roadmap）

> 定位：纯 Rust + GPUI 原生轻量 macOS 多项目、多终端 AI Agent 工作台。  
> 策略：吸收 Orca / hrdx 等同类工具的优秀设计，同时守住「原生轻量、终端优先、不臃肿」的护城河。

---

## P0：最高优先级（投入产出比最高，直接提升日常效率）

### [x] 1. 轻量 Git 变更与 Diff 审阅面板
- **参考灵感**：Orca
- **目标**：AI 跑完任务后，无需切换 IDE 或反复敲 `git diff`，在 One 内一眼验收改动。
- **落地方案**：
  - 在现有文件树面板（`src/ui/file_tree.rs`）顶部增加 `文件 | 变更 (N)` 视图切换；
  - 读取当前项目 `git status --porcelain`（区分 Modified / Added / Deleted / Untracked）；
  - 点击变更文件，在右侧预览区（`src/ui/file_preview.rs`）以红绿行高亮渲染 Unified Diff，复用已有的划词选中与一键复制能力；
  - 支持快捷一键刷新、切换查看「完整文件 / Diff」。
- **验收标准**：能实时列出未提交改动文件，点击即可看清晰 Diff，无明显卡顿。

### [x] 2. 本地 Unix Socket 控制 API（JSON）
- **参考灵感**：hrdx
- **目标**：对外提供低耦合本地编程接口，打通 [WechatBot 集成方案](wechat_integration_plan.md) 及 CLI 自动化。
- **落地方案**：
  - One 启动时在数据目录监听本地 Unix Domain Socket（如 `~/Library/Application Support/One/one.sock`，开发版 `One-Dev/one.sock`）；
  - 协议采用换行分隔 JSON（NDJSON），首期支持：
    - `list_projects` / `list_sessions`：查询项目、会话与 AI 运行状态；
    - `read_terminal`：读取指定会话/终端最近 N 行输出；
    - `send_input`：向指定终端发送文本/命令/回车；
    - `open_path`：在 One 中打开或定位到指定项目目录（支持 CLI `one .`）；
    - `subscribe_events`：实时订阅 AI 完成/待处理通知事件。
- **验收标准**：通过 `nc -U` 或 Python/WechatBot 客户端可查询状态、下发指令并收到完成回调。

---

## P1：重度并行开发刚需

### [ ] 3. 一键新建 Git Worktree 会话
- **参考灵感**：Orca
- **目标**：同一 Git 仓库同时跑 2～3 个 AI Agent 修不同 Bug / 开发不同功能时，互不干扰、不覆盖文件。
- **落地方案**：
  - 在 Git 项目菜单增加「+ Worktree 会话」入口，支持输入分支名/任务名；
  - 自动在约定的 worktree 目录（如 `.worktrees/<name>` 或仓库旁独立目录）执行 `git worktree add`，并将该目录绑定为新会话的独立工作目录；
  - 会话卡片显示对应的独立分支标签；
  - 关闭该会话时弹窗提示是否同时执行 `git worktree remove` 清理目录（有未提交改动时二次确认防误删）。
- **验收标准**：同一项目可并行创建多个独立分支会话，各自修改互不冲突，关闭可安全回收。

### [ ] 4. 后台 PTY 保活守护进程（Session Holder）
- **参考灵感**：hrdx
- **目标**：升级正式版、重启 `One.app` 或误按 `⌘Q` 时，正在执行的编译、打包、长推理 Agent 不中断，重开直接无缝接回原终端现场。
- **落地方案**：
  - 拆分极轻量后台守护进程（`one-daemon`）负责持有真实 PTY 与环形输出缓冲区；
  - `One.app` UI 启动后通过本地 Socket 自动 attach 到仍存活的 PTY 会话，重放屏幕状态与实时字节流；
  - 真正关闭某个标签/会话或明确退出并清理时才向守护进程发送关闭信号；
  - 与现有 `--resume` 自动恢复机制互补：进程存活时无损直连，机器重启后自动回退到 `--resume`。
- **验收标准**：终端正在运行 `sleep` / 构建任务 / `agy` 对话时关闭并重开 `One.app`，任务持续运行不断线且输出完整可见。

---

## P2：生态扩展与产品化加分项

### [ ] 5. 可配置自定义 Agent 规则（`agents.json`）
- **参考灵感**：hrdx
- **目标**：解耦当前对 `agy` / `codex` 的硬编码识别，方便自己与同事接入更多 CLI Agent。
- **落地方案**：
  - 支持读取数据目录下的 `agents.json`，内置 `agy`、`codex`、`claude`、`cursor-agent`、`opencode` 等默认预设；
  - 配置项涵盖：进程匹配名、展示标签、忙碌/空闲检测规则、恢复命令模板等。

### [ ] 6. 轻量用量状态胶囊
- **参考灵感**：Orca
- **目标**：在底栏提供一个可开关的极简状态条，聚合展示当前活跃 Agent 数与当日 Token 消耗概况（只读本机数据，零侵入）。

---

## 明确边界（不做清单）

为守住 One 纯 Rust + GPUI 原生轻量的核心优势，以下方向**暂不引入**：
- **不做重型代码编辑器（Monaco / 完整 LSP / 补全）**：保持「终端主导 + 文件树 + 只读预览/Diff」的清晰边界，不变成第二个重型 IDE。
- **不自建云中继 + 独立手机 App**：远程查看进度与控制统一通过「P0.2 本地 Socket API + WechatBot」低成本实现。
