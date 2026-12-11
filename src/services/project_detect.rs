use std::path::{Path, PathBuf};

const PROJECT_MARKERS: &[&str] = &[
    ".git",
    "Cargo.toml",
    "package.json",
    "settings.gradle",
    "settings.gradle.kts",
    "pom.xml",
    "pyproject.toml",
    "go.mod",
    "pubspec.yaml",
    "CMakeLists.txt",
    "Makefile",
    "flake.nix",
];

/// Returns true for system or generic home directories that should never auto-create projects.
pub fn is_ignored_dir(path: &Path) -> bool {
    let s = path.to_string_lossy();
    if s == "/"
        || s == "/tmp"
        || s == "/private/tmp"
        || s == "/var"
        || s == "/private/var"
        || s == "/etc"
        || s == "/private/etc"
        || s == "/usr"
        || s == "/bin"
        || s == "/sbin"
        || s == "/opt"
        || s == "/System"
        || s == "/Library"
        || s == "/Applications"
        || s == "/Users"
    {
        return true;
    }

    if let Some(home) = dirs::home_dir() {
        if path == home {
            return true;
        }
        for sub in [
            "Desktop",
            "Downloads",
            "Documents",
            "Library",
            "Movies",
            "Music",
            "Pictures",
            "Public",
        ] {
            if path == home.join(sub) {
                return true;
            }
        }
    }

    false
}

/// Resolve a terminal's live CWD to a meaningful project root directory:
/// 1. Ignores home/system/temp folders.
/// 2. Matches the deepest existing project root if CWD is inside one.
/// 3. Walks upward (stopping before `$HOME`) to find a project marker (`.git`, `Cargo.toml`, etc.).
/// 4. Falls back to `cwd` itself if it's a concrete non-ignored directory.
pub fn resolve_project_root(cwd: &Path, existing_roots: &[PathBuf]) -> Option<PathBuf> {
    if !cwd.is_dir() {
        return None;
    }
    let normalized = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    if is_ignored_dir(&normalized) {
        return None;
    }

    // 1. Prefer the deepest matching existing project root
    let mut best_existing: Option<(&PathBuf, usize)> = None;
    for root in existing_roots {
        let root_norm = root.canonicalize().unwrap_or_else(|_| root.clone());
        if normalized == root_norm || normalized.starts_with(&root_norm) {
            let depth = root_norm.components().count();
            if best_existing.is_none_or(|(_, best_d)| depth > best_d) {
                best_existing = Some((root, depth));
            }
        }
    }
    if let Some((matched, _)) = best_existing {
        return Some(matched.clone());
    }

    // 2. Walk upward for a project marker (never crossing into $HOME or /)
    let home = dirs::home_dir().and_then(|h| h.canonicalize().ok().or(Some(h)));
    let mut cur = normalized.as_path();
    loop {
        if is_ignored_dir(cur) {
            break;
        }
        if let Some(h) = &home {
            if cur == h.as_path() {
                break;
            }
        }
        if has_project_marker(cur) {
            return Some(cur.to_path_buf());
        }
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }

    // 3. Fallback to the concrete directory itself (not under /tmp or system roots)
    if normalized.starts_with("/tmp") || normalized.starts_with("/private/tmp") {
        return None;
    }
    Some(normalized)
}

fn has_project_marker(dir: &Path) -> bool {
    PROJECT_MARKERS.iter().any(|m| dir.join(m).exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn ignores_home_and_tmp_dirs() {
        if let Some(home) = dirs::home_dir() {
            assert_eq!(resolve_project_root(&home, &[]), None);
        }
        assert_eq!(resolve_project_root(Path::new("/tmp"), &[]), None);
    }

    #[test]
    fn resolves_subdir_to_git_or_cargo_project_root() {
        let cwd = std::env::current_dir().unwrap();
        let subdir = cwd.join("src").join("ui");
        let resolved = resolve_project_root(&subdir, &[]).unwrap();
        assert_eq!(
            resolved.canonicalize().unwrap(),
            cwd.canonicalize().unwrap()
        );
    }

    #[test]
    fn prefers_deepest_existing_project_root() {
        let base = std::env::temp_dir().join(format!("one_detect_{}", uuid::Uuid::new_v4()));
        let parent_proj = base.join("workspace");
        let child_proj = parent_proj.join("app_a");
        let deep_sub = child_proj.join("src");
        fs::create_dir_all(&deep_sub).unwrap();

        let resolved = resolve_project_root(
            &deep_sub,
            &[parent_proj.clone(), child_proj.clone()],
        )
        .unwrap();
        assert_eq!(resolved, child_proj);

        let _ = fs::remove_dir_all(&base);
    }
}
