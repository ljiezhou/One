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
    pub fn new(title: impl Into<String>, root_path: PathBuf) -> Self {
        let now = now_unix_secs();
        let tab_title = root_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("shell")
            .to_string();
        let pane = Pane::new(TerminalTab::new(root_path, tab_title));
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
    pub root_path: PathBuf,
    #[serde(default)]
    pub collapsed: bool,
    pub sessions: Vec<Session>,
}

impl Project {
    pub fn new(root_path: PathBuf) -> Self {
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
            root_path,
            collapsed: false,
            sessions: vec![first_session],
        }
    }

    pub fn add_session(&mut self, title: Option<String>) -> &Session {
        let title = title.unwrap_or_else(|| {
            if self.sessions.is_empty() {
                "新会话".to_string()
            } else {
                format!("会话 {}", self.sessions.len() + 1)
            }
        });
        let session = Session::new(title, self.root_path.clone());
        self.collapsed = false;
        self.sessions.insert(0, session);
        &self.sessions[0]
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct WorkspaceData {
    pub projects: Vec<Project>,
    pub active_session_id: Option<SessionId>,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default)]
    pub sidebar_hidden: bool,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
}

fn default_sidebar_width() -> f32 {
    264.0
}

fn default_font_size() -> f32 {
    13.5
}

impl Default for WorkspaceData {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
        let default_project = Project::new(home);
        let active_session_id = default_project.sessions.first().map(|s| s.id);
        Self {
            projects: vec![default_project],
            active_session_id,
            sidebar_width: default_sidebar_width(),
            sidebar_hidden: false,
            font_size: default_font_size(),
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
                    .find_map(|p| p.sessions.first().map(|s| (p, s)))
            })
    }

    pub fn active_session_mut(&mut self) -> Option<&mut Session> {
        let id = self.active_session_id?;
        self.find_session_mut(id)
    }

    pub fn add_or_focus_project(&mut self, root_path: PathBuf) -> (ProjectId, SessionId) {
        if let Some(existing) = self.projects.iter_mut().find(|p| p.root_path == root_path) {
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

        let project = Project::new(root_path);
        let project_id = project.id;
        let session_id = project.sessions[0].id;
        self.projects.push(project);
        self.active_session_id = Some(session_id);
        (project_id, session_id)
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
                .find_map(|p| p.sessions.first().map(|s| s.id));
        }
        removed_terminals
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
