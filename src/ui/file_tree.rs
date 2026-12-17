use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use gpui::{
    Context, CursorStyle, EventEmitter, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ScrollHandle, SharedString, Window, div, point, prelude::*, px,
};

use crate::model::ProjectId;
use crate::services::file_link;
use crate::ui::theme::Theme;

#[derive(Clone, Debug)]
pub enum FileTreeEvent {
    OpenFile(PathBuf),
    RevealInFinder(PathBuf),
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

#[derive(Clone, Debug)]
struct TreeRow {
    depth: usize,
    entry: FileEntry,
    expanded: bool,
}

/// Fast, lazy-loaded project file tree drawer.
/// Clicking a previewable file opens it in One's right-side preview pane;
/// right-clicking any file or folder opens/reveals it in Finder.
pub struct FileTreePanel {
    pub project_id: ProjectId,
    pub project_name: String,
    pub root_path: PathBuf,
    expanded_dirs: HashSet<PathBuf>,
    dir_cache: HashMap<PathBuf, Vec<FileEntry>>,
    show_hidden: bool,
    selected_path: Option<PathBuf>,
    scroll_handle: ScrollHandle,
    theme: Theme,
}

impl EventEmitter<FileTreeEvent> for FileTreePanel {}

impl FileTreePanel {
    pub fn new(
        project_id: ProjectId,
        project_name: String,
        root_path: PathBuf,
        theme: Theme,
    ) -> Self {
        let mut panel = Self {
            project_id,
            project_name,
            root_path: root_path.clone(),
            expanded_dirs: HashSet::new(),
            dir_cache: HashMap::new(),
            show_hidden: false,
            selected_path: None,
            scroll_handle: ScrollHandle::new(),
            theme,
        };
        panel.expanded_dirs.insert(root_path.clone());
        panel.load_dir(&root_path);
        panel
    }

    pub fn switch_project(&mut self, project_id: ProjectId, project_name: String, root_path: PathBuf) {
        if self.project_id == project_id && self.root_path == root_path {
            return;
        }
        self.project_id = project_id;
        self.project_name = project_name;
        self.root_path = root_path.clone();
        self.expanded_dirs.clear();
        self.dir_cache.clear();
        self.selected_path = None;
        self.expanded_dirs.insert(root_path.clone());
        self.load_dir(&root_path);
    }

    /// Expand all ancestor directories of `target` (if it lies within `root_path`),
    /// highlight the file, and scroll it into view.
    pub fn reveal_path(&mut self, target: &Path) -> bool {
        let root_canon = self
            .root_path
            .canonicalize()
            .unwrap_or_else(|_| self.root_path.clone());
        let target_canon = target
            .canonicalize()
            .unwrap_or_else(|_| target.to_path_buf());
        let Ok(rel) = target_canon.strip_prefix(&root_canon) else {
            return false;
        };

        // If any path component is hidden or in noisy-dir list, enable `show_hidden` so it is visible
        let needs_hidden = rel.components().any(|c| {
            let s = c.as_os_str().to_string_lossy();
            s.starts_with('.') || is_noisy_dir(&s)
        });
        if needs_hidden && !self.show_hidden {
            self.show_hidden = true;
            self.dir_cache.clear();
        }

        // Ensure root is loaded and expanded
        let root_path = self.root_path.clone();
        self.expanded_dirs.insert(root_path.clone());
        if !self.dir_cache.contains_key(&root_path) {
            self.load_dir(&root_path);
        }

        let mut cur = self.root_path.clone();
        let components: Vec<_> = rel.components().collect();
        for (idx, comp) in components.iter().enumerate() {
            let is_last = idx + 1 == components.len();
            let comp_name = comp.as_os_str().to_string_lossy();
            let matched = self
                .dir_cache
                .get(&cur)
                .and_then(|list| {
                    list.iter()
                        .find(|e| {
                            e.name == comp_name
                                || e.name.eq_ignore_ascii_case(&comp_name)
                        })
                        .map(|e| e.path.clone())
                })
                .unwrap_or_else(|| cur.join(comp.as_os_str()));

            if !is_last {
                self.expanded_dirs.insert(matched.clone());
                if !self.dir_cache.contains_key(&matched) {
                    self.load_dir(&matched);
                }
                cur = matched;
            } else {
                self.selected_path = Some(matched);
            }
        }

        // Scroll to keep the revealed file comfortably in view
        let mut rows = Vec::new();
        self.collect_rows(&self.root_path, 0, &mut rows);
        if let Some(target_idx) = rows
            .iter()
            .position(|r| self.selected_path.as_ref() == Some(&r.entry.path))
        {
            let target_y = (target_idx as f32 * 23.0 - 120.0).max(0.0);
            self.scroll_handle
                .set_offset(point(px(0.0), px(-target_y)));
        }
        true
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.dir_cache.clear();
        let dirs_to_load: Vec<PathBuf> = self.expanded_dirs.iter().cloned().collect();
        for d in dirs_to_load {
            self.load_dir(&d);
        }
        cx.notify();
    }

    fn toggle_show_hidden(&mut self, cx: &mut Context<Self>) {
        self.show_hidden = !self.show_hidden;
        self.refresh(cx);
    }

    fn toggle_dir(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if !self.expanded_dirs.remove(&dir) {
            self.expanded_dirs.insert(dir.clone());
            if !self.dir_cache.contains_key(&dir) {
                self.load_dir(&dir);
            }
        }
        cx.notify();
    }

    fn load_dir(&mut self, dir: &Path) {
        let entries = read_dir_entries(dir, self.show_hidden);
        self.dir_cache.insert(dir.to_path_buf(), entries);
    }

    fn collect_rows(&self, dir: &Path, depth: usize, out: &mut Vec<TreeRow>) {
        if depth > 12 || out.len() > 1500 {
            return;
        }
        let Some(entries) = self.dir_cache.get(dir) else {
            return;
        };
        for entry in entries {
            let expanded = entry.is_dir && self.expanded_dirs.contains(&entry.path);
            out.push(TreeRow {
                depth,
                entry: entry.clone(),
                expanded,
            });
            if expanded {
                self.collect_rows(&entry.path, depth + 1, out);
            }
        }
    }
}

fn is_noisy_dir(name: &str) -> bool {
    matches!(
        name,
        ".git"
            | "node_modules"
            | "target"
            | "build"
            | ".gradle"
            | ".idea"
            | ".DS_Store"
            | "__pycache__"
            | ".next"
            | ".nuxt"
            | "Pods"
    )
}

pub(crate) fn read_dir_entries(dir: &Path, show_hidden: bool) -> Vec<FileEntry> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut entries: Vec<FileEntry> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.is_empty() {
                return None;
            }
            if !show_hidden && (name.starts_with('.') || is_noisy_dir(&name)) {
                return None;
            }
            let path = e.path();
            let is_dir = e.file_type().map(|ft| ft.is_dir()).unwrap_or(false);
            Some(FileEntry { path, name, is_dir })
        })
        .collect();

    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    entries
}

fn file_icon_tag(entry: &FileEntry) -> &'static str {
    if entry.is_dir {
        return "📁";
    }
    if file_link::is_image_path(&entry.path) {
        return "🖼";
    }
    let ext = entry
        .path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "md" | "txt" => "📝",
        "json" | "toml" | "yaml" | "yml" | "xml" => "⚙",
        "rs" | "kt" | "kts" | "java" | "swift" | "ts" | "tsx" | "js" | "jsx" | "py" | "go"
        | "sh" => "📄",
        _ => "·",
    }
}

impl Render for FileTreePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rows = Vec::new();
        self.collect_rows(&self.root_path, 0, &mut rows);

        let show_hidden = self.show_hidden;
        let selected = self.selected_path.clone();

        let row_elements: Vec<_> = rows
            .into_iter()
            .enumerate()
            .map(|(idx, row)| {
                let path = row.entry.path.clone();
                let path_right = path.clone();
                let is_dir = row.entry.is_dir;
                let is_selected = selected.as_ref() == Some(&path);
                let indent = px(8.0 + (row.depth as f32) * 14.0);
                let icon = file_icon_tag(&row.entry);
                let name = row.entry.name.clone();
                let expanded = row.expanded;

                div()
                    .id(SharedString::from(format!("ft-row-{}", idx)))
                    .w_full()
                    .pl(indent)
                    .pr(px(8.0))
                    .py(px(3.5))
                    .rounded(px(4.0))
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .bg(if is_selected {
                        self.theme.session_row_active
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| {
                        if is_selected {
                            s
                        } else {
                            s.bg(self.theme.session_row_hover)
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |panel, _, _, cx| {
                            cx.stop_propagation();
                            panel.selected_path = Some(path.clone());
                            if is_dir {
                                panel.toggle_dir(path.clone(), cx);
                            } else {
                                cx.emit(FileTreeEvent::OpenFile(path.clone()));
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |panel, _, _, cx| {
                            cx.stop_propagation();
                            panel.selected_path = Some(path_right.clone());
                            cx.emit(FileTreeEvent::RevealInFinder(path_right.clone()));
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(px(10.0))
                            .flex_shrink_0()
                            .text_size(px(9.5))
                            .text_color(self.theme.text_muted)
                            .child(if is_dir {
                                if expanded { "▾" } else { "▸" }
                            } else {
                                ""
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(11.0))
                            .text_color(self.theme.text_muted)
                            .child(icon),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(12.0))
                            .text_color(if is_dir {
                                self.theme.text_primary
                            } else {
                                self.theme.text_secondary
                            })
                            .child(name),
                    )
            })
            .collect();

        let root_display = self
            .root_path
            .to_string_lossy()
            .into_owned();
        let root_for_open = self.root_path.clone();

        div()
            .id("file-tree-panel")
            .size_full()
            .rounded(px(6.0))
            .overflow_hidden()
            .bg(self.theme.sidebar_bg)
            .border_1()
            .border_color(self.theme.border)
            .flex()
            .flex_col()
            .child(
                // Header: project name + refresh + hidden toggle + close
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(self.theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.theme.text_primary)
                                    .child(format!("文件 · {}", self.project_name)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id("ft-toggle-hidden")
                                            .px(px(5.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .cursor(CursorStyle::PointingHand)
                                            .bg(if show_hidden {
                                                self.theme.accent_soft
                                            } else {
                                                self.theme.project_row_bg
                                            })
                                            .text_size(px(10.0))
                                            .text_color(if show_hidden {
                                                self.theme.accent
                                            } else {
                                                self.theme.text_muted
                                            })
                                            .hover(|s| s.bg(self.theme.project_row_hover))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|panel, _, _, cx| {
                                                    cx.stop_propagation();
                                                    panel.toggle_show_hidden(cx);
                                                }),
                                            )
                                            .child("隐藏文件"),
                                    )
                                    .child(
                                        div()
                                            .id("ft-refresh")
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor(CursorStyle::PointingHand)
                                            .text_size(px(12.0))
                                            .text_color(self.theme.text_muted)
                                            .hover(|s| {
                                                s.bg(self.theme.project_row_hover)
                                                    .text_color(self.theme.text_primary)
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|panel, _, _, cx| {
                                                    cx.stop_propagation();
                                                    panel.refresh(cx);
                                                }),
                                            )
                                            .child("↻"),
                                    )
                                    .child(
                                        div()
                                            .id("ft-close")
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor(CursorStyle::PointingHand)
                                            .text_size(px(13.0))
                                            .text_color(self.theme.text_muted)
                                            .hover(|s| {
                                                s.bg(self.theme.project_row_hover)
                                                    .text_color(self.theme.text_primary)
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|_, _, _, cx| {
                                                    cx.stop_propagation();
                                                    cx.emit(FileTreeEvent::Close);
                                                }),
                                            )
                                            .child("×"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("ft-root-path")
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .cursor(CursorStyle::PointingHand)
                            .text_size(px(10.0))
                            .text_color(self.theme.text_muted)
                            .hover(|s| s.text_color(self.theme.accent))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cx.stop_propagation();
                                    cx.emit(FileTreeEvent::RevealInFinder(root_for_open.clone()));
                                }),
                            )
                            .child(root_display),
                    ),
            )
            .child(
                div()
                    .id("ft-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll_handle)
                    .px(px(4.0))
                    .py(px(6.0))
                    .when(row_elements.is_empty(), |el| {
                        el.child(
                            div()
                                .px(px(10.0))
                                .py(px(16.0))
                                .text_size(px(11.5))
                                .text_color(self.theme.text_muted)
                                .child("目录为空或无法读取"),
                        )
                    })
                    .children(row_elements),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(5.0))
                    .border_t_1()
                    .border_color(self.theme.border)
                    .text_size(px(10.0))
                    .text_color(self.theme.text_muted)
                    .child("左键预览文件 · 右键在 Finder 打开"),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_current_project_dirs_before_files_and_hides_noisy() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let hidden_off = read_dir_entries(&root, false);
        assert!(hidden_off.iter().any(|e| e.name == "src" && e.is_dir));
        assert!(hidden_off.iter().any(|e| e.name == "Cargo.toml" && !e.is_dir));
        assert!(!hidden_off.iter().any(|e| e.name == ".git"));
        assert!(!hidden_off.iter().any(|e| e.name == "target"));

        // Folders appear strictly before files
        let first_file_idx = hidden_off.iter().position(|e| !e.is_dir).unwrap();
        assert!(hidden_off[..first_file_idx].iter().all(|e| e.is_dir));

        let hidden_on = read_dir_entries(&root, true);
        assert!(hidden_on.iter().any(|e| e.name == ".git"));
    }

    #[test]
    fn reveal_path_expands_ancestors_and_selects_nested_file() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let target = root.join("src/ui/file_tree.rs");
        let mut panel = FileTreePanel::new(
            uuid::Uuid::new_v4(),
            "One".into(),
            root.clone(),
            Theme::default(),
        );
        assert!(panel.reveal_path(&target));
        assert!(panel.expanded_dirs.contains(&root.join("src")));
        assert!(panel.expanded_dirs.contains(&root.join("src/ui")));
        assert_eq!(panel.selected_path, Some(target));
    }
}
