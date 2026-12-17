use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use super::layout::{Pane, PaneId, SplitNode, TerminalId, TerminalTab};

pub type ProjectId = Uuid;
pub type SessionId = Uuid;

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn default_home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub title: String,
    pub created_at: u64,
    pub last_active_at: u64,
    pub focused_pane_id: PaneId,
    pub layout: SplitNode,
}

impl Session {
    pub fn new(title: impl Into<String>, initial_cwd: PathBuf) -> Self {
        let now = now_unix_secs();
        let tab_title = initial_cwd
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("shell")
            .to_string();
        let pane = Pane::new(TerminalTab::new(initial_cwd, tab_title));
        let focused_pane_id = pane.id;
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            created_at: now,
            last_active_at: now,
            focused_pane_id,
            layout: SplitNode::leaf(pane),
        }
    }

    pub fn touch(&mut self) {
        self.last_active_at = now_unix_secs();
    }

    pub fn focused_pane(&self) -> Option<&Pane> {
        self.layout.pane(self.focused_pane_id)
    }

    pub fn focused_pane_mut(&mut self) -> Option<&mut Pane> {
        self.layout.pane_mut(self.focused_pane_id)
    }

    pub fn active_terminal_id(&self) -> Option<TerminalId> {
        self.focused_pane()
            .and_then(|p| p.active_tab())
            .map(|t| t.id)
    }

    pub fn all_terminal_ids(&self) -> Vec<TerminalId> {
        self.layout.all_terminal_ids()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    #[serde(default)]
    pub root_path: Option<PathBuf>,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub notifications_muted: bool,
    pub sessions: Vec<Session>,
}

impl Project {
    /// Create a project bound to a concrete directory.
    pub fn new_with_path(root_path: PathBuf) -> Self {
        let name = root_path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Workspace")
            .to_string();
        let first_session = Session::new("新会话", root_path.clone());
        Self {
            id: Uuid::new_v4(),
            name,
            root_path: Some(root_path),
            collapsed: false,
            archived: false,
            notifications_muted: false,
            sessions: vec![first_session],
        }
    }

    /// Create a bound project with no initial session (used when archiving an existing session).
    pub fn new_empty_with_path(root_path: PathBuf) -> Self {
        let name = root_path
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Workspace")
            .to_string();
        Self {
            id: Uuid::new_v4(),
            name,
            root_path: Some(root_path),
            collapsed: false,
            archived: false,
            notifications_muted: false,
            sessions: Vec::new(),
        }
    }

    /// Create a lightweight unbound project/group (starts terminals in `~`, no directory required).
    pub fn new_unbound(name: impl Into<String>) -> Self {
        let first_session = Session::new("新会话", default_home_dir());
        Self {
            id: Uuid::new_v4(),
            name: name.into(),
            root_path: None,
            collapsed: false,
            archived: false,
            notifications_muted: false,
            sessions: vec![first_session],
        }
    }

    pub fn effective_root(&self) -> PathBuf {
        self.root_path.clone().unwrap_or_else(default_home_dir)
    }

    pub fn add_session(&mut self, title: Option<String>) -> &Session {
        let title = title.unwrap_or_else(|| {
            if self.sessions.is_empty() {
                "新会话".to_string()
            } else {
                format!("会话 {}", self.sessions.len() + 1)
            }
        });
        let session = Session::new(title, self.effective_root());
        self.collapsed = false;
        self.sessions.insert(0, session);
        &self.sessions[0]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkOpenMode {
    #[default]
    Ask,
    InApp,
    External,
}

impl LinkOpenMode {
    pub fn label(&self) -> &'static str {
        match self {
            LinkOpenMode::Ask => "链接: 询问",
            LinkOpenMode::InApp => "链接: 内置",
            LinkOpenMode::External => "链接: 外部",
        }
    }

    pub fn cycle(self) -> Self {
        match self {
            LinkOpenMode::Ask => LinkOpenMode::InApp,
            LinkOpenMode::InApp => LinkOpenMode::External,
            LinkOpenMode::External => LinkOpenMode::Ask,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkspaceData {
    pub projects: Vec<Project>,
    pub active_session_id: Option<SessionId>,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default = "default_file_tree_width")]
    pub file_tree_width: f32,
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    #[serde(default = "default_auto_archive")]
    pub auto_archive: bool,
    #[serde(default = "default_notify_on_complete")]
    pub notify_on_complete: bool,
    #[serde(default)]
    pub link_open_mode: LinkOpenMode,
}

fn default_sidebar_width() -> f32 {
    264.0
}

fn default_file_tree_width() -> f32 {
    240.0
}

fn default_font_size() -> f32 {
    13.5
}

fn default_auto_archive() -> bool {
    true
}

fn default_notify_on_complete() -> bool {
    true
}

impl Default for WorkspaceData {
    fn default() -> Self {
        let default_project = Project::new_unbound("自由工作区");
        let active_session_id = default_project.sessions.first().map(|s| s.id);
        Self {
            projects: vec![default_project],
            active_session_id,
            sidebar_width: default_sidebar_width(),
            file_tree_width: default_file_tree_width(),
            sidebar_hidden: false,
            font_size: default_font_size(),
            auto_archive: true,
            notify_on_complete: true,
            link_open_mode: LinkOpenMode::Ask,
        }
    }
}

impl WorkspaceData {
    pub fn find_session(&self, session_id: SessionId) -> Option<(&Project, &Session)> {
        for project in &self.projects {
            if let Some(session) = project.sessions.iter().find(|s| s.id == session_id) {
                return Some((project, session));
            }
        }
        None
    }

    pub fn find_session_mut(&mut self, session_id: SessionId) -> Option<&mut Session> {
        for project in &mut self.projects {
            if let Some(session) = project.sessions.iter_mut().find(|s| s.id == session_id) {
                return Some(session);
            }
        }
        None
    }

    pub fn active_session(&self) -> Option<(&Project, &Session)> {
        self.active_session_id
            .and_then(|id| self.find_session(id))
            .or_else(|| {
                self.projects
                    .iter()
                    .filter(|p| !p.archived)
                    .find_map(|p| p.sessions.first().map(|s| (p, s)))
            })
            .or_else(|| {
                self.projects
                    .iter()
                    .find_map(|p| p.sessions.first().map(|s| (p, s)))
            })
    }

    pub fn active_session_mut(&mut self) -> Option<&mut Session> {
        let id = self.active_session_id?;
        self.find_session_mut(id)
    }

    pub fn existing_project_roots(&self) -> Vec<PathBuf> {
        self.projects
            .iter()
            .filter_map(|p| p.root_path.clone())
            .collect()
    }

    /// Minimalist creation: create an unbound project immediately without forcing a folder dialog.
    pub fn create_blank_project(&mut self) -> (ProjectId, SessionId) {
        let default_name = {
            let count = self.projects.iter().filter(|p| p.root_path.is_none()).count();
            if count == 0 {
                "新项目".to_string()
            } else {
                format!("新项目 {}", count + 1)
            }
        };
        let project = Project::new_unbound(default_name);
        let project_id = project.id;
        let session_id = project.sessions[0].id;
        self.projects.push(project);
        self.active_session_id = Some(session_id);
        (project_id, session_id)
    }

    pub fn add_or_focus_project(&mut self, root_path: PathBuf) -> (ProjectId, SessionId) {
        if let Some(existing) = self
            .projects
            .iter_mut()
            .find(|p| p.root_path.as_deref() == Some(root_path.as_path()))
        {
            existing.archived = false;
            existing.collapsed = false;
            let project_id = existing.id;
            let session_id = if let Some(s) = existing.sessions.first() {
                s.id
            } else {
                existing.add_session(None).id
            };
            self.active_session_id = Some(session_id);
            return (project_id, session_id);
        }

        let project = Project::new_with_path(root_path);
        let project_id = project.id;
        let session_id = project.sessions[0].id;
        self.projects.push(project);
        self.active_session_id = Some(session_id);
        (project_id, session_id)
    }

    /// Bind or update a project's directory.
    pub fn bind_project_path(&mut self, project_id: ProjectId, path: Option<PathBuf>) {
        if let Some(project) = self.projects.iter_mut().find(|p| p.id == project_id) {
            // If project still has a generic placeholder name, update it to the bound directory's name
            if let Some(ref p) = path {
                if project.name == "新项目"
                    || project.name.starts_with("新项目 ")
                    || project.name == "自由工作区"
                {
                    if let Some(dir_name) = p.file_name().and_then(|s| s.to_str()) {
                        if !dir_name.is_empty() {
                            project.name = dir_name.to_string();
                        }
                    }
                }
            }
            project.root_path = path;
        }
    }

    /// Archive `session_id` into an existing project matching `target_root`,
    /// or auto-create a new bound project for `target_root` and move the session there.
    /// Returns `Some((target_project_id, created_new_project))`.
    pub fn archive_session_to_path(
        &mut self,
        session_id: SessionId,
        target_root: PathBuf,
    ) -> Option<(ProjectId, bool)> {
        let target_norm = target_root
            .canonicalize()
            .unwrap_or_else(|_| target_root.clone());

        // Locate current owner project
        let (src_proj_idx, sess_idx) = self.projects.iter().enumerate().find_map(|(pi, p)| {
            p.sessions
                .iter()
                .position(|s| s.id == session_id)
                .map(|si| (pi, si))
        })?;

        // Already in the matching project? Nothing to do.
        if let Some(src_root) = &self.projects[src_proj_idx].root_path {
            let src_norm = src_root.canonicalize().unwrap_or_else(|_| src_root.clone());
            if src_norm == target_norm {
                return None;
            }
        }

        // Check if a project already exists for `target_root`
        let existing_target_idx = self.projects.iter().position(|p| {
            p.root_path.as_ref().is_some_and(|r| {
                let rn = r.canonicalize().unwrap_or_else(|_| r.clone());
                rn == target_norm
            })
        });

        // Check if source project is a temporary unbound placeholder that will become empty
        let replace_in_place = existing_target_idx.is_none()
            && self.projects[src_proj_idx].root_path.is_none()
            && self.projects[src_proj_idx].sessions.len() == 1
            && self.projects[src_proj_idx].name != "自由工作区";

        // Remove session from source project (preserving all TerminalIds & layout!)
        let mut session = self.projects[src_proj_idx].sessions.remove(sess_idx);
        session.touch();

        let (target_project_id, created_new) = if let Some(target_idx) = existing_target_idx {
            let target = &mut self.projects[target_idx];
            target.archived = false;
            target.collapsed = false;
            target.sessions.insert(0, session);
            (target.id, false)
        } else if replace_in_place {
            // Convert in-place so the project never jumps to another position in the sidebar
            let mut new_project = Project::new_empty_with_path(target_root);
            let new_pid = new_project.id;
            new_project.sessions.push(session);
            self.projects[src_proj_idx] = new_project;
            return Some((new_pid, true));
        } else {
            let mut new_project = Project::new_empty_with_path(target_root);
            let new_pid = new_project.id;
            new_project.sessions.push(session);
            self.projects.push(new_project);
            (new_pid, true)
        };

        // Keep default "自由工作区" around for future scratch terminals,
        // but clean up temporary empty unbound "新项目" placeholders so sidebar stays neat.
        let remove_empty_placeholder = self.projects.len() > 1
            && self.projects[src_proj_idx].root_path.is_none()
            && self.projects[src_proj_idx].sessions.is_empty()
            && self.projects[src_proj_idx].name != "自由工作区";
        if remove_empty_placeholder {
            self.projects.remove(src_proj_idx);
        }

        Some((target_project_id, created_new))
    }

    /// Manually reorder a project to `target_index` (0..=projects.len()).
    /// Never auto-sorts; strictly preserves user-chosen order.
    pub fn reorder_project(&mut self, dragged_id: ProjectId, target_index: usize) -> bool {
        let Some(from_idx) = self.projects.iter().position(|p| p.id == dragged_id) else {
            return false;
        };
        let bounded_target = target_index.min(self.projects.len());
        if from_idx == bounded_target || from_idx + 1 == bounded_target {
            return false;
        }
        let project = self.projects.remove(from_idx);
        let insert_idx = if from_idx < bounded_target {
            bounded_target - 1
        } else {
            bounded_target
        };
        self.projects.insert(insert_idx, project);
        true
    }

    /// Manually reorder a session within its project to `target_index` (0..=sessions.len()).
    pub fn reorder_session(
        &mut self,
        project_id: ProjectId,
        dragged_id: SessionId,
        target_index: usize,
    ) -> bool {
        let Some(project) = self.projects.iter_mut().find(|p| p.id == project_id) else {
            return false;
        };
        let Some(from_idx) = project.sessions.iter().position(|s| s.id == dragged_id) else {
            return false;
        };
        let bounded_target = target_index.min(project.sessions.len());
        if from_idx == bounded_target || from_idx + 1 == bounded_target {
            return false;
        }
        let session = project.sessions.remove(from_idx);
        let insert_idx = if from_idx < bounded_target {
            bounded_target - 1
        } else {
            bounded_target
        };
        project.sessions.insert(insert_idx, session);
        true
    }

    /// Remove a session and return all terminal IDs that belonged to it.
    pub fn remove_session(&mut self, session_id: SessionId) -> Vec<TerminalId> {
        let mut removed_terminals = Vec::new();
        for project in &mut self.projects {
            if let Some(pos) = project.sessions.iter().position(|s| s.id == session_id) {
                let removed = project.sessions.remove(pos);
                removed_terminals = removed.all_terminal_ids();
                break;
            }
        }
        if self.active_session_id == Some(session_id) {
            self.active_session_id = self
                .projects
                .iter()
                .filter(|p| !p.archived)
                .find_map(|p| p.sessions.first().map(|s| s.id));
        }
        removed_terminals
    }

    #[cfg(test)]
    pub fn visible_project_count(&self) -> usize {
        self.projects.iter().filter(|p| !p.archived).count()
    }

    pub fn archived_project_count(&self) -> usize {
        self.projects.iter().filter(|p| p.archived).count()
    }

    /// Archive (hide) or restore a project.
    /// When archiving the project that owns `active_session_id`, switches to the first visible project's session.
    pub fn set_project_archived(&mut self, project_id: ProjectId, archived: bool) {
        let mut affected_sessions: Vec<SessionId> = Vec::new();
        if let Some(p) = self.projects.iter_mut().find(|p| p.id == project_id) {
            p.archived = archived;
            if !archived {
                p.collapsed = false;
                if p.sessions.is_empty() {
                    p.add_session(None);
                }
            }
            affected_sessions = p.sessions.iter().map(|s| s.id).collect();
        }
        if archived {
            if let Some(active) = self.active_session_id {
                if affected_sessions.contains(&active) {
                    self.active_session_id = self
                        .projects
                        .iter()
                        .filter(|p| !p.archived)
                        .find_map(|p| p.sessions.first().map(|s| s.id));
                }
            }
        } else if let Some(first_sid) = affected_sessions.first().copied() {
            self.active_session_id = Some(first_sid);
        }
    }

    /// Remove a project and return all terminal IDs that belonged to its sessions.
    pub fn remove_project(&mut self, project_id: ProjectId) -> Vec<TerminalId> {
        let mut removed_terminals = Vec::new();
        if let Some(pos) = self.projects.iter().position(|p| p.id == project_id) {
            let removed = self.projects.remove(pos);
            for s in &removed.sessions {
                removed_terminals.extend(s.all_terminal_ids());
            }
            if let Some(active) = self.active_session_id {
                if removed.sessions.iter().any(|s| s.id == active) {
                    self.active_session_id = self
                        .projects
                        .iter()
                        .filter(|p| !p.archived)
                        .find_map(|p| p.sessions.first().map(|s| s.id));
                }
            }
        }
        removed_terminals
    }

    pub fn format_relative_time(unix_secs: u64) -> String {
        let now = now_unix_secs();
        let diff = now.saturating_sub(unix_secs);
        if diff < 60 {
            "刚刚".to_string()
        } else if diff < 3600 {
            format!("{}分", diff / 60)
        } else if diff < 86400 {
            format!("{}时", diff / 3600)
        } else if diff < 172_800 {
            "昨天".to_string()
        } else {
            format!("{}天", diff / 86400)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_session_creates_new_project_then_merges_into_existing() {
        let mut data = WorkspaceData::default();
        let inbox_id = data.projects[0].id;
        let s1 = data.projects[0].sessions[0].id;
        let s2 = data.projects[0].add_session(Some("任务2".into())).id;

        let target = PathBuf::from("/tmp/one_test_proj_a");
        // First session creates new bound project
        let (proj_id, created) = data.archive_session_to_path(s1, target.clone()).unwrap();
        assert!(created);
        assert_ne!(proj_id, inbox_id);
        assert_eq!(data.projects.len(), 2);

        // Second session archives into the SAME existing project
        let (proj_id_2, created_2) = data.archive_session_to_path(s2, target).unwrap();
        assert!(!created_2);
        assert_eq!(proj_id_2, proj_id);
        assert_eq!(data.projects.len(), 2);
        let target_proj = data.projects.iter().find(|p| p.id == proj_id).unwrap();
        assert_eq!(target_proj.sessions.len(), 2);
    }

    #[test]
    fn manual_reorder_project_up_down_and_end() {
        let mut data = WorkspaceData::default();
        let p0 = data.projects[0].id;
        let (p1, _) = data.create_blank_project();
        let (p2, _) = data.create_blank_project();
        let ids = |d: &WorkspaceData| d.projects.iter().map(|p| p.id).collect::<Vec<_>>();
        assert_eq!(ids(&data), vec![p0, p1, p2]);

        // Move p2 before p0
        assert!(data.reorder_project(p2, 0));
        assert_eq!(ids(&data), vec![p2, p0, p1]);

        // Move p2 to the very end
        assert!(data.reorder_project(p2, 3));
        assert_eq!(ids(&data), vec![p0, p1, p2]);

        // No-op when dropping on same slot
        assert!(!data.reorder_project(p1, 1));
        assert!(!data.reorder_project(p1, 2));
        assert_eq!(ids(&data), vec![p0, p1, p2]);
    }

    #[test]
    fn manual_reorder_session_up_down_and_end() {
        let mut data = WorkspaceData::default();
        let pid = data.projects[0].id;
        let s_old = data.projects[0].sessions[0].id;
        let s_mid = data.projects[0].add_session(Some("定时查询".into())).id;
        let s_top = data.projects[0].add_session(Some("任务处理".into())).id;
        let sids = |d: &WorkspaceData| {
            d.projects[0]
                .sessions
                .iter()
                .map(|s| s.id)
                .collect::<Vec<_>>()
        };
        // add_session inserts at 0, so initial order is [s_top, s_mid, s_old]
        assert_eq!(sids(&data), vec![s_top, s_mid, s_old]);

        // Move bottom session (s_old) to top
        assert!(data.reorder_session(pid, s_old, 0));
        assert_eq!(sids(&data), vec![s_old, s_top, s_mid]);

        // Move s_old to the very end
        assert!(data.reorder_session(pid, s_old, 3));
        assert_eq!(sids(&data), vec![s_top, s_mid, s_old]);

        // Move s_top between s_mid and s_old
        assert!(data.reorder_session(pid, s_top, 2));
        assert_eq!(sids(&data), vec![s_mid, s_top, s_old]);

        // No-op when dropping on same slot
        assert!(!data.reorder_session(pid, s_top, 1));
        assert!(!data.reorder_session(pid, s_top, 2));
        assert_eq!(sids(&data), vec![s_mid, s_top, s_old]);
    }

    #[test]
    fn archive_and_restore_project_switches_active_session() {
        let mut data = WorkspaceData::default();
        let p0 = data.projects[0].id;
        let s0 = data.projects[0].sessions[0].id;
        let (p1, s1) = data.create_blank_project();
        assert_eq!(data.active_session_id, Some(s1));
        assert_eq!(data.visible_project_count(), 2);
        assert_eq!(data.archived_project_count(), 0);

        // Archiving active project p1 falls back to visible p0's session
        data.set_project_archived(p1, true);
        assert_eq!(data.visible_project_count(), 1);
        assert_eq!(data.archived_project_count(), 1);
        assert_eq!(data.active_session_id, Some(s0));
        assert!(data.projects.iter().find(|p| p.id == p1).unwrap().archived);
        assert!(!data.projects.iter().find(|p| p.id == p0).unwrap().archived);

        // Restoring p1 makes it visible and selects its session again
        data.set_project_archived(p1, false);
        assert_eq!(data.visible_project_count(), 2);
        assert_eq!(data.archived_project_count(), 0);
        assert_eq!(data.active_session_id, Some(s1));
    }
}
