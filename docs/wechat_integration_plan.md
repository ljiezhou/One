# One × WechatBot（OpenClaw）集成规划

> 关联项目：`/Users/zhoulijie/zhou/Projects/mine/workspace/100_WechatBot`（OpenClaw + `openclaw-weixin` + `plugins/agy`）
> 原则：采用**本机轻量桥接**方式集成，不将 Node / OpenClaw 打包进 One 的 Rust 二进制，保持 One 启动速度和低内存优势。

---

## 分阶段路线图

### Phase 1 · One 内置「微信遥控」管理面板（零侵入）
- **状态入口**：在 One 标题栏或侧栏底部增加「微信遥控」状态指示（运行中 / 未启动）。
- **服务控制**：支持一键启动 / 停止 / 重启 OpenClaw 微信服务。
- **日志与扫码**：
  - 查看 `100_WechatBot/work/service-logs/stdout.log` 与 `stderr.log`。
  - 微信掉线或首次登录时，在 One 弹窗内直接展示登录二维码（`100_WechatBot/outputs/wechat-login-*.png`）。

### Phase 2 · 本机控制桥接（微信直控 One 活终端）
- **One 本地控制服务**：
  - 仅监听本机回环（`127.0.0.1:<port>` 或 Unix Domain Socket `~/Library/Application Support/One/control.sock`），并附带本机随机 Token 鉴权（仅当前用户可读 `0600`）。
  - 暴露核心只读与控制接口：
    - `GET /projects`：返回所有可见/已隐藏项目、会话列表及实时 AI 状态（`运行中` / `空闲` / `待处理` / `无 AI 对话`）。
    - `GET /terminals/:id/screen?lines=40`：读取指定终端当前屏幕/最近若干行纯文本输出。
    - `POST /terminals/:id/send`：向指定活终端写入指令（支持可选回车提交，直接操控正在运行的 `codex` / `agy`）。
    - `POST /projects/:id/sessions`：在指定项目下新建会话或恢复历史 AI 对话。
- **OpenClaw `one` 插件**：
  - 在 `100_WechatBot/work/plugins/` 新增极简 `one` 插件，将微信自然语言或 `/one ...` 指令转发到 One 本地控制接口。
  - 典型指令：`/one list`、`/one status <项目名>`、`/one peek <项目名>`、`/one send <项目名> <消息>`。

### Phase 3 · 双向通知闭环（离开电脑后远程续跑）
- 复用 One 现有的 AI 对话完成 / `Attention`（BEL 响铃）检测机制：
  - 当窗口处于后台/锁屏状态，或用户开启「同步推送到微信」开关时，自动将 `项目名 + 会话名 + 最后数行摘要` 推送给微信机器人。
  - 用户在手机微信直接回复（如「确认」「继续」「打包」），通过 Phase 2 接口直接写回 One 对应终端继续执行。
- 结合 One 现有的按项目静音（`🔔/🔕`）与全局通知开关，避免打扰。

---

## 安全边界
- 控制接口**严禁**暴露到局域网（仅 `127.0.0.1` 或本地 `0600` Unix Socket）。
- 严格区分个人项目目录（`/Users/zhoulijie/zhou/Projects/mine/workspace`）与公司项目目录（`/Users/zhoulijie/zhou/Projects/workspace`），微信侧发指令时展示完整项目名与路径归属。
- 涉及破坏性命令或远端推送仍遵循既有授权规则，默认不在微信侧静默放行高危操作。
