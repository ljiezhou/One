use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    App, ClipboardItem, Context, CursorStyle, FocusHandle, Focusable, Font, FontStyle, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ScrollStrategy, SharedString, UniformListScrollHandle, Window, div, img,
    prelude::*, px, uniform_list,
};
use unicode_width::UnicodeWidthChar;

use crate::model::TerminalId;
use crate::services::{file_link, git};
use crate::ui::browser_view;
use crate::ui::theme::{Theme, rgb, rgba};

const MAX_PREVIEW_BYTES: u64 = 2 * 1024 * 1024; // 2 MB text preview cap
const GUTTER_WIDTH: f32 = 48.0; // 2px border + 46px line-number gutter

#[derive(Clone)]
enum PreviewContent {
    Text {
        lines: Arc<Vec<String>>,
        is_markdown: bool,
        is_diff: bool,
    },
    Image(PathBuf),
    Binary {
        size_bytes: u64,
    },
    Error(String),
}

/// Ordered text position `(line_index, utf8_byte_offset)`.
type TextPos = (usize, usize);

pub struct FilePreviewView {
    pub id: TerminalId,
    pub path: PathBuf,
    line_start: Option<usize>,
    line_end: Option<usize>,
    diff_mode: bool,
    git_repo_root: Option<PathBuf>,
    content: PreviewContent,
    scroll_handle: UniformListScrollHandle,
    focus_handle: FocusHandle,
    selection_anchor: Option<TextPos>,
    selection_end: Option<TextPos>,
    dragging: bool,
    text_origin_x: f32,
    cell_width: f32,
    theme: Theme,
    font_family: SharedString,
    font_size: f32,
}

impl Focusable for FilePreviewView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl FilePreviewView {
    pub fn new(
        id: TerminalId,
        path: PathBuf,
        line_start: Option<usize>,
        line_end: Option<usize>,
        font_family: String,
        font_size: f32,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let git_repo_root = git::find_git_root(&path);
        let content = load_preview_content(&path);
        let scroll_handle = UniformListScrollHandle::new();
        let mut view = Self {
            id,
            path,
            line_start,
            line_end,
            diff_mode: false,
            git_repo_root,
            content,
            scroll_handle,
            focus_handle: cx.focus_handle(),
            selection_anchor: None,
            selection_end: None,
            dragging: false,
            text_origin_x: 0.0,
            cell_width: (font_size * 0.6).max(6.0),
            theme,
            font_family: SharedString::from(font_family),
            font_size,
        };
        view.scroll_to_highlight();
        view
    }

    pub fn set_font_size(&mut self, font_size: f32, cx: &mut Context<Self>) {
        self.font_size = font_size.clamp(9.0, 28.0);
        cx.notify();
    }

    pub fn reload_and_jump(
        &mut self,
        line_start: Option<usize>,
        line_end: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.content = if self.diff_mode {
            load_diff_content(self.git_repo_root.as_deref(), &self.path)
        } else {
            load_preview_content(&self.path)
        };
        self.selection_anchor = None;
        self.selection_end = None;
        self.dragging = false;
        if line_start.is_some() {
            self.line_start = line_start;
            self.line_end = line_end.or(line_start);
        }
        self.scroll_to_highlight();
        cx.notify();
    }

    pub fn set_diff_mode(
        &mut self,
        diff_mode: bool,
        repo_root: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        if let Some(root) = repo_root {
            self.git_repo_root = Some(root);
        } else if self.git_repo_root.is_none() {
            self.git_repo_root = git::find_git_root(&self.path);
        }
        self.diff_mode = diff_mode;
        self.selection_anchor = None;
        self.selection_end = None;
        self.dragging = false;
        self.content = if self.diff_mode {
            load_diff_content(self.git_repo_root.as_deref(), &self.path)
        } else {
            load_preview_content(&self.path)
        };
        if self.diff_mode {
            self.scroll_handle.scroll_to_item(0, ScrollStrategy::Top);
        } else {
            self.scroll_to_highlight();
        }
        cx.notify();
    }

    fn scroll_to_highlight(&mut self) {
        if let PreviewContent::Text { lines, .. } = &self.content {
            if let Some(start) = self.line_start {
                if !lines.is_empty() {
                    let target_idx = start.saturating_sub(1).min(lines.len().saturating_sub(1));
                    self.scroll_handle
                        .scroll_to_item(target_idx, ScrollStrategy::Center);
                }
            }
        }
    }

    fn normalized_selection(&self) -> Option<(TextPos, TextPos)> {
        let (a, b) = (self.selection_anchor?, self.selection_end?);
        if a == b {
            return None;
        }
        if a <= b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    fn selected_text(&self) -> Option<String> {
        let PreviewContent::Text { lines, .. } = &self.content else {
            return None;
        };
        let ((s_line, s_byte), (e_line, e_byte)) = self.normalized_selection()?;
        extract_selected_text(lines, (s_line, s_byte), (e_line, e_byte))
    }

    fn full_text(&self) -> Option<String> {
        let PreviewContent::Text { lines, .. } = &self.content else {
            return None;
        };
        Some(lines.join("\n"))
    }

    fn select_all(&mut self, cx: &mut Context<Self>) {
        if let PreviewContent::Text { lines, .. } = &self.content {
            if let Some(last) = lines.last() {
                self.selection_anchor = Some((0, 0));
                self.selection_end = Some((lines.len() - 1, last.len()));
                cx.notify();
            }
        }
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ks = &event.keystroke;
        if ks.key == "escape" && self.selection_anchor.is_some() {
            self.selection_anchor = None;
            self.selection_end = None;
            self.dragging = false;
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.shift {
            match ks.key.as_str() {
                "c" => {
                    if let Some(sel) = self.selected_text().or_else(|| self.full_text()) {
                        cx.write_to_clipboard(ClipboardItem::new_string(sel));
                    }
                    cx.stop_propagation();
                }
                "a" => {
                    self.select_all(cx);
                    cx.stop_propagation();
                }
                _ => {}
            }
        }
    }
}

fn extract_selected_text(lines: &[String], start: TextPos, end: TextPos) -> Option<String> {
    if lines.is_empty() || start == end {
        return None;
    }
    let (s_line, s_byte) = start;
    let (e_line, e_byte) = end;
    if s_line >= lines.len() || e_line >= lines.len() {
        return None;
    }
    if s_line == e_line {
        let line = &lines[s_line];
        let a = clamp_char_boundary(line, s_byte);
        let b = clamp_char_boundary(line, e_byte);
        return Some(line[a..b].to_string());
    }
    let mut out = String::new();
    let first = &lines[s_line];
    out.push_str(&first[clamp_char_boundary(first, s_byte)..]);
    for line in &lines[(s_line + 1)..e_line] {
        out.push('\n');
        out.push_str(line);
    }
    out.push('\n');
    let last = &lines[e_line];
    out.push_str(&last[..clamp_char_boundary(last, e_byte)]);
    Some(out)
}

fn clamp_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn x_to_byte_offset(line: &str, rel_x: f32, cell_width: f32) -> usize {
    let cw = cell_width.max(4.0);
    let mut acc_x = 0.0f32;
    for (byte_idx, ch) in line.char_indices() {
        let w = ch.width().unwrap_or(1).max(1) as f32 * cw;
        if rel_x < acc_x + w * 0.5 {
            return byte_idx;
        }
        acc_x += w;
    }
    line.len()
}

fn word_range_at(line: &str, byte_idx: usize) -> (usize, usize) {
    if line.is_empty() {
        return (0, 0);
    }
    let idx = clamp_char_boundary(line, byte_idx);
    let is_token_char = |c: char| !c.is_whitespace() && !matches!(c, ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '"' | '\'' | '`');
    let mut start = idx;
    while start > 0 {
        let prev = line[..start].chars().next_back().unwrap();
        if !is_token_char(prev) {
            break;
        }
        start -= prev.len_utf8();
    }
    let mut end = idx;
    while end < line.len() {
        let next = line[end..].chars().next().unwrap();
        if !is_token_char(next) {
            break;
        }
        end += next.len_utf8();
    }
    if start == end && idx < line.len() {
        let next = line[idx..].chars().next().unwrap();
        return (idx, idx + next.len_utf8());
    }
    (start, end)
}

fn load_preview_content(path: &Path) -> PreviewContent {
    if !path.exists() {
        return PreviewContent::Error(format!("文件不存在: {}", path.display()));
    }
    if file_link::is_image_path(path) {
        return PreviewContent::Image(path.to_path_buf());
    }
    let meta = match fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return PreviewContent::Error(format!("无法读取文件信息: {}", e)),
    };
    if meta.len() > MAX_PREVIEW_BYTES {
        return PreviewContent::Binary {
            size_bytes: meta.len(),
        };
    }

    let bytes = match fs::read(path) {
        Ok(b) => b,
        Err(e) => return PreviewContent::Error(format!("读取失败: {}", e)),
    };

    // Quick binary check (NUL byte in first 8KB)
    let sample_len = bytes.len().min(8192);
    if bytes[..sample_len].contains(&0) {
        return PreviewContent::Binary {
            size_bytes: bytes.len() as u64,
        };
    }

    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<String> = text.lines().map(|l| l.replace('\t', "    ")).collect();
    let is_markdown = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "md" | "markdown"));

    PreviewContent::Text {
        lines: Arc::new(lines),
        is_markdown,
        is_diff: false,
    }
}

fn load_diff_content(repo_root: Option<&Path>, path: &Path) -> PreviewContent {
    let Some(root) = repo_root
        .map(Path::to_path_buf)
        .or_else(|| git::find_git_root(path))
    else {
        return PreviewContent::Error("当前文件不在 Git 仓库中".to_string());
    };
    match git::git_file_diff(&root, path) {
        Ok(diff_text) => {
            let lines: Vec<String> = diff_text
                .lines()
                .map(|l| l.replace('\t', "    "))
                .collect();
            PreviewContent::Text {
                lines: Arc::new(lines),
                is_markdown: false,
                is_diff: true,
            }
        }
        Err(err) => PreviewContent::Error(err),
    }
}

fn short_path_label(path: &Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if let Ok(stripped) = path.strip_prefix(&home) {
            return format!("~/{}", stripped.to_string_lossy());
        }
    }
    path.to_string_lossy().to_string()
}

fn format_bytes(size: u64) -> String {
    if size >= 1024 * 1024 {
        format!("{:.2} MB", size as f64 / (1024.0 * 1024.0))
    } else if size >= 1024 {
        format!("{:.1} KB", size as f64 / 1024.0)
    } else {
        format!("{} B", size)
    }
}

impl Render for FilePreviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let short_path = short_path_label(&self.path);
        let full_path_str = self.path.to_string_lossy().to_string();
        let path_for_finder = self.path.clone();
        let path_for_external = full_path_str.clone();
        let path_for_copy = full_path_str;

        let font_size = (self.font_size - 0.5).max(10.0);
        // Measure monospace cell width for accurate horizontal click-to-character selection
        let measure_font = Font {
            family: self.font_family.clone(),
            features: Default::default(),
            fallbacks: None,
            weight: FontWeight::NORMAL,
            style: FontStyle::Normal,
        };
        let font_id = window.text_system().resolve_font(&measure_font);
        self.cell_width = window
            .text_system()
            .advance(font_id, px(font_size), 'M')
            .map(|s| f32::from(s.width))
            .unwrap_or(font_size * 0.6)
            .max(4.0);

        let line_badge = match (self.line_start, self.line_end) {
            (Some(s), Some(e)) if e > s => Some(format!("L{}-{}", s, e)),
            (Some(s), _) => Some(format!("L{}", s)),
            _ => None,
        };

        let is_text = matches!(self.content, PreviewContent::Text { .. });
        let has_selection = self.normalized_selection().is_some();
        let can_toggle_diff = self.git_repo_root.is_some();
        let diff_mode = self.diff_mode;
        let line_count_label = match &self.content {
            PreviewContent::Text { lines, is_diff, .. } => Some(if *is_diff {
                format!("Diff · {} 行", lines.len())
            } else {
                format!("{} 行", lines.len())
            }),
            _ => None,
        };

        let body = match &self.content {
            PreviewContent::Text {
                lines,
                is_markdown,
                is_diff,
            } => {
                let lines = lines.clone();
                let is_markdown = *is_markdown;
                let is_diff = *is_diff;
                let count = lines.len();
                let highlight_start = self.line_start;
                let highlight_end = self.line_end.or(self.line_start);
                let sel_range = self.normalized_selection();
                let theme = self.theme.clone();
                let font_family = self.font_family.clone();
                let line_h = (font_size * 1.55).round();
                let highlight_bg = rgba(0x5b82f6, 0.18);
                let diff_add_bg = rgba(0x22c55e, 0.14);
                let diff_del_bg = rgba(0xef4444, 0.14);
                let diff_hunk_bg = rgba(0x60a5fa, 0.14);
                let diff_add_fg = rgb(0x86efac);
                let diff_del_fg = rgb(0xfca5a5);
                let diff_hunk_fg = rgb(0x93c5fd);
                let diff_add_border = rgb(0x22c55e);
                let diff_del_border = rgb(0xef4444);
                let selection_bg = theme.term_selection_bg;
                let heading_color = rgb(0x7aa2f7);
                let section_color = rgb(0xbb9af7);
                let comment_color = rgb(0x6b7794);
                let bullet_color = rgb(0x73daca);
                let entity = cx.entity().clone();
                let entity_for_bounds = entity.clone();

                let bounds_probe = gpui::canvas(
                    |_, _, _| (),
                    move |bounds, _, _, cx| {
                        let origin_x = f32::from(bounds.origin.x) + GUTTER_WIDTH;
                        entity_for_bounds.update(cx, |v, _| {
                            v.text_origin_x = origin_x;
                        });
                    },
                )
                .absolute()
                .size_full();

                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .bg(self.theme.term_bg)
                    .cursor(CursorStyle::IBeam)
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|view, _: &MouseUpEvent, _, _| {
                            view.dragging = false;
                        }),
                    )
                    .child(bounds_probe)
                    .child(
                        uniform_list(
                            SharedString::from(format!("preview-list-{}", self.id)),
                            count,
                            move |range, _window, _cx| {
                                range
                                    .map(|idx| {
                                        let line_no = idx + 1;
                                        let text = lines
                                            .get(idx)
                                            .cloned()
                                            .unwrap_or_default();
                                        let is_highlighted = !is_diff
                                            && match (highlight_start, highlight_end) {
                                                (Some(s), Some(e)) => line_no >= s && line_no <= e,
                                                _ => false,
                                            };
                                        let trimmed = text.trim_start();
                                        let (row_bg, row_border, line_color, weight) = if is_diff {
                                            if text.starts_with("+++")
                                                || text.starts_with("---")
                                                || text.starts_with("diff --git")
                                                || text.starts_with("index ")
                                            {
                                                (
                                                    theme.term_bg,
                                                    theme.term_bg,
                                                    section_color,
                                                    FontWeight::SEMIBOLD,
                                                )
                                            } else if text.starts_with("@@") {
                                                (
                                                    diff_hunk_bg,
                                                    diff_hunk_fg,
                                                    diff_hunk_fg,
                                                    FontWeight::SEMIBOLD,
                                                )
                                            } else if text.starts_with('+') {
                                                (
                                                    diff_add_bg,
                                                    diff_add_border,
                                                    diff_add_fg,
                                                    FontWeight::NORMAL,
                                                )
                                            } else if text.starts_with('-') {
                                                (
                                                    diff_del_bg,
                                                    diff_del_border,
                                                    diff_del_fg,
                                                    FontWeight::NORMAL,
                                                )
                                            } else {
                                                (
                                                    theme.term_bg,
                                                    theme.term_bg,
                                                    theme.term_fg,
                                                    FontWeight::NORMAL,
                                                )
                                            }
                                        } else {
                                            let (lc, w) = if is_markdown
                                                && trimmed.starts_with('#')
                                            {
                                                (heading_color, FontWeight::BOLD)
                                            } else if trimmed.starts_with('[')
                                                && trimmed.ends_with(']')
                                            {
                                                (section_color, FontWeight::SEMIBOLD)
                                            } else if trimmed.starts_with("//")
                                                || (!is_markdown && trimmed.starts_with('#'))
                                            {
                                                (comment_color, FontWeight::NORMAL)
                                            } else if is_markdown
                                                && (trimmed.starts_with("- ")
                                                    || trimmed.starts_with("* "))
                                            {
                                                (bullet_color, FontWeight::NORMAL)
                                            } else {
                                                (theme.term_fg, FontWeight::NORMAL)
                                            };
                                            (
                                                if is_highlighted {
                                                    highlight_bg
                                                } else {
                                                    theme.term_bg
                                                },
                                                if is_highlighted {
                                                    theme.accent
                                                } else {
                                                    theme.term_bg
                                                },
                                                lc,
                                                w,
                                            )
                                        };

                                        // Compute byte range of selection intersecting this line
                                        let line_sel: Option<(usize, usize)> =
                                            sel_range.and_then(|((sl, sb), (el, eb))| {
                                                if idx < sl || idx > el {
                                                    None
                                                } else {
                                                    let a = if idx == sl {
                                                        clamp_char_boundary(&text, sb)
                                                    } else {
                                                        0
                                                    };
                                                    let b = if idx == el {
                                                        clamp_char_boundary(&text, eb)
                                                    } else {
                                                        text.len()
                                                    };
                                                    if a < b { Some((a, b)) } else { None }
                                                }
                                            });

                                        let text_for_down = text.clone();
                                        let text_for_move = text.clone();
                                        let ent_gutter = entity.clone();
                                        let ent_down = entity.clone();
                                        let ent_move = entity.clone();
                                        let line_len = text.len();

                                        let text_el = if let Some((sa, sb)) = line_sel {
                                            let before = text[..sa].to_string();
                                            let mid = text[sa..sb].to_string();
                                            let after = text[sb..].to_string();
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .pr(px(14.0))
                                                .whitespace_nowrap()
                                                .flex()
                                                .items_center()
                                                .font_weight(weight)
                                                .text_color(line_color)
                                                .when(!before.is_empty(), |el| el.child(before))
                                                .child(
                                                    div()
                                                        .bg(selection_bg)
                                                        .rounded(px(2.0))
                                                        .child(mid),
                                                )
                                                .when(!after.is_empty(), |el| el.child(after))
                                        } else {
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .pr(px(14.0))
                                                .whitespace_nowrap()
                                                .font_weight(weight)
                                                .text_color(line_color)
                                                .child(if text.is_empty() {
                                                    " ".to_string()
                                                } else {
                                                    text
                                                })
                                        };

                                        div()
                                            .h(px(line_h))
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .bg(row_bg)
                                            .border_l_2()
                                            .border_color(row_border)
                                            .font_family(font_family.clone())
                                            .text_size(px(font_size))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                move |ev: &MouseDownEvent, window, cx| {
                                                    ent_down.update(cx, |view, cx| {
                                                        window.focus(&view.focus_handle, cx);
                                                        let rel_x = (f32::from(ev.position.x)
                                                            - view.text_origin_x)
                                                            .max(0.0);
                                                        let offset = x_to_byte_offset(
                                                            &text_for_down,
                                                            rel_x,
                                                            view.cell_width,
                                                        );
                                                        match ev.click_count {
                                                            2 => {
                                                                let (ws, we) = word_range_at(
                                                                    &text_for_down,
                                                                    offset,
                                                                );
                                                                view.selection_anchor =
                                                                    Some((idx, ws));
                                                                view.selection_end =
                                                                    Some((idx, we));
                                                                view.dragging = false;
                                                            }
                                                            3 => {
                                                                view.selection_anchor =
                                                                    Some((idx, 0));
                                                                view.selection_end =
                                                                    Some((idx, text_for_down.len()));
                                                                view.dragging = false;
                                                            }
                                                            _ => {
                                                                view.selection_anchor =
                                                                    Some((idx, offset));
                                                                view.selection_end =
                                                                    Some((idx, offset));
                                                                view.dragging = true;
                                                            }
                                                        }
                                                        cx.notify();
                                                    });
                                                },
                                            )
                                            .on_mouse_move(move |ev: &MouseMoveEvent, _, cx| {
                                                ent_move.update(cx, |view, cx| {
                                                    if !view.dragging {
                                                        return;
                                                    }
                                                    if ev.pressed_button != Some(MouseButton::Left)
                                                    {
                                                        view.dragging = false;
                                                        return;
                                                    }
                                                    let rel_x = (f32::from(ev.position.x)
                                                        - view.text_origin_x)
                                                        .max(0.0);
                                                    let offset = x_to_byte_offset(
                                                        &text_for_move,
                                                        rel_x,
                                                        view.cell_width,
                                                    );
                                                    if view.selection_end != Some((idx, offset)) {
                                                        view.selection_end = Some((idx, offset));
                                                        cx.notify();
                                                    }
                                                });
                                            })
                                            .child(
                                                div()
                                                    .w(px(46.0))
                                                    .pr(px(10.0))
                                                    .flex_shrink_0()
                                                    .cursor(CursorStyle::PointingHand)
                                                    .text_right()
                                                    .text_color(if is_highlighted {
                                                        theme.accent
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        move |_, window, cx| {
                                                            cx.stop_propagation();
                                                            ent_gutter.update(cx, |view, cx| {
                                                                window.focus(
                                                                    &view.focus_handle,
                                                                    cx,
                                                                );
                                                                view.selection_anchor =
                                                                    Some((idx, 0));
                                                                view.selection_end =
                                                                    Some((idx, line_len));
                                                                view.dragging = false;
                                                                cx.notify();
                                                            });
                                                        },
                                                    )
                                                    .child(format!("{}", line_no)),
                                            )
                                            .child(text_el)
                                    })
                                    .collect()
                            },
                        )
                        .size_full()
                        .track_scroll(&self.scroll_handle),
                    )
                    .into_any_element()
            }
            PreviewContent::Image(img_path) => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .p(px(16.0))
                .bg(self.theme.term_bg)
                .flex()
                .items_center()
                .justify_center()
                .child(img(img_path.clone()).max_w_full().max_h_full())
                .into_any_element(),
            PreviewContent::Binary { size_bytes } => {
                let p_finder = self.path.clone();
                let p_open = self.path.to_string_lossy().to_string();
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .bg(self.theme.term_bg)
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(self.theme.text_secondary)
                            .child(format!(
                                "二进制或大文件（{}），不支持文本预览",
                                format_bytes(*size_bytes)
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id(SharedString::from(format!("bin-finder-{}", self.id)))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(self.theme.accent)
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(12.0))
                                    .text_color(self.theme.app_bg)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, _| {
                                            browser_view::reveal_local_path(&p_finder);
                                        }),
                                    )
                                    .child("在 Finder 中显示"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("bin-open-{}", self.id)))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(self.theme.project_row_bg)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(12.0))
                                    .text_color(self.theme.text_primary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, _| {
                                            browser_view::open_in_system_default(&p_open);
                                        }),
                                    )
                                    .child("默认应用打开"),
                            ),
                    )
                    .into_any_element()
            }
            PreviewContent::Error(msg) => div()
                .flex_1()
                .min_h(px(0.0))
                .w_full()
                .bg(self.theme.term_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.5))
                .text_color(self.theme.danger)
                .child(msg.clone())
                .into_any_element(),
        };

        div()
            .id(SharedString::from(format!("file-preview-{}", self.id)))
            .size_full()
            .flex()
            .flex_col()
            .bg(self.theme.pane_bg)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .child(
                // Preview Toolbar
                div()
                    .h(px(32.0))
                    .w_full()
                    .px(px(8.0))
                    .bg(self.theme.pane_header_bg)
                    .border_b_1()
                    .border_color(self.theme.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(11.0))
                                    .text_color(self.theme.text_secondary)
                                    .child(short_path),
                            )
                            .when_some(line_badge, |el, badge| {
                                el.child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(self.theme.accent_soft)
                                        .text_size(px(10.0))
                                        .text_color(self.theme.accent)
                                        .flex_shrink_0()
                                        .child(badge),
                                )
                            })
                            .when_some(line_count_label, |el, cnt| {
                                el.child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(self.theme.text_muted)
                                        .flex_shrink_0()
                                        .child(cnt),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_shrink_0()
                            .when(can_toggle_diff, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("fp-diff-toggle-{}", self.id)))
                                        .px(px(6.0))
                                        .h(px(22.0))
                                        .rounded(px(4.0))
                                        .bg(if diff_mode {
                                            self.theme.accent_soft
                                        } else {
                                            self.theme.project_row_bg
                                        })
                                        .hover(|s| s.bg(self.theme.project_row_hover))
                                        .cursor(CursorStyle::PointingHand)
                                        .flex()
                                        .items_center()
                                        .text_size(px(10.5))
                                        .font_weight(if diff_mode {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::NORMAL
                                        })
                                        .text_color(if diff_mode {
                                            self.theme.accent
                                        } else {
                                            self.theme.text_secondary
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|view, _, _, cx| {
                                                cx.stop_propagation();
                                                let next = !view.diff_mode;
                                                view.set_diff_mode(next, None, cx);
                                            }),
                                        )
                                        .child(if diff_mode { "原文" } else { "Diff" }),
                                )
                            })
                            .when(is_text, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("fp-copy-text-{}", self.id)))
                                        .px(px(6.0))
                                        .h(px(22.0))
                                        .rounded(px(4.0))
                                        .bg(if has_selection {
                                            self.theme.accent_soft
                                        } else {
                                            self.theme.project_row_bg
                                        })
                                        .hover(|s| s.bg(self.theme.project_row_hover))
                                        .cursor(CursorStyle::PointingHand)
                                        .flex()
                                        .items_center()
                                        .text_size(px(10.5))
                                        .text_color(if has_selection {
                                            self.theme.accent
                                        } else {
                                            self.theme.text_secondary
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|view, _, _, cx| {
                                                cx.stop_propagation();
                                                if let Some(txt) = view
                                                    .selected_text()
                                                    .or_else(|| view.full_text())
                                                {
                                                    cx.write_to_clipboard(
                                                        ClipboardItem::new_string(txt),
                                                    );
                                                }
                                            }),
                                        )
                                        .child(if has_selection {
                                            "复制选中"
                                        } else {
                                            "复制内容"
                                        }),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("fp-reload-{}", self.id)))
                                    .px(px(6.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .bg(self.theme.project_row_bg)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.5))
                                    .text_color(self.theme.text_secondary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|view, _, _, cx| {
                                            view.reload_and_jump(None, None, cx);
                                        }),
                                    )
                                    .child("↻ 刷新"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("fp-copy-{}", self.id)))
                                    .px(px(6.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .bg(self.theme.project_row_bg)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.5))
                                    .text_color(self.theme.text_secondary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                path_for_copy.clone(),
                                            ));
                                        }),
                                    )
                                    .child("复制路径"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("fp-finder-{}", self.id)))
                                    .px(px(6.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .bg(self.theme.project_row_bg)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.5))
                                    .text_color(self.theme.text_secondary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, _| {
                                            browser_view::reveal_local_path(&path_for_finder);
                                        }),
                                    )
                                    .child("Finder"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("fp-open-{}", self.id)))
                                    .px(px(6.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .bg(self.theme.project_row_bg)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .flex()
                                    .items_center()
                                    .text_size(px(10.5))
                                    .text_color(self.theme.accent)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |_, _, _, _| {
                                            browser_view::open_in_system_default(
                                                &path_for_external,
                                            );
                                        }),
                                    )
                                    .child("↗ 外部打开"),
                            ),
                    ),
            )
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_single_and_multiline_cjk_selection() {
        let lines = vec![
            "高清视频播放器合集 com.tipinno.hdvideoplayer".to_string(),
            "SHA1: 63:7B:99:06:E4".to_string(),
            "Valid until: 2076年12月".to_string(),
        ];
        // Single-line word selection on SHA1 hash
        let (ws, we) = word_range_at(&lines[1], 8);
        assert_eq!(&lines[1][ws..we], "63:7B:99:06:E4");

        // Multi-line selection spanning CJK & ASCII
        let sel = extract_selected_text(&lines, (0, "高清".len()), (2, "Valid".len())).unwrap();
        assert_eq!(
            sel,
            "视频播放器合集 com.tipinno.hdvideoplayer\nSHA1: 63:7B:99:06:E4\nValid"
        );
    }
}
