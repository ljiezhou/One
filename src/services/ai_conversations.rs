use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AiSource {
    Codex,
    AgyCli,
    AgyDesktop,
}

impl AiSource {
    pub fn short_label(&self) -> &'static str {
        match self {
            AiSource::Codex => "Codex",
            AiSource::AgyCli => "AGY",
            AiSource::AgyDesktop => "客户端",
        }
    }

    pub fn resume_command(&self, id: &str) -> Option<String> {
        match self {
            AiSource::Codex => Some(format!("codex resume {}", id)),
            AiSource::AgyCli => Some(format!("agy --resume {}", id)),
            AiSource::AgyDesktop => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AiConversationItem {
    pub id: String,
    pub source: AiSource,
    pub title: String,
    pub updated_at_secs: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProjectAiSummary {
    pub codex_count: usize,
    pub agy_cli_count: usize,
    pub agy_desktop_count: usize,
    pub items: Vec<AiConversationItem>,
}

impl ProjectAiSummary {
    pub fn total(&self) -> usize {
        self.codex_count + self.agy_cli_count + self.agy_desktop_count
    }
}

/// Raw conversation record scanned once from disk and matched across all open projects.
struct RawRecord {
    id: String,
    source: AiSource,
    title: String,
    updated_at_secs: u64,
    paths: Vec<PathBuf>,
}

/// Scan local Codex, Antigravity CLI, and Antigravity Desktop SQLite databases (read-only)
/// and group conversations by matching project root directories.
pub fn scan_projects_ai_conversations(
    project_roots: &[(uuid::Uuid, PathBuf)],
) -> HashMap<uuid::Uuid, ProjectAiSummary> {
    let mut result: HashMap<uuid::Uuid, ProjectAiSummary> = HashMap::new();
    if project_roots.is_empty() {
        return result;
    }

    let normalized_projects: Vec<(uuid::Uuid, PathBuf)> = project_roots
        .iter()
        .map(|(id, p)| (*id, normalize_path(p)))
        .collect();

    let mut records = Vec::new();
    if let Some(home) = dirs::home_dir() {
        scan_codex(&home, &mut records);
        scan_antigravity_db(
            &home
                .join(".gemini")
                .join("antigravity-cli")
                .join("conversation_summaries.db"),
            AiSource::AgyCli,
            &mut records,
        );
        scan_antigravity_db(
            &home
                .join(".gemini")
                .join("antigravity")
                .join("conversation_summaries.db"),
            AiSource::AgyDesktop,
            &mut records,
        );
    }

    for rec in records {
        for (pid, proj_root) in &normalized_projects {
            let matched = rec
                .paths
                .iter()
                .any(|p| p == proj_root || p.starts_with(proj_root));
            if !matched {
                continue;
            }
            let summary = result.entry(*pid).or_default();
            match rec.source {
                AiSource::Codex => summary.codex_count += 1,
                AiSource::AgyCli => summary.agy_cli_count += 1,
                AiSource::AgyDesktop => summary.agy_desktop_count += 1,
            }
            summary.items.push(AiConversationItem {
                id: rec.id.clone(),
                source: rec.source,
                title: rec.title.clone(),
                updated_at_secs: rec.updated_at_secs,
            });
        }
    }

    for summary in result.values_mut() {
        summary
            .items
            .sort_by(|a, b| b.updated_at_secs.cmp(&a.updated_at_secs));
        summary.items.truncate(30);
    }

    result
}

fn open_readonly_sqlite(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags).ok()?;
    let _ = conn.busy_timeout(Duration::from_millis(150));
    Some(conn)
}

fn find_latest_codex_state_db(home: &Path) -> Option<PathBuf> {
    let codex_dir = home.join(".codex");
    let entries = fs::read_dir(&codex_dir).ok()?;
    let mut best: Option<(u32, PathBuf)> = None;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if let Some(rest) = name_str.strip_prefix("state_") {
            if let Some(num_str) = rest.strip_suffix(".sqlite") {
                if let Ok(num) = num_str.parse::<u32>() {
                    if best.as_ref().is_none_or(|(b, _)| num > *b) {
                        best = Some((num, entry.path()));
                    }
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

fn scan_codex(home: &Path, out: &mut Vec<RawRecord>) {
    let Some(db_path) = find_latest_codex_state_db(home) else {
        return;
    };
    let Some(conn) = open_readonly_sqlite(&db_path) else {
        return;
    };

    let sql = "SELECT id, COALESCE(NULLIF(name, ''), NULLIF(title, ''), first_user_message, ''), cwd, updated_at
               FROM threads
               WHERE archived = 0
                 AND attached_thread_parent_id IS NULL
                 AND source NOT LIKE '{\"subagent\"%'";
    let Ok(mut stmt) = conn.prepare(sql) else {
        return;
    };
    let Ok(rows) = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let title: String = row.get(1)?;
        let cwd: String = row.get(2)?;
        let updated_at: i64 = row.get(3)?;
        Ok((id, title, cwd, updated_at))
    }) else {
        return;
    };

    for row in rows.flatten() {
        let (id, raw_title, cwd, updated_at) = row;
        if cwd.trim().is_empty() {
            continue;
        }
        let title = clean_title(&raw_title, "Codex 对话");
        let path = normalize_path(Path::new(&cwd));
        out.push(RawRecord {
            id,
            source: AiSource::Codex,
            title,
            updated_at_secs: updated_at.max(0) as u64,
            paths: vec![path],
        });
    }
}

fn scan_antigravity_db(db_path: &Path, source: AiSource, out: &mut Vec<RawRecord>) {
    let Some(conn) = open_readonly_sqlite(db_path) else {
        return;
    };

    let sql = "SELECT conversation_id, title, workspace_uris, CAST(strftime('%s', last_modified_time) AS INTEGER)
               FROM conversation_summaries
               WHERE parent_conversation_id = ''
                 AND killed = 0
                 AND workspace_uris <> ''";
    let Ok(mut stmt) = conn.prepare(sql) else {
        return;
    };
    let Ok(rows) = stmt.query_map([], |row| {
        let id: String = row.get(0)?;
        let title: String = row.get(1)?;
        let uris_json: String = row.get(2)?;
        let ts: Option<i64> = row.get(3)?;
        Ok((id, title, uris_json, ts.unwrap_or(0)))
    }) else {
        return;
    };

    let fallback_name = match source {
        AiSource::AgyCli => "AGY CLI 对话",
        AiSource::AgyDesktop => "AGY 客户端对话",
        AiSource::Codex => "Codex 对话",
    };

    for row in rows.flatten() {
        let (id, raw_title, uris_json, ts) = row;
        let paths = parse_workspace_uris(&uris_json);
        if paths.is_empty() {
            continue;
        }
        let title = clean_title(&raw_title, fallback_name);
        out.push(RawRecord {
            id,
            source,
            title,
            updated_at_secs: ts.max(0) as u64,
            paths,
        });
    }
}

fn parse_workspace_uris(uris_json: &str) -> Vec<PathBuf> {
    let Ok(uris) = serde_json::from_str::<Vec<String>>(uris_json) else {
        return Vec::new();
    };
    uris.into_iter()
        .filter_map(|uri| file_uri_to_path(&uri))
        .map(|p| normalize_path(&p))
        .collect()
}

pub fn file_uri_to_path(uri: &str) -> Option<PathBuf> {
    let raw = uri.strip_prefix("file://")?;
    let decoded = percent_decode(raw);
    let trimmed = decoded.trim_end_matches('/');
    if trimmed.is_empty() {
        None
    } else {
        Some(PathBuf::from(trimmed))
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() {
        PathBuf::from("/")
    } else {
        PathBuf::from(trimmed)
    }
}

fn clean_title(raw: &str, fallback: &str) -> String {
    let first_line = raw
        .lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if first_line.is_empty() {
        fallback.to_string()
    } else {
        let mut chars = first_line.chars();
        let head: String = chars.by_ref().take(36).collect();
        if chars.next().is_some() {
            format!("{}…", head)
        } else {
            head
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_file_uris_with_cjk_and_spaces() {
        let p = file_uri_to_path("file:///Users/demo/%E4%B8%AD%E6%96%87%20dir/").unwrap();
        assert_eq!(p, PathBuf::from("/Users/demo/中文 dir"));
    }

    #[test]
    fn cleans_multiline_titles() {
        assert_eq!(clean_title("\n  你好世界\n第二行", "fallback"), "你好世界");
        assert_eq!(clean_title("   \n ", "fallback"), "fallback");
    }
}
