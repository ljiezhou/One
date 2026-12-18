use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Ultra-fast git branch reader without spawning any `git` subprocess.
/// Supports normal `.git/HEAD` directories as well as git worktree `.git` pointer files.
pub fn detect_git_branch(path: &Path) -> Option<String> {
    let git_dir = find_git_dir(path)?;
    let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    if let Some(ref_path) = head.strip_prefix("ref: ") {
        if let Some(branch) = ref_path.strip_prefix("refs/heads/") {
            return Some(branch.to_string());
        }
        return Some(ref_path.rsplit('/').next().unwrap_or(ref_path).to_string());
    }
    // Detached HEAD commit hash -> short 7-char SHA
    if head.len() >= 7 {
        Some(head[..7].to_string())
    } else if !head.is_empty() {
        Some(head.to_string())
    } else {
        None
    }
}

/// Find the git repository working-tree root containing `start`, if any.
pub fn find_git_root(start: &Path) -> Option<PathBuf> {
    let mut cur = if start.is_file() {
        start.parent()?
    } else {
        start
    };
    loop {
        let dot_git = cur.join(".git");
        if dot_git.is_dir() || dot_git.is_file() {
            return Some(cur.to_path_buf());
        }
        cur = cur.parent()?;
    }
}

fn find_git_dir(start: &Path) -> Option<PathBuf> {
    let mut cur = if start.is_file() {
        start.parent()?
    } else {
        start
    };
    loop {
        let dot_git = cur.join(".git");
        if dot_git.is_dir() {
            return Some(dot_git);
        }
        if dot_git.is_file() {
            if let Ok(content) = fs::read_to_string(&dot_git) {
                if let Some(gitdir) = content.trim().strip_prefix("gitdir: ") {
                    let p = PathBuf::from(gitdir.trim());
                    return Some(if p.is_absolute() { p } else { cur.join(p) });
                }
            }
        }
        cur = cur.parent()?;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitChangeKind {
    Modified,
    Added,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

impl GitChangeKind {
    pub fn badge(self) -> &'static str {
        match self {
            GitChangeKind::Modified => "M",
            GitChangeKind::Added => "A",
            GitChangeKind::Deleted => "D",
            GitChangeKind::Renamed => "R",
            GitChangeKind::Untracked => "?",
            GitChangeKind::Conflicted => "!",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitFileChange {
    pub repo_root: PathBuf,
    pub repo_label: Option<String>,
    pub rel_path: String,
    pub full_path: PathBuf,
    pub kind: GitChangeKind,
    pub staged: bool,
}

fn is_skip_scan_dir(name: &str) -> bool {
    name.starts_with('.')
        || matches!(
            name,
            "node_modules"
                | "target"
                | "build"
                | "dist"
                | "out"
                | "Pods"
                | "__pycache__"
                | "venv"
                | ".venv"
                | "DerivedData"
                | "outputs"
        )
}

/// Discover git repositories for `project_root`:
/// - If `project_root` itself is inside a git repo, returns `[repo_root]`.
/// - Otherwise scans up to `max_depth` levels of subdirectories for nested git repos
///   (stopping recursion once a `.git` repo is found and skipping noisy build/vendor folders).
pub fn discover_git_repos(project_root: &Path, max_depth: usize) -> Vec<PathBuf> {
    if let Some(root) = find_git_root(project_root) {
        return vec![root];
    }
    let mut repos = Vec::new();
    collect_nested_git_repos(project_root, 0, max_depth, &mut repos);
    repos.sort();
    repos
}

fn collect_nested_git_repos(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    out: &mut Vec<PathBuf>,
) {
    if depth >= max_depth || out.len() >= 24 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs: Vec<PathBuf> = rd
        .flatten()
        .filter_map(|entry| {
            let ft = entry.file_type().ok()?;
            if !ft.is_dir() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.is_empty() || is_skip_scan_dir(&name) {
                return None;
            }
            Some(entry.path())
        })
        .collect();
    subdirs.sort();

    for sub in subdirs {
        if out.len() >= 24 {
            break;
        }
        let dot_git = sub.join(".git");
        if dot_git.is_dir() || dot_git.is_file() {
            out.push(sub);
            // Do not recurse into a git repo's internal source tree
            continue;
        }
        collect_nested_git_repos(&sub, depth + 1, max_depth, out);
    }
}

/// List uncommitted git working-tree changes under `project_root`.
/// Supports both a direct git repo root AND a non-git workspace folder containing nested git repos.
/// Returns `None` if neither `project_root` nor its subdirectories (up to 3 levels deep) contain any git repo.
pub fn git_status_changes(project_root: &Path) -> Option<Vec<GitFileChange>> {
    let repos = discover_git_repos(project_root, 3);
    if repos.is_empty() {
        return None;
    }

    let is_nested_workspace = find_git_root(project_root).is_none();
    let mut all_changes = Vec::new();

    for repo_root in repos {
        let output = match Command::new("git")
            .arg("-C")
            .arg(&repo_root)
            .args([
                "-c",
                "core.quotepath=false",
                "status",
                "--porcelain=v1",
                "-uall",
            ])
            .output()
        {
            Ok(o) if o.status.success() => o,
            _ => continue,
        };
        let label = if is_nested_workspace {
            repo_root
                .strip_prefix(project_root)
                .ok()
                .map(|p| p.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .or_else(|| {
                    repo_root
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                })
        } else {
            None
        };
        let stdout = String::from_utf8_lossy(&output.stdout);
        all_changes.extend(parse_porcelain_status(&stdout, &repo_root, label.as_deref()));
    }

    Some(all_changes)
}

pub(crate) fn parse_porcelain_status(
    stdout: &str,
    repo_root: &Path,
    repo_label: Option<&str>,
) -> Vec<GitFileChange> {
    let mut changes = Vec::new();
    for line in stdout.lines() {
        if line.len() < 4 {
            continue;
        }
        let bytes = line.as_bytes();
        let x = bytes[0] as char;
        let y = bytes[1] as char;
        let raw_path = line[3..].trim();
        if raw_path.is_empty() {
            continue;
        }
        // Handle rename syntax `old -> new`
        let rel_path = if let Some((_, new_p)) = raw_path.split_once(" -> ") {
            new_p.trim_matches('"').to_string()
        } else {
            raw_path.trim_matches('"').to_string()
        };

        let (kind, staged) = match (x, y) {
            ('?', '?') => (GitChangeKind::Untracked, false),
            ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D') => (GitChangeKind::Conflicted, false),
            ('R', _) => (GitChangeKind::Renamed, true),
            ('A', _) => (GitChangeKind::Added, true),
            ('D', _) => (GitChangeKind::Deleted, true),
            (_, 'D') => (GitChangeKind::Deleted, false),
            ('M', ' ') => (GitChangeKind::Modified, true),
            (_, 'M') | ('M', _) => (GitChangeKind::Modified, x != ' '),
            _ => (GitChangeKind::Modified, x != ' '),
        };

        changes.push(GitFileChange {
            repo_root: repo_root.to_path_buf(),
            repo_label: repo_label.map(str::to_string),
            full_path: repo_root.join(&rel_path),
            rel_path,
            kind,
            staged,
        });
    }
    changes
}

/// Produce a unified diff string for `full_path` inside `repo_root`.
/// Falls back to synthetic `+` diff for untracked new files.
pub fn git_file_diff(repo_root: &Path, full_path: &Path) -> Result<String, String> {
    let actual_root = find_git_root(repo_root)
        .or_else(|| find_git_root(full_path))
        .ok_or_else(|| "当前目录不是 Git 仓库".to_string())?;

    let root_canon = actual_root
        .canonicalize()
        .unwrap_or_else(|_| actual_root.clone());
    let file_canon = full_path
        .canonicalize()
        .unwrap_or_else(|_| full_path.to_path_buf());
    let rel = file_canon
        .strip_prefix(&root_canon)
        .or_else(|_| full_path.strip_prefix(&actual_root))
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| full_path.to_string_lossy().into_owned());

    // Prefer `git diff HEAD -- <rel>` so both staged and unstaged changes are shown together
    let out = Command::new("git")
        .arg("-C")
        .arg(&actual_root)
        .args(["-c", "core.quotepath=false", "diff", "HEAD", "--", &rel])
        .output()
        .map_err(|e| format!("执行 git diff 失败: {}", e))?;

    let text = if out.status.success() && !out.stdout.is_empty() {
        String::from_utf8_lossy(&out.stdout).into_owned()
    } else {
        // Fallback when repo has no HEAD commit yet, or diff is staged-only
        let out2 = Command::new("git")
            .arg("-C")
            .arg(&actual_root)
            .args(["-c", "core.quotepath=false", "diff", "--", &rel])
            .output()
            .map_err(|e| format!("执行 git diff 失败: {}", e))?;
        let mut s = String::from_utf8_lossy(&out2.stdout).into_owned();
        if s.trim().is_empty() {
            let out3 = Command::new("git")
                .arg("-C")
                .arg(&actual_root)
                .args(["-c", "core.quotepath=false", "diff", "--cached", "--", &rel])
                .output()
                .map_err(|e| format!("执行 git diff --cached 失败: {}", e))?;
            s = String::from_utf8_lossy(&out3.stdout).into_owned();
        }
        s
    };

    if !text.trim().is_empty() {
        return Ok(text);
    }

    // Untracked new file: synthesize unified diff so users can review additions with green highlight
    if full_path.is_file() {
        if let Ok(bytes) = fs::read(full_path) {
            if bytes.len() > 512 * 1024 {
                return Ok(format!(
                    "diff --git a/{0} b/{0}\nnew file\n--- /dev/null\n+++ b/{0}\n@@ -0,0 +1 @@\n+ (文件较大，请切回「原文」查看)",
                    rel
                ));
            }
            if bytes.iter().take(4096).any(|&b| b == 0) {
                return Ok(format!(
                    "diff --git a/{0} b/{0}\nnew binary file",
                    rel
                ));
            }
            let content = String::from_utf8_lossy(&bytes);
            let lines: Vec<&str> = content.lines().collect();
            let mut buf = String::new();
            buf.push_str(&format!("diff --git a/{0} b/{0}\n", rel));
            buf.push_str("--- /dev/null\n");
            buf.push_str(&format!("+++ b/{}\n", rel));
            buf.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
            for l in lines {
                buf.push('+');
                buf.push_str(l);
                buf.push('\n');
            }
            return Ok(buf);
        }
    }

    Ok("当前文件暂无未提交的 Git 变更。".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_branch_in_current_repo() {
        let cwd = std::env::current_dir().unwrap();
        let branch = detect_git_branch(&cwd);
        assert!(branch.is_some());
    }

    #[test]
    fn parses_porcelain_status_lines_including_renames_and_untracked() {
        let sample = " M src/main.rs\nA  src/new_file.rs\nD  old.txt\nR  a.rs -> b.rs\n?? docs/roadmap.md\n";
        let root = PathBuf::from("/tmp/repo");
        let parsed = parse_porcelain_status(sample, &root, Some("sub/repo"));
        assert_eq!(parsed.len(), 5);
        assert_eq!(parsed[0].kind, GitChangeKind::Modified);
        assert_eq!(parsed[0].rel_path, "src/main.rs");
        assert_eq!(parsed[0].repo_label.as_deref(), Some("sub/repo"));
        assert_eq!(parsed[1].kind, GitChangeKind::Added);
        assert!(parsed[1].staged);
        assert_eq!(parsed[2].kind, GitChangeKind::Deleted);
        assert_eq!(parsed[3].kind, GitChangeKind::Renamed);
        assert_eq!(parsed[3].rel_path, "b.rs");
        assert_eq!(parsed[4].kind, GitChangeKind::Untracked);
        assert_eq!(parsed[4].full_path, root.join("docs/roadmap.md"));
    }

    #[test]
    fn discovers_nested_git_repos_under_non_git_workspace() {
        let base = std::env::temp_dir().join(format!("one_nested_git_{}", uuid::Uuid::new_v4()));
        let r1 = base.join("app_a");
        let r2 = base.join("group").join("app_b");
        let noisy = base.join("node_modules").join("fake_repo");
        fs::create_dir_all(r1.join(".git")).unwrap();
        fs::create_dir_all(r2.join(".git")).unwrap();
        fs::create_dir_all(noisy.join(".git")).unwrap();

        let found = discover_git_repos(&base, 3);
        assert_eq!(found, vec![r1, r2]);

        let _ = fs::remove_dir_all(&base);
    }
}
