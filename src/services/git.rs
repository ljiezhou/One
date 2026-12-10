use std::fs;
use std::path::{Path, PathBuf};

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

fn find_git_dir(start: &Path) -> Option<PathBuf> {
    let mut cur = start;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_branch_in_current_repo() {
        let cwd = std::env::current_dir().unwrap();
        let branch = detect_git_branch(&cwd);
        assert!(branch.is_some());
    }
}
