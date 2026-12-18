use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::{
    Context, CursorStyle, EventEmitter, FocusHandle, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ScrollHandle, SharedString, Window, div, point, prelude::*, px,
};

use crate::model::ProjectId;
use crate::services::file_link;
use crate::services::git::{self, GitChangeKind, GitFileChange};
use crate::ui::browser_view;
use crate::ui::theme::{Theme, rgb, rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileTreeMode {
    Files,
    GitChanges,
}

#[derive(Clone, Debug)]
pub enum FileTreeEvent {
    OpenFile(PathBuf),
    OpenDiff { repo_root: PathBuf, path: PathBuf },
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
    mode: FileTreeMode,
    expanded_dirs: HashSet<PathBuf>,
    dir_cache: HashMap<PathBuf, Vec<FileEntry>>,
    git_changes: Option<Vec<GitFileChange>>,
    show_hidden: bool,
    selected_path: Option<PathBuf>,
    copy_notice: Option<String>,
    focus_handle: Option<FocusHandle>,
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
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_inner(project_id, project_name, root_path, theme, Some(cx.focus_handle()))
    }

    fn new_inner(
        project_id: ProjectId,
        project_name: String,
        root_path: PathBuf,
        theme: Theme,
        focus_handle: Option<FocusHandle>,
    ) -> Self {
        let git_changes = git::git_status_changes(&root_path);
        let mut panel = Self {
            project_id,
            project_name,
            root_path: root_path.clone(),
            mode: FileTreeMode::Files,
            expanded_dirs: HashSet::new(),
            dir_cache: HashMap::new(),
            git_changes,
            show_hidden: false,
            selected_path: None,
            copy_notice: None,
            focus_handle,
            scroll_handle: ScrollHandle::new(),
            theme,
        };
        panel.expanded_dirs.insert(root_path.clone());
        panel.load_dir(&root_path);
        panel
    }

    fn focus_panel(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ref fh) = self.focus_handle {
            window.focus(fh, cx);
        }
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
        self.git_changes = git::git_status_changes(&root_path);
        if self.git_changes.is_none() {
            self.mode = FileTreeMode::Files;
        }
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
        self.git_changes = git::git_status_changes(&self.root_path);
        if self.git_changes.is_none() {
            self.mode = FileTreeMode::Files;
        }
        cx.notify();
    }

    fn set_mode(&mut self, mode: FileTreeMode, cx: &mut Context<Self>) {
        if mode == FileTreeMode::GitChanges {
            self.git_changes = git::git_status_changes(&self.root_path);
        }
        self.mode = mode;
        self.scroll_handle.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    fn copy_selected_file(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected_path.clone() else {
            return;
        };
        if !path.exists() {
            return;
        }
        browser_view::copy_file_to_clipboard(&path);
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let notice = format!("✓ 已复制文件: {}", name);
        self.copy_notice = Some(notice.clone());
        cx.notify();

        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2200))
                .await;
            let _ = this.update(cx, |panel, cx| {
                if panel.copy_notice.as_deref() == Some(notice.as_str()) {
                    panel.copy_notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        let is_copy = ks.key.eq_ignore_ascii_case("c")
            && !ks.modifiers.alt
            && !ks.modifiers.shift
            && ((ks.modifiers.platform && !ks.modifiers.control)
                || (ks.modifiers.control && !ks.modifiers.platform));
        if is_copy && self.selected_path.is_some() {
            self.copy_selected_file(cx);
            cx.stop_propagation();
        }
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
        let show_hidden = self.show_hidden;
        let selected = self.selected_path.clone();
        let mode = self.mode;
        let is_git_repo = self.git_changes.is_some();
        let change_count = self.git_changes.as_ref().map(|v| v.len()).unwrap_or(0);

        let mut rows = Vec::new();
        if mode == FileTreeMode::Files {
            self.collect_rows(&self.root_path, 0, &mut rows);
        }

        let row_elements: Vec<_> = if mode == FileTreeMode::Files {
            rows.into_iter()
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
                            cx.listener(move |panel, _, window, cx| {
                                cx.stop_propagation();
                                panel.focus_panel(window, cx);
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
                            cx.listener(move |panel, _, window, cx| {
                                cx.stop_propagation();
                                panel.focus_panel(window, cx);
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
                        .into_any_element()
                })
                .collect()
        } else {
            let changes = self.git_changes.clone().unwrap_or_default();
            let mut items: Vec<gpui::AnyElement> = Vec::new();
            let mut last_repo_label: Option<String> = None;

            for (idx, ch) in changes.into_iter().enumerate() {
                if let Some(ref label) = ch.repo_label {
                    if last_repo_label.as_deref() != Some(label.as_str()) {
                        let branch_tag = git::detect_git_branch(&ch.repo_root);
                        items.push(
                            div()
                                .mt(if items.is_empty() { px(2.0) } else { px(8.0) })
                                .mb(px(2.0))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .bg(self.theme.project_row_bg)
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
                                        .text_size(px(10.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(self.theme.text_secondary)
                                        .child(label.clone()),
                                )
                                .when_some(branch_tag, |el, br| {
                                    el.child(
                                        div()
                                            .flex_shrink_0()
                                            .px(px(4.0))
                                            .rounded(px(3.0))
                                            .bg(self.theme.git_branch_bg)
                                            .text_size(px(9.0))
                                            .text_color(self.theme.git_branch_fg)
                                            .child(format!("⎇ {}", br)),
                                    )
                                })
                                .into_any_element(),
                        );
                        last_repo_label = Some(label.clone());
                    }
                }

                let full_path = ch.full_path.clone();
                let path_right = full_path.clone();
                let repo_for_open = ch.repo_root.clone();
                let is_selected = selected.as_ref() == Some(&full_path);
                let (badge_fg, badge_bg) = match ch.kind {
                    GitChangeKind::Modified => (rgb(0xf59e0b), rgba(0xf59e0b, 0.16)),
                    GitChangeKind::Added | GitChangeKind::Untracked => {
                        (rgb(0x22c55e), rgba(0x22c55e, 0.16))
                    }
                    GitChangeKind::Deleted => (rgb(0xef4444), rgba(0xef4444, 0.16)),
                    GitChangeKind::Renamed => (rgb(0x60a5fa), rgba(0x60a5fa, 0.16)),
                    GitChangeKind::Conflicted => (rgb(0xc084fc), rgba(0xc084fc, 0.16)),
                };
                let (file_name, parent_dir) = match ch.rel_path.rsplit_once('/') {
                    Some((dir, name)) => (name.to_string(), Some(dir.to_string())),
                    None => (ch.rel_path.clone(), None),
                };

                items.push(
                    div()
                        .id(SharedString::from(format!("ft-git-row-{}", idx)))
                        .w_full()
                        .px(px(8.0))
                        .py(px(4.5))
                        .rounded(px(5.0))
                        .cursor(CursorStyle::PointingHand)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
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
                            cx.listener(move |panel, _, window, cx| {
                                cx.stop_propagation();
                                panel.focus_panel(window, cx);
                                panel.selected_path = Some(full_path.clone());
                                cx.emit(FileTreeEvent::OpenDiff {
                                    repo_root: repo_for_open.clone(),
                                    path: full_path.clone(),
                                });
                                cx.notify();
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |panel, _, window, cx| {
                                cx.stop_propagation();
                                panel.focus_panel(window, cx);
                                panel.selected_path = Some(path_right.clone());
                                cx.emit(FileTreeEvent::RevealInFinder(path_right.clone()));
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .w(px(16.0))
                                .h(px(16.0))
                                .rounded(px(3.5))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(badge_bg)
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(badge_fg)
                                .child(ch.kind.badge()),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(12.0))
                                        .text_color(self.theme.text_primary)
                                        .child(file_name),
                                )
                                .when_some(parent_dir, |el, dir| {
                                    el.child(
                                        div()
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .text_size(px(10.0))
                                            .text_color(self.theme.text_muted)
                                            .child(dir),
                                    )
                                }),
                        )
                        .into_any_element(),
                );
            }
            items
        };

        let root_display = self
            .root_path
            .to_string_lossy()
            .into_owned();
        let root_for_open = self.root_path.clone();

        let copy_notice = self.copy_notice.clone();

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
            .when_some(self.focus_handle.as_ref(), |el, fh| el.track_focus(fh))
            .on_key_down(cx.listener(Self::handle_key_down))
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
                                cx.listener(move |_, ev: &gpui::MouseDownEvent, _, cx| {
                                    if ev.modifiers.platform {
                                        cx.stop_propagation();
                                        cx.emit(FileTreeEvent::RevealInFinder(root_for_open.clone()));
                                    }
                                }),
                            )
                            .child(root_display),
                    )
                    .when(is_git_repo, |el| {
                        el.child(
                            div()
                                .mt(px(3.0))
                                .p(px(2.0))
                                .rounded(px(6.0))
                                .bg(self.theme.project_row_bg)
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .id("ft-tab-files")
                                        .flex_1()
                                        .py(px(3.0))
                                        .rounded(px(4.5))
                                        .cursor(CursorStyle::PointingHand)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(if mode == FileTreeMode::Files {
                                            self.theme.session_row_active
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_size(px(11.0))
                                        .font_weight(if mode == FileTreeMode::Files {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if mode == FileTreeMode::Files {
                                            self.theme.text_primary
                                        } else {
                                            self.theme.text_muted
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|panel, _, _, cx| {
                                                cx.stop_propagation();
                                                panel.set_mode(FileTreeMode::Files, cx);
                                            }),
                                        )
                                        .child("全部文件"),
                                )
                                .child(
                                    div()
                                        .id("ft-tab-git")
                                        .flex_1()
                                        .py(px(3.0))
                                        .rounded(px(4.5))
                                        .cursor(CursorStyle::PointingHand)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(4.0))
                                        .bg(if mode == FileTreeMode::GitChanges {
                                            self.theme.session_row_active
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_size(px(11.0))
                                        .font_weight(if mode == FileTreeMode::GitChanges {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if mode == FileTreeMode::GitChanges {
                                            self.theme.accent
                                        } else if change_count > 0 {
                                            self.theme.text_primary
                                        } else {
                                            self.theme.text_muted
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|panel, _, _, cx| {
                                                cx.stop_propagation();
                                                panel.set_mode(FileTreeMode::GitChanges, cx);
                                            }),
                                        )
                                        .child(if change_count > 0 {
                                            format!("Git 变更 ({})", change_count)
                                        } else {
                                            "Git 变更".to_string()
                                        }),
                                ),
                        )
                    }),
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
                                .child(if mode == FileTreeMode::GitChanges {
                                    "工作区干净，暂无未提交改动"
                                } else {
                                    "目录为空或无法读取"
                                }),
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
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .text_size(px(10.0))
                    .text_color(if copy_notice.is_some() {
                        rgb(0x22c55e)
                    } else {
                        self.theme.text_muted
                    })
                    .child(if let Some(notice) = copy_notice {
                        notice
                    } else if mode == FileTreeMode::GitChanges {
                        "左键 Diff · ⌘C/⌃C 复制文件 · 右键 Finder".to_string()
                    } else {
                        "左键预览 · ⌘C/⌃C 复制文件 · 右键 Finder".to_string()
                    }),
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
        let mut panel = FileTreePanel::new_inner(
            uuid::Uuid::new_v4(),
            "One".into(),
            root.clone(),
            Theme::default(),
            None,
        );
        assert!(panel.reveal_path(&target));
        assert!(panel.expanded_dirs.contains(&root.join("src")));
        assert!(panel.expanded_dirs.contains(&root.join("src/ui")));
        assert_eq!(panel.selected_path, Some(target));
    }
}
