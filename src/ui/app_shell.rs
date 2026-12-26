use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded};
use gpui::{
    App, ClipboardItem, Context, CursorStyle, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PathPromptOptions, SharedString, Subscription, Window, div, prelude::*, px,
};

use crate::config::{AppConfig, persistence};
use crate::model::{
    DockZone, LinkOpenMode, NavDirection, Pane, PaneId, ProjectId, SessionId, SplitDirection,
    SplitId, SplitNode, TabKind, TerminalId, TerminalStatus, TerminalTab, WorkspaceData,
};
use crate::services::agents::{self, AgentSpec};
use crate::services::ai_conversations::{self, AiConversationItem, ProjectAiSummary};
use crate::services::file_link::{self, FileLinkTarget};
use crate::services::ipc::{self, IpcRequest, IpcServer};
use crate::services::{git, notify, project_detect};
use crate::terminal::{TerminalView, TerminalViewEvent};
use crate::ui::browser_view::{self, BrowserView};
use crate::ui::file_preview::FilePreviewView;
use crate::ui::file_tree::{FileTreeEvent, FileTreePanel};
use crate::ui::rename_input::{RenameInput, RenameInputEvent, RenameTarget};
use crate::ui::search_input::{SearchInput, SearchInputEvent};
use crate::ui::theme::{Theme, rgba};

#[derive(Clone, Debug)]
pub(crate) enum DragState {
    Sidebar {
        start_x: f32,
        start_width: f32,
    },
    FileTree {
        start_x: f32,
        start_width: f32,
        grow_left: bool,
    },
    Split {
        split_id: SplitId,
        direction: SplitDirection,
        start_pos: f32,
        start_ratio: f32,
        container_extent: f32,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct RuntimeTerminalMeta {
    pub status: TerminalStatus,
    pub fg_process: Option<String>,
    pub recent_output: bool,
    pub ai_active_ticks: u16,
    pub ai_idle_ticks: u16,
    pub shell_idle_ticks: u16,
    pub ai_notified_idle: bool,
    pub ai_notified_attention: bool,
    /// True when an AI conversation finished while not actively watched in foreground;
    /// cleared to false (read) when the user clicks the session/tab/terminal.
    pub unread_completed: bool,
}

impl Default for RuntimeTerminalMeta {
    fn default() -> Self {
        Self {
            status: TerminalStatus::Idle,
            fg_process: None,
            recent_output: false,
            ai_active_ticks: 0,
            ai_idle_ticks: 0,
            shell_idle_ticks: 0,
            ai_notified_idle: false,
            ai_notified_attention: false,
            unread_completed: false,
        }
    }
}

/// Project-level AI activity summary shown in the sidebar header (visible even when collapsed).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProjectAiState {
    /// An AI CLI rang the bell / needs attention.
    Attention,
    /// An AI CLI is actively streaming output (thinking / running tools).
    Running,
    /// An AI CLI is open but waiting for input.
    Idle,
    /// No AI CLI running in any of the project's terminals.
    NoAi,
}

impl ProjectAiState {
    pub fn label(&self) -> &'static str {
        match self {
            ProjectAiState::Attention => "待处理",
            ProjectAiState::Running => "运行中",
            ProjectAiState::Idle => "空闲",
            ProjectAiState::NoAi => "无 AI 对话",
        }
    }
}

pub(crate) fn is_ai_process(name: &str) -> bool {
    agents::is_known_agent(name)
}

pub struct AppShell {
    pub(crate) data: WorkspaceData,
    pub(crate) config: AppConfig,
    pub(crate) theme: Theme,
    pub(crate) terminals: HashMap<TerminalId, Entity<TerminalView>>,
    pub(crate) browsers: HashMap<TerminalId, Entity<BrowserView>>,
    pub(crate) previews: HashMap<TerminalId, Entity<FilePreviewView>>,
    pub(crate) terminal_subs: HashMap<TerminalId, Subscription>,
    pub(crate) terminal_meta: HashMap<TerminalId, RuntimeTerminalMeta>,
    pub(crate) git_branches: HashMap<ProjectId, Option<String>>,
    pub(crate) rename_input: Option<Entity<RenameInput>>,
    pub(crate) rename_sub: Option<Subscription>,
    pub(crate) sidebar_search_input: Entity<SearchInput>,
    pub(crate) archived_search_input: Entity<SearchInput>,
    pub(crate) _search_subs: Vec<Subscription>,
    pub(crate) file_tree: Option<Entity<FileTreePanel>>,
    pub(crate) _file_tree_sub: Option<Subscription>,
    pub(crate) drag_state: Option<DragState>,
    pub(crate) last_window_size: (f32, f32),
    pub(crate) ui_wakeup_tx: Sender<TerminalId>,
    pub(crate) dirty_persistence: bool,
    pub(crate) pending_archive: HashMap<SessionId, (PathBuf, u8)>,
    pub(crate) suggested_archive: Option<(SessionId, PathBuf)>,
    pub(crate) pending_link: Option<String>,
    pub(crate) ai_summaries: HashMap<ProjectId, ProjectAiSummary>,
    pub(crate) agy_live_titles: HashMap<TerminalId, String>,
    pub(crate) pending_auto_resume: HashSet<TerminalId>,
    pub(crate) history_modal: Option<ProjectId>,
    pub(crate) pending_archive_project: Option<ProjectId>,
    pub(crate) archived_projects_modal: bool,
    pub(crate) expanded_image_sessions: HashSet<SessionId>,
    pub(crate) window_active: bool,
    pub(crate) ipc_server: Option<IpcServer>,
    focus_handle: FocusHandle,
}

impl Drop for AppShell {
    fn drop(&mut self) {
        let _ = persistence::save_workspace(&self.data);
    }
}

impl Focusable for AppShell {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AppShell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut data = persistence::load_workspace();
        let mut config = AppConfig::default();
        config.font_size = data.font_size.clamp(9.0, 28.0);
        data.font_size = config.font_size;

        let (ui_wakeup_tx, ui_wakeup_rx) = bounded::<TerminalId>(512);
        let theme = Theme::default();
        let focus_handle = cx.focus_handle();

        let mut git_branches = HashMap::new();
        for p in &data.projects {
            let br = p
                .root_path
                .as_deref()
                .and_then(git::detect_git_branch);
            git_branches.insert(p.id, br);
        }

        let sidebar_search_input = {
            let t = theme.clone();
            cx.new(|cx| SearchInput::new("搜索项目 / 会话 (⌘P)...", t, cx))
        };
        let archived_search_input = {
            let t = theme.clone();
            cx.new(|cx| SearchInput::new("搜索已隐藏项目名称或路径...", t, cx))
        };

        let sub_sidebar_search = cx.subscribe_in(
            &sidebar_search_input,
            window,
            |shell, input, event: &SearchInputEvent, window, cx| match event {
                SearchInputEvent::Changed => cx.notify(),
                SearchInputEvent::Submit => {
                    let q = input.read(cx).text().trim().to_lowercase();
                    if q.is_empty() {
                        shell.focus_active_terminal(window, cx);
                        return;
                    }
                    // Prefer first matching visible project, otherwise restore first matching archived project
                    let visible_match = shell
                        .data
                        .projects
                        .iter()
                        .find(|p| !p.archived && project_matches_query(p, &q))
                        .and_then(|p| p.sessions.first().map(|s| s.id));
                    if let Some(sid) = visible_match {
                        input.update(cx, |i, cx| i.clear(cx));
                        shell.select_session(sid, window, cx);
                    } else if let Some(pid) = shell
                        .data
                        .projects
                        .iter()
                        .find(|p| p.archived && project_matches_query(p, &q))
                        .map(|p| p.id)
                    {
                        input.update(cx, |i, cx| i.clear(cx));
                        shell.restore_archived_project(pid, window, cx);
                    }
                }
                SearchInputEvent::Escape => {
                    shell.focus_active_terminal(window, cx);
                    cx.notify();
                }
            },
        );

        let sub_archived_search = cx.subscribe_in(
            &archived_search_input,
            window,
            |shell, input, event: &SearchInputEvent, window, cx| match event {
                SearchInputEvent::Changed => cx.notify(),
                SearchInputEvent::Submit => {
                    let q = input.read(cx).text().trim().to_lowercase();
                    if let Some(pid) = shell
                        .data
                        .projects
                        .iter()
                        .find(|p| p.archived && (q.is_empty() || project_matches_query(p, &q)))
                        .map(|p| p.id)
                    {
                        input.update(cx, |i, cx| i.clear(cx));
                        shell.restore_archived_project(pid, window, cx);
                    }
                }
                SearchInputEvent::Escape => {
                    shell.archived_projects_modal = false;
                    shell.focus_active_terminal(window, cx);
                    cx.notify();
                }
            },
        );

        // Collect all tabs persisted with an active AI resume command so they auto-resume when spawned
        let mut pending_auto_resume = HashSet::new();
        for p in &data.projects {
            for s in &p.sessions {
                for pane in s.layout.all_panes() {
                    for tab in &pane.tabs {
                        if tab.resume_command.is_some() {
                            pending_auto_resume.insert(tab.id);
                        }
                    }
                }
            }
        }

        let mut shell = Self {
            data,
            config,
            theme,
            terminals: HashMap::new(),
            browsers: HashMap::new(),
            previews: HashMap::new(),
            terminal_subs: HashMap::new(),
            terminal_meta: HashMap::new(),
            git_branches,
            rename_input: None,
            rename_sub: None,
            sidebar_search_input,
            archived_search_input,
            _search_subs: vec![sub_sidebar_search, sub_archived_search],
            file_tree: None,
            _file_tree_sub: None,
            drag_state: None,
            last_window_size: (1360.0, 860.0),
            ui_wakeup_tx,
            dirty_persistence: false,
            pending_archive: HashMap::new(),
            suggested_archive: None,
            pending_link: None,
            ai_summaries: HashMap::new(),
            agy_live_titles: HashMap::new(),
            pending_auto_resume,
            history_modal: None,
            pending_archive_project: None,
            archived_projects_modal: false,
            expanded_image_sessions: HashSet::new(),
            window_active: true,
            ipc_server: None,
            focus_handle,
        };

        // Spawn terminals for the initially active session immediately (instant launch!)
        shell.ensure_active_session_terminals(window, cx);
        shell.focus_active_terminal(window, cx);

        // Stagger-resume all other non-archived projects' persisted AI conversation tabs in the background
        // so you don't need to manually click each project after restarting One.
        let bg_resume_tabs: Vec<TerminalTab> = shell
            .data
            .projects
            .iter()
            .filter(|p| !p.archived)
            .flat_map(|p| p.sessions.iter())
            .flat_map(|s| s.layout.all_panes())
            .flat_map(|pane| pane.tabs.iter())
            .filter(|tab| tab.resume_command.is_some() && !shell.terminals.contains_key(&tab.id))
            .cloned()
            .collect();
        if !bg_resume_tabs.is_empty() {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(450))
                    .await;
                for tab in bg_resume_tabs {
                    let ok = this.update_in(cx, |shell, window, cx| {
                        if !shell.terminals.contains_key(&tab.id)
                            && shell.pending_auto_resume.contains(&tab.id)
                        {
                            shell.ensure_terminal_spawned(&tab, window, cx);
                        }
                    });
                    if ok.is_err() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(260))
                        .await;
                }
            })
            .detach();
        }

        shell.refresh_ai_conversations(cx);
        shell.start_background_loops(ui_wakeup_rx, cx);
        shell.start_ipc_server(window, cx);
        cx.observe_window_activation(window, |shell, window, _| {
            shell.window_active = window.is_window_active();
        })
        .detach();

        shell
    }

    fn start_ipc_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sock_path = ipc::default_socket_path();
        match IpcServer::start(sock_path) {
            Ok((server, ipc_rx)) => {
                self.ipc_server = Some(server);
                cx.spawn_in(window, async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(60))
                            .await;
                        let mut batch = Vec::new();
                        while let Ok(env) = ipc_rx.try_recv() {
                            batch.push(env);
                        }
                        if batch.is_empty() {
                            continue;
                        }
                        let ok = this.update_in(cx, |shell, window, cx| {
                            for env in batch {
                                let resp = shell.handle_ipc_request(env.request, window, cx);
                                let _ = env.reply.send(resp);
                            }
                        });
                        if ok.is_err() {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(err) => {
                eprintln!("One IPC socket init skipped: {}", err);
            }
        }
    }

    fn resolve_ipc_terminal(
        &self,
        session_id: Option<&str>,
        terminal_id: Option<&str>,
    ) -> Result<(SessionId, TerminalId), String> {
        if let Some(tid_str) = terminal_id {
            let tid = uuid::Uuid::parse_str(tid_str)
                .map_err(|_| format!("invalid terminal_id: {}", tid_str))?;
            for p in &self.data.projects {
                for s in &p.sessions {
                    if s.all_terminal_ids().contains(&tid) {
                        return Ok((s.id, tid));
                    }
                }
            }
            return Err(format!("terminal not found: {}", tid_str));
        }

        if let Some(sid_str) = session_id {
            let sid = uuid::Uuid::parse_str(sid_str)
                .map_err(|_| format!("invalid session_id: {}", sid_str))?;
            let (_, session) = self
                .data
                .find_session(sid)
                .ok_or_else(|| format!("session not found: {}", sid_str))?;
            let tid = session
                .active_terminal_id()
                .or_else(|| session.all_terminal_ids().into_iter().next())
                .ok_or_else(|| "session has no terminal".to_string())?;
            return Ok((sid, tid));
        }

        let (_, session) = self
            .data
            .active_session()
            .ok_or_else(|| "no active session".to_string())?;
        let tid = session
            .active_terminal_id()
            .or_else(|| session.all_terminal_ids().into_iter().next())
            .ok_or_else(|| "active session has no terminal".to_string())?;
        Ok((session.id, tid))
    }

    fn handle_ipc_request(
        &mut self,
        req: IpcRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> serde_json::Value {
        use serde_json::json;

        match req {
            IpcRequest::Ping | IpcRequest::SubscribeEvents => json!({ "ok": true }),
            IpcRequest::ListProjects { include_archived } => {
                let active_sid = self.data.active_session_id;
                let projects: Vec<_> = self
                    .data
                    .projects
                    .iter()
                    .filter(|p| include_archived || !p.archived)
                    .map(|p| {
                        let (ai_state, ai_proc, ai_count) = self.project_ai_state(p.id);
                        let branch = self.git_branches.get(&p.id).cloned().flatten();
                        let sessions: Vec<_> = p
                            .sessions
                            .iter()
                            .map(|s| {
                                let (status, fg_proc) = self.session_status(s.id);
                                let tids: Vec<String> = s
                                    .all_terminal_ids()
                                    .into_iter()
                                    .map(|id| id.to_string())
                                    .collect();
                                json!({
                                    "session_id": s.id.to_string(),
                                    "title": s.title,
                                    "active": active_sid == Some(s.id),
                                    "status": status.label(),
                                    "fg_process": fg_proc,
                                    "active_terminal_id": s.active_terminal_id().map(|id| id.to_string()),
                                    "terminal_ids": tids,
                                })
                            })
                            .collect();
                        json!({
                            "project_id": p.id.to_string(),
                            "name": p.name,
                            "root_path": p.root_path.as_ref().map(|r| r.to_string_lossy().into_owned()),
                            "branch": branch,
                            "archived": p.archived,
                            "ai_state": ai_state.label(),
                            "ai_sample_process": ai_proc,
                            "ai_count": ai_count,
                            "sessions": sessions,
                        })
                    })
                    .collect();
                json!({
                    "ok": true,
                    "active_session_id": active_sid.map(|id| id.to_string()),
                    "socket": self.ipc_server.as_ref().map(|s| s.socket_path().to_string_lossy().into_owned()),
                    "projects": projects,
                })
            }
            IpcRequest::ReadTerminal {
                session_id,
                terminal_id,
                lines,
            } => {
                match self.resolve_ipc_terminal(session_id.as_deref(), terminal_id.as_deref()) {
                    Ok((sid, tid)) => {
                        if let Some(view) = self.terminals.get(&tid) {
                            let content_lines = view.read(cx).read_recent_lines(lines);
                            let fg = self
                                .terminal_meta
                                .get(&tid)
                                .and_then(|m| m.fg_process.clone());
                            json!({
                                "ok": true,
                                "session_id": sid.to_string(),
                                "terminal_id": tid.to_string(),
                                "fg_process": fg,
                                "lines": content_lines,
                            })
                        } else {
                            json!({
                                "ok": false,
                                "error": "terminal not spawned yet (select its session first)",
                                "session_id": sid.to_string(),
                                "terminal_id": tid.to_string(),
                            })
                        }
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            IpcRequest::SendInput {
                session_id,
                terminal_id,
                text,
                enter,
            } => {
                match self.resolve_ipc_terminal(session_id.as_deref(), terminal_id.as_deref()) {
                    Ok((sid, tid)) => {
                        if !self.terminals.contains_key(&tid) {
                            self.select_session(sid, window, cx);
                        }
                        if let Some(view) = self.terminals.get(&tid).cloned() {
                            view.read(cx).write_raw_input(&text, enter);
                            json!({
                                "ok": true,
                                "session_id": sid.to_string(),
                                "terminal_id": tid.to_string(),
                            })
                        } else {
                            json!({ "ok": false, "error": "failed to access terminal" })
                        }
                    }
                    Err(e) => json!({ "ok": false, "error": e }),
                }
            }
            IpcRequest::OpenPath { path } => {
                let raw = path.trim();
                if raw.is_empty() {
                    return json!({ "ok": false, "error": "path is empty" });
                }
                let expanded = if let Some(rest) = raw.strip_prefix("~/") {
                    dirs::home_dir()
                        .map(|h| h.join(rest))
                        .unwrap_or_else(|| PathBuf::from(raw))
                } else {
                    PathBuf::from(raw)
                };
                if !expanded.exists() {
                    return json!({
                        "ok": false,
                        "error": format!("path does not exist: {}", expanded.display()),
                    });
                }
                let dir = if expanded.is_dir() {
                    expanded
                } else {
                    expanded
                        .parent()
                        .map(PathBuf::from)
                        .unwrap_or(expanded)
                };
                let (pid, sid) = self.data.add_or_focus_project(dir.clone());
                self.git_branches
                    .insert(pid, git::detect_git_branch(&dir));
                self.ensure_active_session_terminals(window, cx);
                self.focus_active_terminal(window, cx);
                self.refresh_ai_conversations(cx);
                self.mark_dirty();
                cx.notify();
                json!({
                    "ok": true,
                    "project_id": pid.to_string(),
                    "session_id": sid.to_string(),
                    "path": dir.to_string_lossy().into_owned(),
                })
            }
        }
    }

    fn start_background_loops(
        &mut self,
        ui_wakeup_rx: Receiver<TerminalId>,
        cx: &mut Context<Self>,
    ) {
        // 1. High-frequency frame-paced wakeup loop (~16ms) for smooth 60-120fps terminal output.
        // Only repaints terminals currently visible in the active session!
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;

                let mut woken = HashSet::new();
                while let Ok(id) = ui_wakeup_rx.try_recv() {
                    woken.insert(id);
                }
                if woken.is_empty() {
                    continue;
                }

                let ok = this.update(cx, |shell, cx| {
                    let visible = shell.visible_terminal_ids();
                    let mut sidebar_needs_refresh = false;
                    for id in woken {
                        if visible.contains(&id) {
                            if let Some(view) = shell.terminals.get(&id).cloned() {
                                view.update(cx, |v, cx| v.handle_wakeup(cx));
                            }
                        } else {
                            sidebar_needs_refresh = true;
                        }
                    }
                    if sidebar_needs_refresh {
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        // 2. Low-frequency status + git + persistence loop (700ms)
        cx.spawn(async move |this, cx| {
            let mut tick_count: u64 = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(700))
                    .await;
                tick_count += 1;

                let ok = this.update(cx, |shell, cx| {
                    let mut ui_changed = false;

                    // Inspect live status, titles, and CWDs of all running terminals
                    let visible_ids = shell.visible_terminal_ids();
                    let ids: Vec<TerminalId> = shell.terminals.keys().copied().collect();
                    for id in ids {
                        let Some(view) = shell.terminals.get(&id).cloned() else {
                            continue;
                        };
                        let (status, fg_process, osc_title, cwd, recent) = {
                            let v = view.read(cx);
                            let (st, fg) = v.inspect_status();
                            let title = v.latest_title();
                            let cwd = v.current_cwd();
                            (st, fg, title, cwd, v.is_recently_active())
                        };

                        // Sync dynamic tab title & CWD into workspace model and capture owner names + mute state
                        let mut owner_info: Option<(String, String, bool)> = None;
                        for project in &mut shell.data.projects {
                            for session in &mut project.sessions {
                                if let Some(tab) = session.layout.find_tab_mut(id) {
                                    owner_info = Some((
                                        project.name.clone(),
                                        session.title.clone(),
                                        project.notifications_muted,
                                    ));
                                    if let Some(new_cwd) = &cwd {
                                        if &tab.cwd != new_cwd {
                                            tab.cwd = new_cwd.clone();
                                            shell.dirty_persistence = true;
                                        }
                                    }
                                    let agy_live_title = if fg_process
                                        .as_deref()
                                        .is_some_and(|p| p.eq_ignore_ascii_case("agy"))
                                    {
                                        shell
                                            .agy_live_titles
                                            .get(&id)
                                            .map(|t| format!("agy · {}", t))
                                    } else {
                                        None
                                    };
                                    let desired_title = agy_live_title
                                        .or_else(|| {
                                            osc_title.clone().filter(|t| !t.trim().is_empty())
                                        })
                                        .or_else(|| fg_process.clone())
                                        .or_else(|| {
                                            tab.cwd
                                                .file_name()
                                                .and_then(|s| s.to_str())
                                                .map(|s| s.to_string())
                                        });
                                    if let Some(t) = desired_title {
                                        let short = truncate_chars(&t, 28);
                                        if tab.title != short {
                                            tab.title = short;
                                            ui_changed = true;
                                        }
                                    }
                                    // Only bump last_active_at when the terminal actually produced
                                    // recent output; idle long-running AI CLIs (agy/codex) shouldn't
                                    // keep resetting the timestamp to "刚刚" every 700ms.
                                    if recent {
                                        session.touch();
                                    }
                                }
                            }
                        }

                        let prev = shell.terminal_meta.entry(id).or_default();
                        if prev.status != status
                            || prev.fg_process != fg_process
                            || prev.recent_output != recent
                        {
                            prev.status = status;
                            prev.fg_process = fg_process.clone();
                            prev.recent_output = recent;
                            ui_changed = true;
                        }

                        // Detect AI conversation completion / attention -> notify only when in background or non-active session
                        let is_watched_in_foreground =
                            shell.window_active && visible_ids.contains(&id);
                        if let Some(ai_proc) = fg_process.as_deref().filter(|n| is_ai_process(n)) {
                            let mut trigger: Option<(&'static str, &'static str)> = None;
                            if status == TerminalStatus::Attention {
                                if !prev.ai_notified_attention {
                                    prev.ai_notified_attention = true;
                                    trigger = Some(("需要处理", "AI 对话正在等待你的确认或输入"));
                                }
                            } else {
                                prev.ai_notified_attention = false;
                            }

                            if recent {
                                prev.ai_active_ticks = prev.ai_active_ticks.saturating_add(1);
                                prev.ai_idle_ticks = 0;
                                if prev.ai_active_ticks >= 4 {
                                    prev.ai_notified_idle = false;
                                    if prev.unread_completed {
                                        prev.unread_completed = false;
                                        ui_changed = true;
                                    }
                                }
                            } else if prev.ai_active_ticks >= 4 && !prev.ai_notified_idle {
                                prev.ai_idle_ticks = prev.ai_idle_ticks.saturating_add(1);
                                if prev.ai_idle_ticks >= 3 {
                                    prev.ai_notified_idle = true;
                                    prev.ai_active_ticks = 0;
                                    if trigger.is_none() {
                                        trigger = Some(("已完成", "AI 对话已完成，可以回来查看结果"));
                                    }
                                }
                            } else if prev.ai_active_ticks < 4 {
                                prev.ai_active_ticks = 0;
                            }

                            if let Some((tag, body)) = trigger {
                                if !is_watched_in_foreground && !prev.unread_completed {
                                    prev.unread_completed = true;
                                    ui_changed = true;
                                }
                                let (proj_name, sess_title, proj_muted) = owner_info
                                    .unwrap_or_else(|| {
                                        ("工作区".to_string(), "会话".to_string(), false)
                                    });
                                if let Some(ref ipc_server) = shell.ipc_server {
                                    ipc_server.broadcast_event(serde_json::json!({
                                        "event": "ai_attention",
                                        "tag": tag,
                                        "message": body,
                                        "project_name": proj_name,
                                        "session_title": sess_title,
                                        "terminal_id": id.to_string(),
                                        "process": ai_proc,
                                        "timestamp": ipc::now_unix_secs(),
                                    }));
                                }
                                if shell.data.notify_on_complete
                                    && !proj_muted
                                    && !is_watched_in_foreground
                                {
                                    notify::send_notification(
                                        format!("One · {}", proj_name),
                                        format!("{} · {} {}", sess_title, ai_proc, tag),
                                        body,
                                    );
                                }
                            }
                        } else {
                            prev.ai_active_ticks = 0;
                            prev.ai_idle_ticks = 0;
                            prev.ai_notified_idle = false;
                            prev.ai_notified_attention = false;
                        }

                        // If a terminal stays idle at a plain shell prompt (~4.2s) with no foreground
                        // process and no pending startup auto-resume, clear its persisted `resume_command`
                        // so exited conversations won't unexpectedly re-open on next restart.
                        if fg_process.is_none() && !shell.pending_auto_resume.contains(&id) {
                            prev.shell_idle_ticks = prev.shell_idle_ticks.saturating_add(1);
                            if prev.shell_idle_ticks == 6 {
                                for project in &mut shell.data.projects {
                                    for session in &mut project.sessions {
                                        if let Some(tab) = session.layout.find_tab_mut(id) {
                                            if tab.resume_command.take().is_some() {
                                                shell.dirty_persistence = true;
                                            }
                                        }
                                    }
                                }
                            }
                        } else {
                            prev.shell_idle_ticks = 0;
                        }
                    }

                    // Every ~2.1s, refresh live AGY CLI conversation titles (via presence lock -> SQLite)
                    if tick_count % 3 == 0 {
                        shell.refresh_agy_live_titles(cx);
                    }
                    // Every ~31s, repaint so relative timestamps ("刚刚" -> "1分") stay fresh
                    if tick_count % 45 == 0 {
                        ui_changed = true;
                    }

                    // Sync embedded browser page titles & current URLs back into tab headers
                    let browser_ids: Vec<TerminalId> = shell.browsers.keys().copied().collect();
                    for bid in browser_ids {
                        let Some(bview) = shell.browsers.get(&bid).cloned() else {
                            continue;
                        };
                        let (b_title, b_url) = {
                            let bv = bview.read(cx);
                            (bv.latest_title(), bv.url())
                        };
                        for project in &mut shell.data.projects {
                            for session in &mut project.sessions {
                                if let Some(tab) = session.layout.find_tab_mut(bid) {
                                    if let Some(ref title) = b_title {
                                        let short = truncate_chars(title, 26);
                                        if tab.title != short {
                                            tab.title = short;
                                            ui_changed = true;
                                        }
                                    }
                                    if let TabKind::Browser { url } = &mut tab.kind {
                                        if *url != b_url {
                                            *url = b_url.clone();
                                            shell.dirty_persistence = true;
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // Auto-archive sessions in unbound projects when terminal `cd`s into a project dir,
                    // and compute manual 1-click archive suggestion for already-bound projects.
                    if shell.process_cwd_archiving() {
                        shell.refresh_ai_conversations(cx);
                        ui_changed = true;
                    }

                    // Refresh git branches every ~2.8s (pure file read, zero subprocesses)
                    if tick_count % 4 == 0 {
                        for project in &shell.data.projects {
                            let branch = project
                                .root_path
                                .as_deref()
                                .and_then(git::detect_git_branch);
                            let entry = shell.git_branches.entry(project.id).or_insert(None);
                            if *entry != branch {
                                *entry = branch;
                                ui_changed = true;
                            }
                        }
                    }

                    // Refresh Codex / Agy CLI / Agy Desktop conversation counts off-thread every ~7s
                    if tick_count % 10 == 0 {
                        shell.refresh_ai_conversations(cx);
                    }

                    if shell.dirty_persistence {
                        let _ = persistence::save_workspace(&shell.data);
                        shell.dirty_persistence = false;
                    }

                    if ui_changed {
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.dirty_persistence = true;
    }

    pub(crate) fn visible_terminal_ids(&self) -> HashSet<TerminalId> {
        let mut set = HashSet::new();
        if let Some((_, session)) = self.data.active_session() {
            for pane in session.layout.all_panes() {
                if let Some(tab) = pane.active_tab() {
                    set.insert(tab.id);
                }
            }
        }
        set
    }

    pub(crate) fn ensure_terminal_spawned(
        &mut self,
        tab: &TerminalTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let TabKind::Browser { url } = &tab.kind {
            if self.browsers.contains_key(&tab.id) {
                return;
            }
            let id = tab.id;
            let url = url.clone();
            let theme = self.theme.clone();
            let entity = cx.new(|_| BrowserView::new(id, url, theme));
            self.browsers.insert(id, entity);
            return;
        }

        if let TabKind::FilePreview {
            path,
            line_start,
            line_end,
        } = &tab.kind
        {
            if self.previews.contains_key(&tab.id) {
                return;
            }
            let id = tab.id;
            let path = path.clone();
            let ls = *line_start;
            let le = *line_end;
            let font_family = self.config.font_family.clone();
            let font_size = self.data.font_size;
            let theme = self.theme.clone();
            let entity = cx.new(|cx| {
                FilePreviewView::new(id, path, ls, le, font_family, font_size, theme, cx)
            });
            self.previews.insert(id, entity);
            return;
        }

        if self.terminals.contains_key(&tab.id) {
            return;
        }
        let id = tab.id;
        let cwd = tab.cwd.clone();
        let scrollback = self.config.scrollback_lines;
        let font_family = self.config.font_family.clone();
        let font_size = self.data.font_size;
        let line_height_mult = self.config.line_height_multiplier;
        let theme = self.theme.clone();
        let wakeup_tx = self.ui_wakeup_tx.clone();

        let entity: Entity<TerminalView> = cx.new(|cx| {
            TerminalView::new(
                id,
                cwd,
                scrollback,
                font_family,
                font_size,
                line_height_mult,
                theme,
                wakeup_tx,
                cx,
            )
            .expect("failed to spawn terminal PTY")
        });

        let sub = cx.subscribe_in(&entity, window, |shell, _, event: &TerminalViewEvent, window, cx| {
            match event {
                TerminalViewEvent::Clicked(term_id) => {
                    shell.on_terminal_clicked(*term_id, cx);
                }
                TerminalViewEvent::LinkClicked { url, alt_pressed } => {
                    shell.on_terminal_link_clicked(url.clone(), *alt_pressed, window, cx);
                }
                TerminalViewEvent::LinkRightClicked { url } => {
                    shell.on_terminal_link_right_clicked(url.clone(), cx);
                }
                TerminalViewEvent::PastedImagesChanged => {
                    cx.notify();
                }
            }
        });
        self.terminals.insert(id, entity);
        self.terminal_subs.insert(id, sub);
        self.terminal_meta.insert(id, RuntimeTerminalMeta::default());

        // Auto-resume persisted AI CLI conversation (agy / codex) after restart.
        // Wait until zsh finishes `.zshrc` initialization (prompt rendered & no child process)
        // so early bytes are never swallowed during shell startup (e.g. "agy" -> "gy").
        if self.pending_auto_resume.contains(&id) {
            if let Some(cmd) = tab.resume_command.clone() {
                cx.spawn(async move |this, cx| {
                    let mut idle_ready_streak: u8 = 0;
                    for _ in 0..70 {
                        cx.background_executor()
                            .timer(Duration::from_millis(180))
                            .await;
                        let mut alive = false;
                        let mut ready_now = false;
                        let ok = this.update(cx, |shell, cx| {
                            if let Some(view) = shell.terminals.get(&id).cloned() {
                                alive = true;
                                let v = view.read(cx);
                                let has_output = !v.read_recent_lines(8).is_empty();
                                let (_, fg) = v.inspect_status();
                                ready_now = has_output && fg.is_none();
                            }
                        });
                        if ok.is_err() || !alive {
                            return;
                        }
                        if ready_now {
                            idle_ready_streak = idle_ready_streak.saturating_add(1);
                            if idle_ready_streak >= 2 {
                                break;
                            }
                        } else {
                            idle_ready_streak = 0;
                        }
                    }

                    cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    let safe_cmd = format!(" {}", cmd.trim_start());
                    let _ = this.update(cx, |shell, cx| {
                        shell.pending_auto_resume.remove(&id);
                        if let Some(view) = shell.terminals.get(&id).cloned() {
                            view.update(cx, |v, _| v.send_command(&safe_cmd));
                        }
                    });
                })
                .detach();
            } else {
                self.pending_auto_resume.remove(&id);
            }
        }
    }

    pub(crate) fn ensure_active_session_terminals(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs_to_spawn: Vec<TerminalTab> = self
            .data
            .active_session()
            .map(|(_, session)| {
                session
                    .layout
                    .all_panes()
                    .into_iter()
                    .filter_map(|p| p.active_tab().cloned())
                    .collect()
            })
            .unwrap_or_default();

        for tab in tabs_to_spawn {
            self.ensure_terminal_spawned(&tab, window, cx);
        }
    }

    pub(crate) fn focus_active_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Ensure any native WKWebView releases AppKit firstResponder back to GPUI
        for browser in self.browsers.values() {
            browser.read(cx).release_focus_to_parent();
        }
        if let Some((_, session)) = self.data.active_session() {
            if let Some(term_id) = session.active_terminal_id() {
                if let Some(view) = self.terminals.get(&term_id).cloned() {
                    let fh = view.read(cx).focus_handle(cx);
                    view.update(cx, |v, cx| {
                        v.clear_attention();
                        v.handle_wakeup(cx);
                    });
                    window.focus(&fh, cx);
                }
            }
        }
    }

    fn on_terminal_clicked(&mut self, terminal_id: TerminalId, cx: &mut Context<Self>) {
        for browser in self.browsers.values() {
            browser.read(cx).release_focus_to_parent();
        }
        let mut changed = false;
        if let Some(session) = self.data.active_session_mut() {
            for pane in session.layout.all_panes() {
                if pane.tabs.iter().any(|t| t.id == terminal_id) {
                    if session.focused_pane_id != pane.id {
                        session.focused_pane_id = pane.id;
                        changed = true;
                    }
                    break;
                }
            }
            session.touch();
        }
        if let Some(meta) = self.terminal_meta.get_mut(&terminal_id) {
            if meta.status == TerminalStatus::Attention {
                meta.status = TerminalStatus::Idle;
                changed = true;
            }
            if meta.unread_completed {
                meta.unread_completed = false;
                changed = true;
            }
        }
        if changed {
            self.mark_dirty();
            cx.notify();
        }
    }

    fn on_terminal_link_clicked(
        &mut self,
        url: String,
        alt_pressed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if url.starts_with("http://") || url.starts_with("https://") {
            match (self.data.link_open_mode, alt_pressed) {
                (LinkOpenMode::InApp, false) | (LinkOpenMode::External, true) => {
                    self.open_url_in_app_browser(url, window, cx);
                }
                (LinkOpenMode::External, false) | (LinkOpenMode::InApp, true) => {
                    browser_view::open_in_system_default(&url);
                }
                (LinkOpenMode::Ask, _) => {
                    self.pending_link = Some(url);
                    cx.notify();
                }
            }
            return;
        }

        // Local file link (`file://...#L48-L52`, `~/...`, `/...`, or relative path)
        let (live_cwd, proj_root) = match self.data.active_session() {
            Some((proj, session)) => {
                let pane_id = session.focused_pane_id;
                let live = self.current_cwd_for_pane(pane_id, cx);
                (
                    if live.is_dir() { Some(live) } else { None },
                    Some(proj.effective_root()),
                )
            }
            None => (None, None),
        };

        let parsed = live_cwd
            .as_deref()
            .and_then(|d| file_link::parse_file_link(&url, Some(d)))
            .or_else(|| {
                proj_root
                    .as_deref()
                    .and_then(|d| file_link::parse_file_link(&url, Some(d)))
            });

        if let Some(target) = parsed {
            if target.path.is_dir() || file_link::is_external_only_binary(&target.path) {
                browser_view::reveal_local_path(&target.path);
            } else if alt_pressed {
                browser_view::reveal_local_path(&target.path);
            } else {
                self.open_file_in_preview_pane(target, window, cx);
            }
            return;
        }

        browser_view::open_in_system_default(&url);
    }

    fn on_terminal_link_right_clicked(&mut self, url: String, cx: &mut Context<Self>) {
        if url.starts_with("http://") || url.starts_with("https://") {
            browser_view::open_in_system_default(&url);
            return;
        }

        let (live_cwd, proj_root) = match self.data.active_session() {
            Some((proj, session)) => {
                let pane_id = session.focused_pane_id;
                let live = self.current_cwd_for_pane(pane_id, cx);
                (
                    if live.is_dir() { Some(live) } else { None },
                    Some(proj.effective_root()),
                )
            }
            None => (None, None),
        };

        let parsed = live_cwd
            .as_deref()
            .and_then(|d| file_link::parse_file_link(&url, Some(d)))
            .or_else(|| {
                proj_root
                    .as_deref()
                    .and_then(|d| file_link::parse_file_link(&url, Some(d)))
            });

        if let Some(target) = parsed {
            browser_view::reveal_local_path(&target.path);
        }
    }

    pub(crate) fn open_file_in_preview_pane(
        &mut self,
        target: FileLinkTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target_norm = target
            .path
            .canonicalize()
            .unwrap_or_else(|_| target.path.clone());

        // 1. If the exact same file is already open in a preview tab in the active session,
        // focus that tab, reload from disk, and jump straight to the new line range!
        let existing_same_file: Option<(PaneId, usize, TerminalId)> =
            self.data.active_session().and_then(|(_, session)| {
                for pane in session.layout.all_panes() {
                    for (idx, tab) in pane.tabs.iter().enumerate() {
                        if let TabKind::FilePreview { path, .. } = &tab.kind {
                            let pn = path.canonicalize().unwrap_or_else(|_| path.clone());
                            if pn == target_norm {
                                return Some((pane.id, idx, tab.id));
                            }
                        }
                    }
                }
                None
            });

        if let Some((pane_id, tab_idx, tab_id)) = existing_same_file {
            if let Some(session) = self.data.active_session_mut() {
                session.focused_pane_id = pane_id;
                if let Some(pane) = session.layout.pane_mut(pane_id) {
                    pane.select_tab(tab_idx);
                    if let Some(tab) = pane.tabs.get_mut(tab_idx) {
                        tab.kind = TabKind::FilePreview {
                            path: target.path.clone(),
                            line_start: target.line_start,
                            line_end: target.line_end,
                        };
                    }
                }
                session.touch();
            }
            if let Some(view) = self.previews.get(&tab_id).cloned() {
                view.update(cx, |v, cx| {
                    v.reload_and_jump(target.line_start, target.line_end, cx);
                });
            }
            self.ensure_active_session_terminals(window, cx);
            self.reveal_active_preview_in_file_tree(cx);
            self.mark_dirty();
            cx.notify();
            return;
        }

        // 2. Otherwise reuse an existing right-side Preview/Browser pane, or split right!
        let preview_tab =
            TerminalTab::new_file_preview(target.path, target.line_start, target.line_end);
        let tab_clone = preview_tab.clone();

        let existing_side_pane = self.data.active_session().and_then(|(_, session)| {
            session
                .layout
                .all_panes()
                .into_iter()
                .find(|p| p.tabs.iter().any(|t| t.is_side_panel()))
                .map(|p| p.id)
        });

        if let Some(side_pane_id) = existing_side_pane {
            if let Some(session) = self.data.active_session_mut() {
                if let Some(pane) = session.layout.pane_mut(side_pane_id) {
                    pane.add_tab(preview_tab);
                }
                session.focused_pane_id = side_pane_id;
                session.touch();
            }
        } else {
            let new_pane = Pane::new(preview_tab);
            let new_pane_id = new_pane.id;
            if let Some(session) = self.data.active_session_mut() {
                session.layout.dock_at_right_edge(new_pane, 0.68);
                session.focused_pane_id = new_pane_id;
                session.touch();
            }
        }

        self.ensure_terminal_spawned(&tab_clone, window, cx);
        self.reveal_active_preview_in_file_tree(cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn open_url_in_app_browser(
        &mut self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_link = None;
        let browser_tab = TerminalTab::new_browser(url.clone());
        let tab_clone = browser_tab.clone();

        // Reuse an existing browser pane in the current session if one exists (like Image 2);
        // otherwise split the focused pane horizontally to the right!
        let existing_browser_pane = self.data.active_session().and_then(|(_, session)| {
            session
                .layout
                .all_panes()
                .into_iter()
                .find(|p| p.tabs.iter().any(|t| t.is_side_panel()))
                .map(|p| p.id)
        });

        if let Some(browser_pane_id) = existing_browser_pane {
            if let Some(session) = self.data.active_session_mut() {
                if let Some(pane) = session.layout.pane_mut(browser_pane_id) {
                    pane.add_tab(browser_tab);
                }
                session.focused_pane_id = browser_pane_id;
                session.touch();
            }
        } else {
            let new_pane = Pane::new(browser_tab);
            let new_pane_id = new_pane.id;
            if let Some(session) = self.data.active_session_mut() {
                session.layout.dock_at_right_edge(new_pane, 0.68);
                session.focused_pane_id = new_pane_id;
                session.touch();
            }
        }

        self.ensure_terminal_spawned(&tab_clone, window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn cycle_link_open_mode(&mut self, cx: &mut Context<Self>) {
        self.data.link_open_mode = self.data.link_open_mode.cycle();
        self.mark_dirty();
        cx.notify();
    }

    // --- Project & Session Operations ---

    /// Inspect active terminals' CWDs to:
    /// 1. Auto-archive sessions in unbound projects (`root_path == None`) into existing or newly-created projects (debounced ~1.4s).
    /// 2. Offer a 1-click suggestion pill in the titlebar when a bound project's active session `cd`s into a different project.
    fn process_cwd_archiving(&mut self) -> bool {
        let mut changed = false;
        let existing_roots = self.data.existing_project_roots();

        // 1. Auto-archive unbound project sessions when enabled
        if self.data.auto_archive {
            let mut candidates: Vec<(SessionId, PathBuf)> = Vec::new();
            for project in &self.data.projects {
                if project.root_path.is_some() {
                    continue;
                }
                for session in &project.sessions {
                    let mut resolved: Option<PathBuf> = None;
                    for pane in session.layout.all_panes() {
                        if let Some(tab) = pane.active_tab() {
                            if tab.is_side_panel() {
                                continue;
                            }
                            if let Some(root) =
                                project_detect::resolve_project_root(&tab.cwd, &existing_roots)
                            {
                                resolved = Some(root);
                                break;
                            }
                        }
                    }
                    if let Some(root) = resolved {
                        candidates.push((session.id, root));
                    } else {
                        self.pending_archive.remove(&session.id);
                    }
                }
            }

            let mut ready_to_archive: Vec<(SessionId, PathBuf)> = Vec::new();
            for (sid, root) in candidates {
                let entry = self
                    .pending_archive
                    .entry(sid)
                    .or_insert_with(|| (root.clone(), 0));
                if entry.0 == root {
                    entry.1 = entry.1.saturating_add(1);
                } else {
                    *entry = (root.clone(), 1);
                }
                if entry.1 >= 2 {
                    ready_to_archive.push((sid, root));
                }
            }

            for (sid, root) in ready_to_archive {
                self.pending_archive.remove(&sid);
                if let Some((target_pid, _created)) =
                    self.data.archive_session_to_path(sid, root.clone())
                {
                    let br = git::detect_git_branch(&root);
                    self.git_branches.insert(target_pid, br);
                    self.dirty_persistence = true;
                    changed = true;
                }
            }
        } else if !self.pending_archive.is_empty() {
            self.pending_archive.clear();
        }

        // 2. Manual 1-click suggestion for active session when already inside a bound project
        let next_suggestion = self.data.active_session().and_then(|(proj, session)| {
            let proj_root = proj.root_path.as_ref()?;
            let proj_norm = proj_root
                .canonicalize()
                .unwrap_or_else(|_| proj_root.clone());
            let active_tab = session.focused_pane()?.active_tab()?;
            let resolved = project_detect::resolve_project_root(&active_tab.cwd, &existing_roots)?;
            let res_norm = resolved.canonicalize().unwrap_or_else(|_| resolved.clone());
            if res_norm != proj_norm {
                Some((session.id, resolved))
            } else {
                None
            }
        });
        if self.suggested_archive != next_suggestion {
            self.suggested_archive = next_suggestion;
            changed = true;
        }

        changed
    }

    pub(crate) fn create_blank_project_and_rename(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (project_id, _) = self.data.create_blank_project();
        self.git_branches.insert(project_id, None);
        self.ensure_active_session_terminals(window, cx);
        self.mark_dirty();
        self.start_rename(RenameTarget::Project(project_id), window, cx);
    }

    pub(crate) fn open_bind_project_dir_picker(
        &mut self,
        project_id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(SharedString::from("绑定项目目录")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                if let Some(path) = paths.into_iter().next() {
                    let _ = this.update_in(cx, |shell, _window, cx| {
                        shell
                            .data
                            .bind_project_path(project_id, Some(path.clone()));
                        shell
                            .git_branches
                            .insert(project_id, git::detect_git_branch(&path));
                        shell.refresh_ai_conversations(cx);
                        shell.mark_dirty();
                        cx.notify();
                    });
                }
            }
        })
        .detach();
    }

    pub(crate) fn archive_session_to_suggested(
        &mut self,
        session_id: SessionId,
        target_root: PathBuf,
        cx: &mut Context<Self>,
    ) {
        if let Some((target_pid, _)) = self
            .data
            .archive_session_to_path(session_id, target_root.clone())
        {
            self.git_branches
                .insert(target_pid, git::detect_git_branch(&target_root));
            self.suggested_archive = None;
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn toggle_auto_archive(&mut self, cx: &mut Context<Self>) {
        self.data.auto_archive = !self.data.auto_archive;
        self.pending_archive.clear();
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn toggle_notify_on_complete(&mut self, cx: &mut Context<Self>) {
        self.data.notify_on_complete = !self.data.notify_on_complete;
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn toggle_project_mute(&mut self, project_id: ProjectId, cx: &mut Context<Self>) {
        if let Some(p) = self.data.projects.iter_mut().find(|p| p.id == project_id) {
            p.notifications_muted = !p.notifications_muted;
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn open_project_in_finder(&self, project_id: ProjectId) {
        if let Some(p) = self.data.projects.iter().find(|p| p.id == project_id) {
            let dir = p.effective_root();
            browser_view::reveal_local_path(&dir);
        }
    }

    pub(crate) fn toggle_file_tree(
        &mut self,
        project_id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(existing) = &self.file_tree {
            if existing.read(cx).project_id == project_id {
                self.file_tree = None;
                self._file_tree_sub = None;
                cx.notify();
                return;
            }
        }
        let Some((name, root)) = self
            .data
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| (p.name.clone(), p.effective_root()))
        else {
            return;
        };

        let preview_path = self.active_preview_file_path();
        if let Some(existing) = self.file_tree.clone() {
            existing.update(cx, |panel, cx| {
                panel.switch_project(project_id, name, root);
                if let Some(ref p) = preview_path {
                    panel.reveal_path(p);
                }
                cx.notify();
            });
            cx.notify();
            return;
        }

        let theme = self.theme.clone();
        let panel = cx.new(|cx| {
            let mut p = FileTreePanel::new(project_id, name, root, theme, cx);
            if let Some(ref preview) = preview_path {
                p.reveal_path(preview);
            }
            p
        });
        let sub = cx.subscribe_in(
            &panel,
            window,
            |shell, _, event: &FileTreeEvent, window, cx| match event {
                FileTreeEvent::OpenFile(path) => {
                    if file_link::is_external_only_binary(path) {
                        browser_view::reveal_local_path(path);
                    } else {
                        shell.open_file_in_preview_pane(
                            FileLinkTarget {
                                path: path.clone(),
                                line_start: None,
                                line_end: None,
                            },
                            window,
                            cx,
                        );
                        if let Some(view) = shell.active_preview_entity() {
                            view.update(cx, |v, cx| v.set_diff_mode(false, None, cx));
                        }
                    }
                }
                FileTreeEvent::OpenDiff { repo_root, path } => {
                    shell.open_file_in_preview_pane(
                        FileLinkTarget {
                            path: path.clone(),
                            line_start: None,
                            line_end: None,
                        },
                        window,
                        cx,
                    );
                    if let Some(view) = shell.active_preview_entity() {
                        view.update(cx, |v, cx| {
                            v.set_diff_mode(true, Some(repo_root.clone()), cx);
                        });
                    }
                }
                FileTreeEvent::RevealInFinder(path) => {
                    browser_view::reveal_local_path(path);
                }
                FileTreeEvent::Close => {
                    shell.file_tree = None;
                    shell._file_tree_sub = None;
                    cx.notify();
                }
            },
        );
        self.file_tree = Some(panel);
        self._file_tree_sub = Some(sub);
        cx.notify();
    }

    pub(crate) fn active_preview_entity(&self) -> Option<Entity<FilePreviewView>> {
        let (_, session) = self.data.active_session()?;
        if let Some(pane) = session.layout.pane(session.focused_pane_id) {
            if let Some(tab) = pane.active_tab() {
                if matches!(tab.kind, TabKind::FilePreview { .. }) {
                    if let Some(v) = self.previews.get(&tab.id) {
                        return Some(v.clone());
                    }
                }
            }
        }
        for pane in session.layout.all_panes() {
            if let Some(tab) = pane.active_tab() {
                if matches!(tab.kind, TabKind::FilePreview { .. }) {
                    if let Some(v) = self.previews.get(&tab.id) {
                        return Some(v.clone());
                    }
                }
            }
        }
        None
    }

    pub(crate) fn active_preview_file_path(&self) -> Option<PathBuf> {
        let (_, session) = self.data.active_session()?;
        // Prefer the focused pane if it's currently showing a FilePreview tab
        if let Some(pane) = session.layout.pane(session.focused_pane_id) {
            if let Some(TabKind::FilePreview { path, .. }) = pane.active_tab().map(|t| &t.kind) {
                return Some(path.clone());
            }
        }
        // Otherwise check any pane in the active session whose active tab is a FilePreview
        for pane in session.layout.all_panes() {
            if let Some(TabKind::FilePreview { path, .. }) = pane.active_tab().map(|t| &t.kind) {
                return Some(path.clone());
            }
        }
        None
    }

    pub(crate) fn reveal_active_preview_in_file_tree(&self, cx: &mut Context<Self>) {
        let Some(existing) = self.file_tree.clone() else {
            return;
        };
        let Some(path) = self.active_preview_file_path() else {
            return;
        };
        existing.update(cx, |panel, cx| {
            if panel.reveal_path(&path) {
                cx.notify();
            }
        });
    }

    pub(crate) fn sync_file_tree_to_active_project(&mut self, cx: &mut Context<Self>) {
        let Some(existing) = self.file_tree.clone() else {
            return;
        };
        let Some((proj, _)) = self.data.active_session() else {
            return;
        };
        let pid = proj.id;
        let name = proj.name.clone();
        let root = proj.effective_root();
        existing.update(cx, |panel, cx| {
            if panel.project_id != pid || panel.root_path != root {
                panel.switch_project(pid, name, root);
                cx.notify();
            }
        });
    }

    pub(crate) fn toggle_session_images_expanded(
        &mut self,
        session_id: SessionId,
        cx: &mut Context<Self>,
    ) {
        if !self.expanded_image_sessions.remove(&session_id) {
            self.expanded_image_sessions.insert(session_id);
        }
        cx.notify();
    }

    pub(crate) fn refresh_agy_live_titles(&self, cx: &mut Context<Self>) {
        let mut agy_targets: Vec<(TerminalId, u32)> = Vec::new();
        let mut codex_targets: Vec<(TerminalId, u32, Option<PathBuf>, Option<String>)> = Vec::new();
        for (&tid, view) in &self.terminals {
            let v = view.read(cx);
            if let Some((pid, name)) = v.active_child_process() {
                if name.eq_ignore_ascii_case("agy") {
                    agy_targets.push((tid, pid));
                } else if name.eq_ignore_ascii_case("codex") {
                    codex_targets.push((tid, pid, v.current_cwd(), v.latest_title()));
                }
            }
        }
        if agy_targets.is_empty() && codex_targets.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let (resolved_titles, resolved_resumes): (
                HashMap<TerminalId, String>,
                HashMap<TerminalId, String>,
            ) = cx
                .background_executor()
                .spawn(async move {
                    let mut tid_to_cid: Vec<(TerminalId, String)> = Vec::new();
                    let mut cids: Vec<String> = Vec::new();
                    let mut resumes: HashMap<TerminalId, String> = HashMap::new();

                    for (tid, pid) in agy_targets {
                        if let Some(cid) = crate::terminal::platform::get_agy_conversation_id(pid) {
                            resumes.insert(tid, format!("agy --resume {}", cid));
                            cids.push(cid.clone());
                            tid_to_cid.push((tid, cid));
                        }
                    }

                    for (tid, pid, cwd, osc_title) in codex_targets {
                        let mut thread_id: Option<String> = None;
                        if let Some(args) = crate::terminal::platform::get_process_args(pid) {
                            if let Some(pos) = args.iter().position(|a| a == "resume") {
                                if let Some(cand) = args.get(pos + 1) {
                                    if !cand.starts_with('-') && cand.len() >= 8 {
                                        thread_id = Some(cand.clone());
                                    }
                                }
                            }
                        }
                        if thread_id.is_none() {
                            if let Some(dir) = cwd.as_deref() {
                                thread_id = ai_conversations::lookup_codex_thread_id(
                                    dir,
                                    osc_title.as_deref(),
                                );
                            }
                        }
                        if let Some(cid) = thread_id {
                            resumes.insert(tid, format!("codex resume {}", cid));
                        }
                    }

                    let titles = ai_conversations::lookup_agy_cli_titles(&cids);
                    let mut title_map = HashMap::new();
                    for (tid, cid) in tid_to_cid {
                        if let Some(title) = titles.get(&cid) {
                            title_map.insert(tid, title.clone());
                        }
                    }
                    (title_map, resumes)
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                let mut changed = false;
                if shell.agy_live_titles != resolved_titles {
                    shell.agy_live_titles = resolved_titles;
                    changed = true;
                }
                for (tid, cmd) in resolved_resumes {
                    for project in &mut shell.data.projects {
                        for session in &mut project.sessions {
                            if let Some(tab) = session.layout.find_tab_mut(tid) {
                                if tab.resume_command.as_deref() != Some(cmd.as_str()) {
                                    tab.resume_command = Some(cmd.clone());
                                    shell.dirty_persistence = true;
                                }
                            }
                        }
                    }
                }
                if changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn refresh_ai_conversations(&self, cx: &mut Context<Self>) {
        let project_roots: Vec<(ProjectId, PathBuf)> = self
            .data
            .projects
            .iter()
            .filter_map(|p| p.root_path.clone().map(|root| (p.id, root)))
            .collect();
        if project_roots.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    ai_conversations::scan_projects_ai_conversations(&project_roots)
                })
                .await;
            let _ = this.update(cx, |shell, cx| {
                let merged = ai_conversations::merge_scan_outcome(&shell.ai_summaries, outcome);
                if shell.ai_summaries != merged {
                    shell.ai_summaries = merged;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_history_modal(&mut self, project_id: ProjectId, cx: &mut Context<Self>) {
        self.history_modal = Some(project_id);
        self.refresh_ai_conversations(cx);
        cx.notify();
    }

    pub(crate) fn open_ai_conversation_in_terminal(
        &mut self,
        project_id: ProjectId,
        item: AiConversationItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cmd) = item.source.resume_command(&item.id) else {
            return;
        };

        // Prefer the currently active session if it already belongs to `project_id`;
        // otherwise select the project's first session (or create one).
        let current_active_sid = self.data.active_session_id;
        let target_session_id = self
            .data
            .projects
            .iter_mut()
            .find(|p| p.id == project_id)
            .map(|p| {
                p.collapsed = false;
                if let Some(cur) = current_active_sid {
                    if p.sessions.iter().any(|s| s.id == cur) {
                        return cur;
                    }
                }
                if let Some(s) = p.sessions.first() {
                    s.id
                } else {
                    p.add_session(Some(item.title.clone())).id
                }
            });

        let Some(sid) = target_session_id else {
            return;
        };
        self.data.active_session_id = Some(sid);

        let cwd = self
            .data
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| p.effective_root())
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from("/")));

        let tab_title = truncate_chars(
            &format!("{} · {}", item.source.short_label(), item.title),
            26,
        );

        // Reuse an idle terminal tab in the currently focused pane when available
        // (preferring the active tab first, then any other idle tab in that pane)
        // so restoring history doesn't spawn unnecessary shells.
        let is_idle_terminal = |tab: &TerminalTab| -> bool {
            if tab.is_side_panel() {
                return false;
            }
            match self.terminal_meta.get(&tab.id) {
                None => true,
                Some(meta) => {
                    meta.fg_process.is_none() && meta.status != TerminalStatus::Exited
                }
            }
        };

        let reusable_idx: Option<(PaneId, usize, TerminalTab)> =
            self.data.find_session(sid).and_then(|(_, session)| {
                let pane_id = session.focused_pane_id;
                let pane = session.layout.pane(pane_id)?;
                if let Some(active) = pane.active_tab() {
                    if is_idle_terminal(active) {
                        return Some((pane_id, pane.active_tab, active.clone()));
                    }
                }
                pane.tabs
                    .iter()
                    .enumerate()
                    .find(|(_, t)| is_idle_terminal(t))
                    .map(|(idx, t)| (pane_id, idx, t.clone()))
            });

        let (tab_id, tab_to_spawn, was_already_spawned) =
            if let Some((pane_id, idx, mut existing)) = reusable_idx {
                let already = self.terminals.contains_key(&existing.id);
                existing.title = tab_title.clone();
                existing.resume_command = Some(cmd.clone());
                if let Some(session) = self.data.find_session_mut(sid) {
                    if let Some(pane) = session.layout.pane_mut(pane_id) {
                        pane.select_tab(idx);
                        if let Some(t) = pane.tabs.get_mut(idx) {
                            t.title = tab_title;
                            t.resume_command = Some(cmd.clone());
                        }
                    }
                    session.touch();
                }
                (existing.id, existing, already)
            } else {
                let mut tab = TerminalTab::new(cwd.clone(), tab_title);
                tab.resume_command = Some(cmd.clone());
                let tid = tab.id;
                let tab_clone = tab.clone();
                if let Some(session) = self.data.find_session_mut(sid) {
                    let pane_id = session.focused_pane_id;
                    if let Some(pane) = session.layout.pane_mut(pane_id) {
                        pane.add_tab(tab);
                    }
                    session.touch();
                }
                (tid, tab_clone, false)
            };

        self.ensure_terminal_spawned(&tab_to_spawn, window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();

        if was_already_spawned {
            // Reusing a live idle shell: ensure we're in the project directory before resuming
            let full_cmd = if let Some(view) = self.terminals.get(&tab_id) {
                let live_cwd = view.read(cx).current_cwd();
                if live_cwd.as_deref() != Some(cwd.as_path()) && cwd.is_dir() {
                    let escaped = cwd.to_string_lossy().replace('\'', "'\\''");
                    format!("cd '{}' && {}", escaped, cmd)
                } else {
                    cmd
                }
            } else {
                cmd
            };
            if let Some(view) = self.terminals.get(&tab_id).cloned() {
                view.update(cx, |v, _| v.send_command(&full_cmd));
            }
        } else {
            // Give newly-spawned login shell a brief moment to initialize before executing resume command
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(280))
                    .await;
                let _ = this.update(cx, |shell, cx| {
                    if let Some(view) = shell.terminals.get(&tab_id).cloned() {
                        view.update(cx, |v, _| v.send_command(&cmd));
                    }
                });
            })
            .detach();
        }
    }

    pub(crate) fn reorder_project(
        &mut self,
        dragged_id: ProjectId,
        target_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self.data.reorder_project(dragged_id, target_index) {
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn reorder_session(
        &mut self,
        project_id: ProjectId,
        dragged_id: SessionId,
        target_index: usize,
        cx: &mut Context<Self>,
    ) {
        if self
            .data
            .reorder_session(project_id, dragged_id, target_index)
        {
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn open_add_project_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(SharedString::from("选择项目文件夹")),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                let _ = this.update_in(cx, |shell, window, cx| {
                    for path in paths {
                        let (project_id, _) = shell.data.add_or_focus_project(path.clone());
                        shell
                            .git_branches
                            .insert(project_id, git::detect_git_branch(&path));
                    }
                    shell.ensure_active_session_terminals(window, cx);
                    shell.focus_active_terminal(window, cx);
                    shell.refresh_ai_conversations(cx);
                    shell.mark_dirty();
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(crate) fn toggle_project_collapse(
        &mut self,
        project_id: ProjectId,
        cx: &mut Context<Self>,
    ) {
        if let Some(project) = self.data.projects.iter_mut().find(|p| p.id == project_id) {
            project.collapsed = !project.collapsed;
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn create_session(
        &mut self,
        project_id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_session_id = self
            .data
            .projects
            .iter_mut()
            .find(|p| p.id == project_id)
            .map(|p| p.add_session(None).id);

        if let Some(sid) = new_session_id {
            self.data.active_session_id = Some(sid);
            self.ensure_active_session_terminals(window, cx);
            self.focus_active_terminal(window, cx);
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn select_session(
        &mut self,
        session_id: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.active_session_id = Some(session_id);
        let session_tids: Vec<TerminalId> = if let Some(s) = self.data.find_session_mut(session_id) {
            s.touch();
            s.all_terminal_ids()
        } else {
            Vec::new()
        };
        // Mark all completed conversations in this session as read once clicked
        for tid in session_tids {
            if let Some(meta) = self.terminal_meta.get_mut(&tid) {
                meta.unread_completed = false;
            }
        }
        self.ensure_active_session_terminals(window, cx);
        // Flush any output accumulated while session was in background
        let visible = self.visible_terminal_ids();
        for id in visible {
            if let Some(view) = self.terminals.get(&id).cloned() {
                view.update(cx, |v, cx| v.handle_wakeup(cx));
            }
        }
        self.focus_active_terminal(window, cx);
        self.sync_file_tree_to_active_project(cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn start_rename(
        &mut self,
        target: RenameTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let initial = match target {
            RenameTarget::Project(pid) => self
                .data
                .projects
                .iter()
                .find(|p| p.id == pid)
                .map(|p| p.name.clone())
                .unwrap_or_default(),
            RenameTarget::Session(sid) => self
                .data
                .find_session(sid)
                .map(|(_, s)| s.title.clone())
                .unwrap_or_default(),
        };
        let theme = self.theme.clone();
        let input = cx.new(|cx| RenameInput::new(target, initial, theme, cx));
        let fh = input.read(cx).focus_handle(cx);
        let sub = cx.subscribe_in(&input, window, |shell, _, event: &RenameInputEvent, window, cx| {
            match event {
                RenameInputEvent::Commit(target, new_name) => {
                    match target {
                        RenameTarget::Project(pid) => {
                            if let Some(p) = shell.data.projects.iter_mut().find(|p| p.id == *pid) {
                                p.name = new_name.clone();
                                shell.mark_dirty();
                            }
                        }
                        RenameTarget::Session(sid) => {
                            if let Some(s) = shell.data.find_session_mut(*sid) {
                                s.title = new_name.clone();
                                shell.mark_dirty();
                            }
                        }
                    }
                    shell.rename_input = None;
                    shell.rename_sub = None;
                    shell.focus_active_terminal(window, cx);
                    cx.notify();
                }
                RenameInputEvent::Cancel => {
                    shell.rename_input = None;
                    shell.rename_sub = None;
                    shell.focus_active_terminal(window, cx);
                    cx.notify();
                }
            }
        });
        self.rename_input = Some(input);
        self.rename_sub = Some(sub);
        window.focus(&fh, cx);
        cx.notify();
    }

    pub(crate) fn remove_session(
        &mut self,
        session_id: SessionId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removed_terms = self.data.remove_session(session_id);
        for tid in removed_terms {
            self.terminals.remove(&tid);
            self.browsers.remove(&tid);
            self.previews.remove(&tid);
            self.terminal_subs.remove(&tid);
            self.terminal_meta.remove(&tid);
        }
        if self.data.active_session_id.is_none() {
            if let Some(first_project_id) = self.data.projects.first().map(|p| p.id) {
                self.create_session(first_project_id, window, cx);
                return;
            }
        }
        self.ensure_active_session_terminals(window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn remove_project(
        &mut self,
        project_id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.projects.len() <= 1 {
            return;
        }
        let removed_terms = self.data.remove_project(project_id);
        for tid in removed_terms {
            self.terminals.remove(&tid);
            self.browsers.remove(&tid);
            self.previews.remove(&tid);
            self.terminal_subs.remove(&tid);
            self.terminal_meta.remove(&tid);
        }
        self.git_branches.remove(&project_id);
        self.ensure_active_session_terminals(window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn request_archive_project(
        &mut self,
        project_id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (_, ai_count, _) = self.project_ai_state(project_id);
        if ai_count > 0 {
            self.pending_archive_project = Some(project_id);
            cx.notify();
        } else {
            self.confirm_archive_project(project_id, false, window, cx);
        }
    }

    pub(crate) fn close_project_terminals(&mut self, project_id: ProjectId) {
        let tids: Vec<TerminalId> = self
            .data
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| {
                p.sessions
                    .iter()
                    .flat_map(|s| s.all_terminal_ids())
                    .collect()
            })
            .unwrap_or_default();
        for tid in tids {
            self.terminals.remove(&tid);
            self.browsers.remove(&tid);
            self.previews.remove(&tid);
            self.terminal_subs.remove(&tid);
            self.terminal_meta.remove(&tid);
        }
    }

    pub(crate) fn confirm_archive_project(
        &mut self,
        project_id: ProjectId,
        close_all_terminals: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_archive_project = None;
        if close_all_terminals {
            self.close_project_terminals(project_id);
        }
        self.data.set_project_archived(project_id, true);
        self.ensure_active_session_terminals(window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn restore_archived_project(
        &mut self,
        project_id: ProjectId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.set_project_archived(project_id, false);
        if self.data.archived_project_count() == 0 {
            self.archived_projects_modal = false;
        }
        // Re-queue all persisted AI resume commands in this project whose PTYs were closed
        // (either when archiving with "close all AI" or across an app restart while archived).
        let resume_tabs: Vec<TerminalTab> = self
            .data
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| {
                p.sessions
                    .iter()
                    .flat_map(|s| s.layout.all_panes())
                    .flat_map(|pane| pane.tabs.iter())
                    .filter(|tab| {
                        tab.resume_command.is_some() && !self.terminals.contains_key(&tab.id)
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for tab in &resume_tabs {
            self.pending_auto_resume.insert(tab.id);
        }

        // Immediately spawn & auto-resume terminals in the active session
        self.ensure_active_session_terminals(window, cx);
        self.focus_active_terminal(window, cx);

        // Stagger-resume any remaining sessions' persisted AI tabs in this restored project
        let bg_tabs: Vec<TerminalTab> = resume_tabs
            .into_iter()
            .filter(|tab| !self.terminals.contains_key(&tab.id))
            .collect();
        if !bg_tabs.is_empty() {
            cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(260))
                    .await;
                for tab in bg_tabs {
                    let ok = this.update_in(cx, |shell, window, cx| {
                        if !shell.terminals.contains_key(&tab.id)
                            && shell.pending_auto_resume.contains(&tab.id)
                        {
                            shell.ensure_terminal_spawned(&tab, window, cx);
                        }
                    });
                    if ok.is_err() {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(260))
                        .await;
                }
            })
            .detach();
        }

        self.refresh_ai_conversations(cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn open_archived_projects_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.archived_projects_modal = true;
        self.archived_search_input.update(cx, |i, cx| i.clear(cx));
        let fh = self.archived_search_input.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
        cx.notify();
    }

    pub(crate) fn focus_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.sidebar_hidden = false;
        let fh = self.sidebar_search_input.read(cx).focus_handle(cx);
        window.focus(&fh, cx);
        cx.notify();
    }

    pub(crate) fn project_ai_process_names(&self, project_id: ProjectId) -> Vec<String> {
        let Some(project) = self.data.projects.iter().find(|p| p.id == project_id) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for session in &project.sessions {
            for tid in session.all_terminal_ids() {
                if let Some(name) = self
                    .terminal_meta
                    .get(&tid)
                    .and_then(|m| m.fg_process.as_deref())
                    .filter(|n| is_ai_process(n))
                {
                    names.push(name.to_string());
                }
            }
        }
        names
    }

    // --- Pane & Tab Operations ---

    fn current_cwd_for_pane(&self, pane_id: PaneId, cx: &App) -> PathBuf {
        if let Some((project, session)) = self.data.active_session() {
            if let Some(pane) = session.layout.pane(pane_id) {
                if let Some(tab) = pane.active_tab() {
                    if !tab.is_side_panel() {
                        if let Some(view) = self.terminals.get(&tab.id) {
                            if let Some(live_cwd) = view.read(cx).current_cwd() {
                                return live_cwd;
                            }
                        }
                        if tab.cwd.is_dir() {
                            return tab.cwd.clone();
                        }
                    }
                }
            }
            return project.effective_root();
        }
        dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
    }

    pub(crate) fn focus_pane(
        &mut self,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(session) = self.data.active_session_mut() {
            session.focused_pane_id = pane_id;
            session.touch();
        }
        self.ensure_active_session_terminals(window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn select_tab(
        &mut self,
        pane_id: PaneId,
        tab_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut selected_tid = None;
        if let Some(session) = self.data.active_session_mut() {
            session.focused_pane_id = pane_id;
            if let Some(pane) = session.layout.pane_mut(pane_id) {
                pane.select_tab(tab_idx);
                selected_tid = pane.active_tab().map(|t| t.id);
            }
            session.touch();
        }
        if let Some(tid) = selected_tid {
            if let Some(meta) = self.terminal_meta.get_mut(&tid) {
                meta.unread_completed = false;
            }
        }
        self.ensure_active_session_terminals(window, cx);
        self.focus_active_terminal(window, cx);
        self.reveal_active_preview_in_file_tree(cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn new_tab_in_pane(
        &mut self,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = self.current_cwd_for_pane(pane_id, cx);
        let title = cwd
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("shell")
            .to_string();
        let tab = TerminalTab::new(cwd, title);
        let tab_clone = tab.clone();

        if let Some(session) = self.data.active_session_mut() {
            session.focused_pane_id = pane_id;
            if let Some(pane) = session.layout.pane_mut(pane_id) {
                pane.add_tab(tab);
            }
            session.touch();
        }
        self.ensure_terminal_spawned(&tab_clone, window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn split_pane(
        &mut self,
        pane_id: PaneId,
        direction: SplitDirection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cwd = self.current_cwd_for_pane(pane_id, cx);
        let title = cwd
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("shell")
            .to_string();
        let new_tab = TerminalTab::new(cwd, title);
        let tab_clone = new_tab.clone();
        let new_pane = Pane::new(new_tab);
        let new_pane_id = new_pane.id;

        if let Some(session) = self.data.active_session_mut() {
            if session.layout.split_pane(pane_id, direction, new_pane) {
                session.focused_pane_id = new_pane_id;
                session.touch();
            }
        }
        self.ensure_terminal_spawned(&tab_clone, window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn dock_tab(
        &mut self,
        source_pane_id: PaneId,
        tab_id: TerminalId,
        target_pane_id: PaneId,
        zone: DockZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_focus = self.data.active_session_mut().and_then(|session| {
            let focus = session
                .layout
                .move_tab_to_dock(source_pane_id, tab_id, target_pane_id, zone)?;
            session.focused_pane_id = focus;
            session.touch();
            Some(focus)
        });
        if new_focus.is_some() {
            self.ensure_active_session_terminals(window, cx);
            self.focus_active_terminal(window, cx);
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn reorder_or_move_tab(
        &mut self,
        source_pane_id: PaneId,
        tab_id: TerminalId,
        target_pane_id: PaneId,
        target_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_focus = self.data.active_session_mut().and_then(|session| {
            let focus = session.layout.reorder_or_move_tab(
                source_pane_id,
                tab_id,
                target_pane_id,
                target_index,
            )?;
            session.focused_pane_id = focus;
            session.touch();
            Some(focus)
        });
        if new_focus.is_some() {
            self.ensure_active_session_terminals(window, cx);
            self.focus_active_terminal(window, cx);
            self.mark_dirty();
            cx.notify();
        }
    }

    pub(crate) fn close_tab(
        &mut self,
        pane_id: PaneId,
        tab_id: TerminalId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut pane_became_empty = false;
        if let Some(session) = self.data.active_session_mut() {
            if let Some(pane) = session.layout.pane_mut(pane_id) {
                pane.remove_tab(tab_id);
                pane_became_empty = pane.tabs.is_empty();
            }
        }
        self.terminals.remove(&tab_id);
        self.browsers.remove(&tab_id);
        self.previews.remove(&tab_id);
        self.terminal_subs.remove(&tab_id);
        self.terminal_meta.remove(&tab_id);

        if pane_became_empty {
            let mut session_became_empty = false;
            if let Some(session) = self.data.active_session_mut() {
                match session.layout.remove_pane(pane_id) {
                    Ok(Some(next_pane_id)) => {
                        session.focused_pane_id = next_pane_id;
                    }
                    Ok(None) => {
                        session_became_empty = true;
                    }
                    Err(()) => {}
                }
            }
            if session_became_empty {
                // Replace with a clean shell tab so the session stays ready
                if let Some((project, _)) = self.data.active_session() {
                    let root = project.effective_root();
                    let name = root
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("shell")
                        .to_string();
                    let fresh_pane = Pane::new(TerminalTab::new(root, name));
                    let fresh_id = fresh_pane.id;
                    if let Some(session) = self.data.active_session_mut() {
                        session.layout = SplitNode::leaf(fresh_pane);
                        session.focused_pane_id = fresh_id;
                    }
                }
            }
        }

        self.ensure_active_session_terminals(window, cx);
        self.focus_active_terminal(window, cx);
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn adjust_font_size(&mut self, delta: f32, reset: bool, cx: &mut Context<Self>) {
        let next = if reset {
            13.5
        } else {
            (self.data.font_size + delta).clamp(9.0, 28.0)
        };
        self.data.font_size = next;
        for view in self.terminals.values() {
            view.update(cx, |v, cx| v.set_font_size(next, cx));
        }
        for preview in self.previews.values() {
            preview.update(cx, |p, cx| p.set_font_size(next, cx));
        }
        self.mark_dirty();
        cx.notify();
    }

    pub(crate) fn project_ai_state(&self, project_id: ProjectId) -> (ProjectAiState, usize, Option<String>) {
        let Some(project) = self.data.projects.iter().find(|p| p.id == project_id) else {
            return (ProjectAiState::NoAi, 0, None);
        };
        let mut ai_count = 0usize;
        let mut any_running = false;
        let mut any_attention = false;
        let mut sample: Option<String> = None;
        for session in &project.sessions {
            for tid in session.all_terminal_ids() {
                let Some(meta) = self.terminal_meta.get(&tid) else {
                    continue;
                };
                let Some(name) = meta.fg_process.as_deref().filter(|n| is_ai_process(n)) else {
                    continue;
                };
                ai_count += 1;
                if sample.is_none() {
                    sample = Some(name.to_string());
                }
                if meta.status == TerminalStatus::Attention {
                    any_attention = true;
                }
                if meta.recent_output {
                    any_running = true;
                }
            }
        }
        let state = if ai_count == 0 {
            ProjectAiState::NoAi
        } else if any_attention {
            ProjectAiState::Attention
        } else if any_running {
            ProjectAiState::Running
        } else {
            ProjectAiState::Idle
        };
        (state, ai_count, sample)
    }

    pub(crate) fn session_status(&self, session_id: SessionId) -> (TerminalStatus, Option<String>) {
        let Some((_, session)) = self.data.find_session(session_id) else {
            return (TerminalStatus::Idle, None);
        };
        let mut statuses = Vec::new();
        let mut fg = None;
        for tid in session.all_terminal_ids() {
            if let Some(meta) = self.terminal_meta.get(&tid) {
                statuses.push(meta.status);
                if fg.is_none() && meta.fg_process.is_some() {
                    fg = meta.fg_process.clone();
                }
            }
        }
        (TerminalStatus::aggregate(statuses), fg)
    }

    pub(crate) fn terminal_agent(&self, tab: &TerminalTab) -> Option<&'static AgentSpec> {
        if tab.is_browser() || tab.is_file_preview() {
            return None;
        }
        if let Some(meta) = self.terminal_meta.get(&tab.id) {
            if let Some(ref fg) = meta.fg_process {
                if let Some(spec) = agents::detect_agent_from_process(fg) {
                    return Some(spec);
                }
            }
        }
        if let Some(ref cmd) = tab.resume_command {
            if let Some(spec) = agents::detect_agent_from_resume_cmd(cmd) {
                return Some(spec);
            }
        }
        None
    }

    pub(crate) fn session_agents(&self, session_id: SessionId) -> Vec<&'static AgentSpec> {
        let Some((_, session)) = self.data.find_session(session_id) else {
            return Vec::new();
        };
        let mut found: Vec<&'static AgentSpec> = Vec::new();
        for pane in session.layout.all_panes() {
            for tab in &pane.tabs {
                if let Some(spec) = self.terminal_agent(tab) {
                    if !found.iter().any(|existing| existing.id == spec.id) {
                        found.push(spec);
                    }
                }
            }
        }
        found
    }

    pub(crate) fn terminal_unread_completed(&self, terminal_id: TerminalId) -> bool {
        self.terminal_meta
            .get(&terminal_id)
            .is_some_and(|m| m.unread_completed)
    }

    pub(crate) fn session_has_unread_completed(&self, session_id: SessionId) -> bool {
        let Some((_, session)) = self.data.find_session(session_id) else {
            return false;
        };
        session
            .all_terminal_ids()
            .into_iter()
            .any(|tid| self.terminal_unread_completed(tid))
    }

    pub(crate) fn project_unread_completed_count(&self, project_id: ProjectId) -> usize {
        let Some(project) = self.data.projects.iter().find(|p| p.id == project_id) else {
            return 0;
        };
        project
            .sessions
            .iter()
            .filter(|s| self.session_has_unread_completed(s.id))
            .count()
    }

    pub(crate) fn terminal_status(&self, terminal_id: TerminalId) -> TerminalStatus {
        self.terminal_meta
            .get(&terminal_id)
            .map(|m| m.status)
            .unwrap_or(TerminalStatus::Idle)
    }

    pub(crate) fn status_color(&self, status: TerminalStatus) -> gpui::Hsla {
        match status {
            TerminalStatus::Running => self.theme.status_running,
            TerminalStatus::Attention => self.theme.status_attention,
            TerminalStatus::Idle => self.theme.status_idle,
            TerminalStatus::Exited => self.theme.status_exited,
        }
    }

    // --- Drag Resizing (Sidebar + Split Dividers) ---

    pub(crate) fn compute_split_extent(&self, target_split_id: SplitId) -> f32 {
        let sidebar_w = if self.data.sidebar_hidden {
            0.0
        } else {
            self.data.sidebar_width
        };
        let tree_w = if self.file_tree.is_some() {
            self.data.file_tree_width
        } else {
            0.0
        };
        let ws_w = (self.last_window_size.0 - sidebar_w - tree_w).max(200.0);
        let ws_h = (self.last_window_size.1 - 38.0).max(200.0);
        if let Some((_, session)) = self.data.active_session() {
            if let Some(ext) = find_split_extent(&session.layout, target_split_id, ws_w, ws_h) {
                return ext.max(120.0);
            }
        }
        ws_w
    }

    fn handle_global_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag_state.clone() else {
            return;
        };
        match drag {
            DragState::Sidebar {
                start_x,
                start_width,
            } => {
                let dx = f32::from(event.position.x) - start_x;
                self.data.sidebar_width = (start_width + dx).clamp(190.0, 440.0);
                self.mark_dirty();
                cx.notify();
            }
            DragState::FileTree {
                start_x,
                start_width,
                grow_left,
            } => {
                let dx = f32::from(event.position.x) - start_x;
                let next = if grow_left {
                    start_width - dx
                } else {
                    start_width + dx
                };
                self.data.file_tree_width = next.clamp(180.0, 560.0);
                self.mark_dirty();
                cx.notify();
            }
            DragState::Split {
                split_id,
                direction,
                start_pos,
                start_ratio,
                container_extent,
            } => {
                let cur = match direction {
                    SplitDirection::Horizontal => f32::from(event.position.x),
                    SplitDirection::Vertical => f32::from(event.position.y),
                };
                let delta_ratio = (cur - start_pos) / container_extent.max(120.0);
                if let Some(session) = self.data.active_session_mut() {
                    session
                        .layout
                        .set_split_ratio(split_id, start_ratio + delta_ratio);
                }
                self.mark_dirty();
                cx.notify();
            }
        }
    }

    fn handle_global_mouse_up(
        &mut self,
        _event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.drag_state.take().is_some() {
            cx.notify();
        }
    }

    // --- Global macOS Keyboard Shortcuts ---

    fn handle_global_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        if ks.key == "escape"
            && (self.pending_link.is_some()
                || self.history_modal.is_some()
                || self.pending_archive_project.is_some()
                || self.archived_projects_modal)
        {
            self.pending_link = None;
            self.history_modal = None;
            self.pending_archive_project = None;
            self.archived_projects_modal = false;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if !ks.modifiers.platform {
            return;
        }

        let focused_pane_id = self.data.active_session().map(|(_, s)| s.focused_pane_id);

        // Cmd+Opt+Arrows: directional pane focus navigation
        if ks.modifiers.alt && !ks.modifiers.control && !ks.modifiers.shift {
            let dir = match ks.key.as_str() {
                "left" => Some(NavDirection::Left),
                "right" => Some(NavDirection::Right),
                "up" => Some(NavDirection::Up),
                "down" => Some(NavDirection::Down),
                _ => None,
            };
            if let (Some(dir), Some(cur_pane)) = (dir, focused_pane_id) {
                let next_pane = self
                    .data
                    .active_session()
                    .and_then(|(_, s)| s.layout.find_adjacent_pane(cur_pane, dir));
                if let Some(target) = next_pane {
                    self.focus_pane(target, window, cx);
                    cx.stop_propagation();
                    return;
                }
            }
        }

        if ks.modifiers.control || ks.modifiers.alt {
            return;
        }

        match (ks.key.as_str(), ks.modifiers.shift) {
            ("b", false) => {
                self.data.sidebar_hidden = !self.data.sidebar_hidden;
                self.mark_dirty();
                cx.notify();
                cx.stop_propagation();
            }
            ("p", false) => {
                self.focus_sidebar_search(window, cx);
                cx.stop_propagation();
            }
            ("e", false) => {
                if let Some((proj, _)) = self.data.active_session() {
                    let pid = proj.id;
                    self.toggle_file_tree(pid, window, cx);
                }
                cx.stop_propagation();
            }
            ("o", false) => {
                self.open_add_project_picker(window, cx);
                cx.stop_propagation();
            }
            ("n", false) => {
                if let Some((project, _)) = self.data.active_session() {
                    let pid = project.id;
                    self.create_session(pid, window, cx);
                }
                cx.stop_propagation();
            }
            ("t", false) => {
                if let Some(pane_id) = focused_pane_id {
                    self.new_tab_in_pane(pane_id, window, cx);
                }
                cx.stop_propagation();
            }
            ("d", false) => {
                if let Some(pane_id) = focused_pane_id {
                    self.split_pane(pane_id, SplitDirection::Horizontal, window, cx);
                }
                cx.stop_propagation();
            }
            ("d", true) => {
                if let Some(pane_id) = focused_pane_id {
                    self.split_pane(pane_id, SplitDirection::Vertical, window, cx);
                }
                cx.stop_propagation();
            }
            ("w", false) => {
                if let Some((_, session)) = self.data.active_session() {
                    let pane_id = session.focused_pane_id;
                    if let Some(tab_id) = session.active_terminal_id() {
                        self.close_tab(pane_id, tab_id, window, cx);
                    }
                }
                cx.stop_propagation();
            }
            ("]", false) => {
                if let Some(session) = self.data.active_session_mut() {
                    if let Some(pane) = session.focused_pane_mut() {
                        pane.select_next_tab();
                    }
                }
                self.ensure_active_session_terminals(window, cx);
                self.focus_active_terminal(window, cx);
                self.mark_dirty();
                cx.notify();
                cx.stop_propagation();
            }
            ("[", false) => {
                if let Some(session) = self.data.active_session_mut() {
                    if let Some(pane) = session.focused_pane_mut() {
                        pane.select_prev_tab();
                    }
                }
                self.ensure_active_session_terminals(window, cx);
                self.focus_active_terminal(window, cx);
                self.mark_dirty();
                cx.notify();
                cx.stop_propagation();
            }
            ("=" | "+", _) => {
                self.adjust_font_size(1.0, false, cx);
                cx.stop_propagation();
            }
            ("-", false) => {
                self.adjust_font_size(-1.0, false, cx);
                cx.stop_propagation();
            }
            ("0", false) => {
                self.adjust_font_size(0.0, true, cx);
                cx.stop_propagation();
            }
            ("q", false) => {
                let _ = persistence::save_workspace(&self.data);
                cx.quit();
            }
            _ => {}
        }
    }

    fn render_titlebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_info = self.data.active_session().map(|(p, s)| {
            (
                p.id,
                p.name.clone(),
                self.git_branches.get(&p.id).cloned().flatten(),
                s.title.clone(),
                s.focused_pane_id,
                self.ai_summaries.get(&p.id).cloned(),
            )
        });

        let sidebar_hidden = self.data.sidebar_hidden;
        let font_size_label = format!("{:.1}", self.data.font_size);
        let suggestion = self.suggested_archive.clone();

        div()
            .id("titlebar")
            .h(px(38.0))
            .w_full()
            .bg(self.theme.titlebar_bg)
            .border_b_1()
            .border_color(self.theme.border)
            .flex()
            .items_center()
            .justify_between()
            .pl(px(80.0)) // Clearance for macOS traffic lights
            .pr(px(12.0))
            .on_mouse_down(
                MouseButton::Left,
                |ev: &MouseDownEvent, window, _| {
                    if ev.click_count == 2 {
                        window.zoom_window();
                    }
                },
            )
            .child(
                // Left section: sidebar toggle + brand + active project/branch pill
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("toggle-sidebar-btn")
                            .px(px(6.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .cursor(CursorStyle::PointingHand)
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if sidebar_hidden {
                                self.theme.titlebar_bg
                            } else {
                                self.theme.project_row_bg
                            })
                            .hover(|s| s.bg(self.theme.project_row_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.data.sidebar_hidden = !shell.data.sidebar_hidden;
                                    shell.mark_dirty();
                                    cx.notify();
                                }),
                            )
                            .child(render_sidebar_icon(if sidebar_hidden {
                                self.theme.text_muted
                            } else {
                                self.theme.text_primary
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .px(px(8.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .bg(self.theme.accent_soft)
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(self.theme.accent)
                                    .child(">_ One"),
                            ),
                    )
                    .when_some(active_info.clone(), |el, (proj_id, proj_name, branch, session_title, _, ai_summary)| {
                        let ai_pill = ai_summary.filter(|s| s.total() > 0).map(|s| {
                            let mut parts = Vec::new();
                            if s.codex_count > 0 {
                                parts.push(format!("Codex {}", s.codex_count));
                            }
                            if s.agy_cli_count > 0 {
                                parts.push(format!("AGY {}", s.agy_cli_count));
                            }
                            if s.agy_desktop_count > 0 {
                                parts.push(format!("客户端 {}", s.agy_desktop_count));
                            }
                            format!("AI {} ({})", s.total(), parts.join(" · "))
                        });
                        el.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .text_size(px(12.0))
                                .child(
                                    div()
                                        .text_color(self.theme.text_primary)
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(proj_name),
                                )
                                .when_some(branch, |el, br| {
                                    el.child(
                                        div()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(self.theme.git_branch_bg)
                                            .text_color(self.theme.git_branch_fg)
                                            .text_size(px(11.0))
                                            .child(format!("⎇ {}", br)),
                                    )
                                })
                                .child(div().text_color(self.theme.text_muted).child("/"))
                                .child(
                                    div()
                                        .text_color(self.theme.text_secondary)
                                        .child(session_title),
                                )
                                .when_some(ai_pill, |el, label| {
                                    el.child(
                                        div()
                                            .id("tb-ai-summary")
                                            .ml(px(4.0))
                                            .px(px(7.0))
                                            .py(px(1.5))
                                            .rounded(px(4.0))
                                            .bg(self.theme.project_row_bg)
                                            .hover(|s| s.bg(self.theme.project_row_hover))
                                            .cursor(CursorStyle::PointingHand)
                                            .text_size(px(10.5))
                                            .text_color(self.theme.git_branch_fg)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |shell, _, _, cx| {
                                                    cx.stop_propagation();
                                                    shell.data.sidebar_hidden = false;
                                                    shell.open_history_modal(proj_id, cx);
                                                }),
                                            )
                                            .child(label),
                                    )
                                })
                                .child(
                                    div()
                                        .id("tb-open-project-dir")
                                        .ml(px(2.0))
                                        .px(px(7.0))
                                        .py(px(1.5))
                                        .rounded(px(4.0))
                                        .bg(self.theme.project_row_bg)
                                        .hover(|s| {
                                            s.bg(self.theme.project_row_hover)
                                                .text_color(self.theme.text_primary)
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(px(10.5))
                                        .text_color(self.theme.text_secondary)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.open_project_in_finder(proj_id);
                                            }),
                                        )
                                        .child("打开目录"),
                                )
                                .child({
                                    let tree_open = self
                                        .file_tree
                                        .as_ref()
                                        .is_some_and(|ft| ft.read(cx).project_id == proj_id);
                                    div()
                                        .id("tb-toggle-file-tree")
                                        .px(px(7.0))
                                        .py(px(1.5))
                                        .rounded(px(4.0))
                                        .bg(if tree_open {
                                            self.theme.accent_soft
                                        } else {
                                            self.theme.project_row_bg
                                        })
                                        .hover(|s| {
                                            s.bg(self.theme.project_row_hover)
                                                .text_color(self.theme.text_primary)
                                        })
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(px(10.5))
                                        .text_color(if tree_open {
                                            self.theme.accent
                                        } else {
                                            self.theme.text_secondary
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |shell, _, window, cx| {
                                                cx.stop_propagation();
                                                shell.toggle_file_tree(proj_id, window, cx);
                                            }),
                                        )
                                        .child("文件")
                                }),
                        )
                    })
                    .when_some(suggestion, |el, (sid, target_root)| {
                        let target_name = target_root
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("项目")
                            .to_string();
                        el.child(
                            div()
                                .id("tb-archive-suggestion")
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .bg(self.theme.accent_soft)
                                .hover(|s| s.bg(self.theme.project_row_hover))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(px(11.0))
                                .text_color(self.theme.accent)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, _, _, cx| {
                                        cx.stop_propagation();
                                        shell.archive_session_to_suggested(
                                            sid,
                                            target_root.clone(),
                                            cx,
                                        );
                                    }),
                                )
                                .child(format!("↪ 归档到 {}", target_name)),
                        )
                    }),
            )
            .child(
                // Right section: quick split/tab & font controls
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(active_info, |el, (_, _, _, _, pane_id, _)| {
                        el.child(
                            div()
                                .id("tb-new-tab")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(self.theme.project_row_bg)
                                .hover(|s| s.bg(self.theme.project_row_hover))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(px(11.5))
                                .text_color(self.theme.text_secondary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, _, window, cx| {
                                        cx.stop_propagation();
                                        shell.new_tab_in_pane(pane_id, window, cx);
                                    }),
                                )
                                .child("+ 终端"),
                        )
                        .child(
                            div()
                                .id("tb-split-h")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(self.theme.project_row_bg)
                                .hover(|s| s.bg(self.theme.project_row_hover))
                                .cursor(CursorStyle::PointingHand)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(11.5))
                                .text_color(self.theme.text_secondary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, _, window, cx| {
                                        cx.stop_propagation();
                                        shell.split_pane(
                                            pane_id,
                                            SplitDirection::Horizontal,
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                                .child(render_split_h_icon(self.theme.text_secondary))
                                .child("左右分屏"),
                        )
                        .child(
                            div()
                                .id("tb-split-v")
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(self.theme.project_row_bg)
                                .hover(|s| s.bg(self.theme.project_row_hover))
                                .cursor(CursorStyle::PointingHand)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_size(px(11.5))
                                .text_color(self.theme.text_secondary)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, _, window, cx| {
                                        cx.stop_propagation();
                                        shell.split_pane(
                                            pane_id,
                                            SplitDirection::Vertical,
                                            window,
                                            cx,
                                        );
                                    }),
                                )
                                .child(render_split_v_icon(self.theme.text_secondary))
                                .child("上下分屏"),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .ml(px(4.0))
                            .px(px(4.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .bg(self.theme.project_row_bg)
                            .text_size(px(11.0))
                            .text_color(self.theme.text_muted)
                            .child(
                                div()
                                    .id("font-dec")
                                    .px(px(4.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(|s| s.text_color(self.theme.text_primary))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.adjust_font_size(-1.0, false, cx);
                                        }),
                                    )
                                    .child("-"),
                            )
                            .child(
                                div()
                                    .id("font-reset")
                                    .px(px(3.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.adjust_font_size(0.0, true, cx);
                                        }),
                                    )
                                    .child(font_size_label),
                            )
                            .child(
                                div()
                                    .id("font-inc")
                                    .px(px(4.0))
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(|s| s.text_color(self.theme.text_primary))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.adjust_font_size(1.0, false, cx);
                                        }),
                                    )
                                    .child("+"),
                            ),
                    ),
            )
    }
    fn render_link_modal(&self, url: String, cx: &mut Context<Self>) -> impl IntoElement {
        let u_in_app = url.clone();
        let u_ext = url.clone();
        let u_always_in = url.clone();
        let u_always_ext = url.clone();
        let u_copy = url.clone();

        div()
            .id("link-modal-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(rgba(0x000000, 0.56))
            .flex()
            .items_center()
            .justify_center()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    shell.pending_link = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("link-modal-card")
                    .w(px(460.0))
                    .max_w(px(520.0))
                    .p(px(18.0))
                    .rounded(px(12.0))
                    .bg(self.theme.sidebar_bg)
                    .border_1()
                    .border_color(self.theme.border_focused)
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        // Modal Header
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(self.theme.text_primary)
                                    .child("选择链接打开方式"),
                            )
                            .child(
                                div()
                                    .id("link-dismiss")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(14.0))
                                    .text_color(self.theme.text_muted)
                                    .hover(|s| {
                                        s.bg(self.theme.project_row_hover)
                                            .text_color(self.theme.text_primary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.pending_link = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child("×"),
                            ),
                    )
                    .child(
                        // URL Preview + Copy button
                        div()
                            .w_full()
                            .px(px(10.0))
                            .py(px(8.0))
                            .rounded(px(7.0))
                            .bg(self.theme.app_bg)
                            .border_1()
                            .border_color(self.theme.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(11.5))
                                    .text_color(self.theme.text_secondary)
                                    .child(url),
                            )
                            .child(
                                div()
                                    .id("link-copy-url")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .flex_shrink_0()
                                    .bg(self.theme.project_row_bg)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(11.0))
                                    .text_color(self.theme.text_secondary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                u_copy.clone(),
                                            ));
                                            shell.pending_link = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child("复制"),
                            ),
                    )
                    .child(
                        // Two primary action buttons
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("link-open-in-app")
                                    .flex_1()
                                    .py(px(9.0))
                                    .rounded(px(7.0))
                                    .bg(self.theme.accent)
                                    .hover(|s| s.opacity(0.9))
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(self.theme.app_bg)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.open_url_in_app_browser(
                                                u_in_app.clone(),
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child("在 One 内置浏览器打开"),
                            )
                            .child(
                                div()
                                    .id("link-open-external")
                                    .flex_1()
                                    .py(px(9.0))
                                    .rounded(px(7.0))
                                    .bg(self.theme.project_row_bg)
                                    .border_1()
                                    .border_color(self.theme.border)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(12.5))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(self.theme.text_primary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.pending_link = None;
                                            browser_view::open_in_system_default(&u_ext);
                                            cx.notify();
                                        }),
                                    )
                                    .child("在默认浏览器打开"),
                            ),
                    )
                    .child(
                        // Optional "remember choice" footer row
                        div()
                            .pt(px(4.0))
                            .border_t_1()
                            .border_color(self.theme.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(self.theme.text_muted)
                                    .child("记住默认方式（可随时在左下角切换）："),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("link-always-in-app")
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(5.0))
                                            .bg(self.theme.project_row_bg)
                                            .hover(|s| s.bg(self.theme.project_row_hover))
                                            .cursor(CursorStyle::PointingHand)
                                            .text_size(px(11.0))
                                            .text_color(self.theme.accent)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |shell, _, window, cx| {
                                                    cx.stop_propagation();
                                                    shell.data.link_open_mode = LinkOpenMode::InApp;
                                                    shell.open_url_in_app_browser(
                                                        u_always_in.clone(),
                                                        window,
                                                        cx,
                                                    );
                                                }),
                                            )
                                            .child("始终内置"),
                                    )
                                    .child(
                                        div()
                                            .id("link-always-external")
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(5.0))
                                            .bg(self.theme.project_row_bg)
                                            .hover(|s| s.bg(self.theme.project_row_hover))
                                            .cursor(CursorStyle::PointingHand)
                                            .text_size(px(11.0))
                                            .text_color(self.theme.text_secondary)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |shell, _, _, cx| {
                                                    cx.stop_propagation();
                                                    shell.data.link_open_mode =
                                                        LinkOpenMode::External;
                                                    shell.pending_link = None;
                                                    shell.mark_dirty();
                                                    browser_view::open_in_system_default(
                                                        &u_always_ext,
                                                    );
                                                    cx.notify();
                                                }),
                                            )
                                            .child("始终外部"),
                                    ),
                            ),
                    ),
            )
    }
}

impl Render for AppShell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        self.last_window_size = (f32::from(viewport.width), f32::from(viewport.height));
        self.window_active = window.is_window_active();

        // Hide/suppress any native WKWebViews that are not visible, while dragging, or while modal dialog is open
        let visible_ids = self.visible_terminal_ids();
        let hide_all_webviews = cx.has_active_drag()
            || self.pending_link.is_some()
            || self.history_modal.is_some()
            || self.pending_archive_project.is_some()
            || self.archived_projects_modal;
        for (bid, bview) in &self.browsers {
            let suppressed = hide_all_webviews || !visible_ids.contains(bid);
            bview.update(cx, |b, _| b.set_suppressed(suppressed));
        }

        let sidebar_hidden = self.data.sidebar_hidden;
        let sidebar_width = self.data.sidebar_width;
        let pending_link = self.pending_link.clone();

        div()
            .id("app-root")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(self.theme.app_bg)
            .text_color(self.theme.text_primary)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_global_key_down))
            .on_mouse_move(cx.listener(Self::handle_global_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_global_mouse_up))
            .child(self.render_titlebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .flex()
                    .flex_row()
                    .overflow_hidden()
                    .when(!sidebar_hidden, |el| {
                        el.child(
                            div()
                                .w(px(sidebar_width))
                                .h_full()
                                .flex_shrink_0()
                                .child(self.render_sidebar(cx)),
                        )
                        .child(
                            // Draggable sidebar resize handle
                            div()
                                .id("sidebar-resizer")
                                .w(px(4.0))
                                .h_full()
                                .flex_shrink_0()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .bg(self.theme.divider)
                                .hover(|s| s.bg(self.theme.divider_hover))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, ev: &MouseDownEvent, _, _| {
                                        shell.drag_state = Some(DragState::Sidebar {
                                            start_x: f32::from(ev.position.x),
                                            start_width: shell.data.sidebar_width,
                                        });
                                    }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .h_full()
                            .overflow_hidden()
                            .child(self.render_workspace(cx)),
                    ),
            )
            .when_some(pending_link, |el, url| {
                el.child(self.render_link_modal(url, cx))
            })
            .when_some(self.history_modal, |el, pid| {
                el.child(self.render_history_modal(pid, cx))
            })
            .when_some(self.pending_archive_project, |el, pid| {
                el.child(self.render_archive_confirm_modal(pid, cx))
            })
            .when(self.archived_projects_modal, |el| {
                el.child(self.render_archived_projects_modal(cx))
            })
    }
}

fn find_split_extent(node: &SplitNode, target: SplitId, w: f32, h: f32) -> Option<f32> {
    match node {
        SplitNode::Leaf(_) => None,
        SplitNode::Split {
            id,
            direction,
            ratio,
            first,
            second,
        } => {
            if *id == target {
                return Some(match direction {
                    SplitDirection::Horizontal => w,
                    SplitDirection::Vertical => h,
                });
            }
            match direction {
                SplitDirection::Horizontal => {
                    let w1 = w * *ratio;
                    find_split_extent(first, target, w1, h)
                        .or_else(|| find_split_extent(second, target, w - w1, h))
                }
                SplitDirection::Vertical => {
                    let h1 = h * *ratio;
                    find_split_extent(first, target, w, h1)
                        .or_else(|| find_split_extent(second, target, w, h - h1))
                }
            }
        }
    }
}

pub(crate) fn project_matches_query(
    project: &crate::model::project::Project,
    query_lower: &str,
) -> bool {
    if query_lower.is_empty() {
        return true;
    }
    if project.name.to_lowercase().contains(query_lower) {
        return true;
    }
    if let Some(ref root) = project.root_path {
        if root.to_string_lossy().to_lowercase().contains(query_lower) {
            return true;
        }
    }
    project
        .sessions
        .iter()
        .any(|s| s.title.to_lowercase().contains(query_lower))
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut chars = s.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", collected)
    } else {
        collected
    }
}

pub(crate) fn render_sidebar_icon(color: gpui::Hsla) -> impl IntoElement {
    div()
        .w(px(13.0))
        .h(px(11.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(color)
        .flex()
        .flex_row()
        .child(
            div()
                .w(px(4.0))
                .h_full()
                .border_r_1()
                .border_color(color),
        )
}

pub(crate) fn render_split_h_icon(color: gpui::Hsla) -> impl IntoElement {
    div()
        .w(px(13.0))
        .h(px(11.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(color)
        .flex()
        .flex_row()
        .child(div().flex_1().h_full().border_r_1().border_color(color))
        .child(div().flex_1().h_full())
}

pub(crate) fn render_split_v_icon(color: gpui::Hsla) -> impl IntoElement {
    div()
        .w(px(13.0))
        .h(px(11.0))
        .rounded(px(2.0))
        .border_1()
        .border_color(color)
        .flex()
        .flex_col()
        .child(div().flex_1().w_full().border_b_1().border_color(color))
        .child(div().flex_1().w_full())
}
