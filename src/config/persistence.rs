use crate::model::WorkspaceData;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub fn app_data_dir() -> PathBuf {
    if let Ok(custom_dir) = std::env::var("ONE_DATA_DIR") {
        let trimmed = custom_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let folder_name = if cfg!(debug_assertions) {
        "One-Dev"
    } else {
        "One"
    };
    let base = dirs::data_dir().unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".one")
    });
    base.join(folder_name)
}

pub fn workspace_file_path() -> PathBuf {
    app_data_dir().join("workspace.json")
}

pub fn load_workspace() -> WorkspaceData {
    load_workspace_from(&workspace_file_path())
}

pub fn load_workspace_from(path: &Path) -> WorkspaceData {
    match fs::read_to_string(path) {
        Ok(content) => match serde_json::from_str::<WorkspaceData>(&content) {
            Ok(mut data) => {
                // Normalize legacy home-dir-as-root projects into unbound scratch workspaces
                if let Some(home) = dirs::home_dir() {
                    for p in &mut data.projects {
                        if p.root_path.as_deref() == Some(home.as_path()) {
                            p.root_path = None;
                        }
                    }
                }
                // Ensure valid active session if projects exist
                if data.active_session_id.is_none()
                    || data
                        .active_session_id
                        .and_then(|id| data.find_session(id))
                        .is_none()
                {
                    data.active_session_id = data
                        .projects
                        .iter()
                        .find_map(|p| p.sessions.first().map(|s| s.id));
                }
                if data.projects.is_empty() {
                    WorkspaceData::default()
                } else {
                    data
                }
            }
            Err(_) => WorkspaceData::default(),
        },
        Err(_) => WorkspaceData::default(),
    }
}

pub fn save_workspace(data: &WorkspaceData) -> io::Result<()> {
    save_workspace_to(&workspace_file_path(), data)
}

pub fn save_workspace_to(path: &Path, data: &WorkspaceData) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("json.tmp");
    let json = serde_json::to_string_pretty(data)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    fs::write(&tmp_path, json)?;
    fs::rename(&tmp_path, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Pane, SplitDirection, TerminalTab};

    #[test]
    fn roundtrip_save_and_load_workspace() {
        let dir = std::env::temp_dir().join(format!("one_persist_test_{}", uuid::Uuid::new_v4()));
        let file = dir.join("workspace.json");

        let mut data = WorkspaceData::default();
        let (_, sid) = data.add_or_focus_project(PathBuf::from("/tmp/demo-project"));
        let session = data.find_session_mut(sid).unwrap();
        let p1 = session.focused_pane_id;
        let p2 = Pane::new(TerminalTab::new(PathBuf::from("/tmp/demo-project"), "agy"));
        session.layout.split_pane(p1, SplitDirection::Horizontal, p2);

        save_workspace_to(&file, &data).unwrap();
        let loaded = load_workspace_from(&file);

        assert_eq!(loaded.projects.len(), data.projects.len());
        let (_, loaded_session) = loaded.find_session(sid).unwrap();
        assert_eq!(loaded_session.layout.pane_count(), 2);

        let _ = fs::remove_dir_all(&dir);
    }
}
