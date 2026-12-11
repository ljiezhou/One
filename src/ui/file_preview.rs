use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    ClipboardItem, Context, CursorStyle, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ScrollStrategy, SharedString, UniformListScrollHandle, Window, div, img, prelude::*, px,
    uniform_list,
};

use crate::model::TerminalId;
use crate::services::file_link;
use crate::ui::browser_view;
use crate::ui::theme::{Theme, rgb, rgba};

const MAX_PREVIEW_BYTES: u64 = 2 * 1024 * 1024; // 2 MB text preview cap

#[derive(Clone)]
enum PreviewContent {
    Text {
        lines: Arc<Vec<String>>,
        is_markdown: bool,
    },
    Image(PathBuf),
    Binary {
        size_bytes: u64,
    },
    Error(String),
}

pub struct FilePreviewView {
    pub id: TerminalId,
    pub path: PathBuf,
    line_start: Option<usize>,
    line_end: Option<usize>,
    content: PreviewContent,
    scroll_handle: UniformListScrollHandle,
    theme: Theme,
    font_family: SharedString,
    font_size: f32,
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
    ) -> Self {
        let content = load_preview_content(&path);
        let scroll_handle = UniformListScrollHandle::new();
        let mut view = Self {
            id,
            path,
            line_start,
            line_end,
            content,
            scroll_handle,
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
        self.content = load_preview_content(&self.path);
        if line_start.is_some() {
            self.line_start = line_start;
            self.line_end = line_end.or(line_start);
        }
        self.scroll_to_highlight();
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let short_path = short_path_label(&self.path);
        let full_path_str = self.path.to_string_lossy().to_string();
        let path_for_finder = self.path.clone();
        let path_for_external = full_path_str.clone();
        let path_for_copy = full_path_str;

        let line_badge = match (self.line_start, self.line_end) {
            (Some(s), Some(e)) if e > s => Some(format!("L{}-{}", s, e)),
            (Some(s), _) => Some(format!("L{}", s)),
            _ => None,
        };

        let line_count_label = match &self.content {
            PreviewContent::Text { lines, .. } => Some(format!("{} 行", lines.len())),
            _ => None,
        };

        let body = match &self.content {
            PreviewContent::Text { lines, is_markdown } => {
                let lines = lines.clone();
                let is_markdown = *is_markdown;
                let count = lines.len();
                let highlight_start = self.line_start;
                let highlight_end = self.line_end.or(self.line_start);
                let theme = self.theme.clone();
                let font_family = self.font_family.clone();
                let font_size = (self.font_size - 0.5).max(10.0);
                let line_h = (font_size * 1.55).round();
                let highlight_bg = rgba(0x5b82f6, 0.18);
                let heading_color = rgb(0x7aa2f7);
                let section_color = rgb(0xbb9af7);
                let comment_color = rgb(0x6b7794);
                let bullet_color = rgb(0x73daca);

                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .bg(self.theme.term_bg)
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
                                        let is_highlighted = match (highlight_start, highlight_end)
                                        {
                                            (Some(s), Some(e)) => line_no >= s && line_no <= e,
                                            _ => false,
                                        };
                                        let trimmed = text.trim_start();
                                        let (line_color, weight) = if is_markdown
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

                                        div()
                                            .h(px(line_h))
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .bg(if is_highlighted {
                                                highlight_bg
                                            } else {
                                                theme.term_bg
                                            })
                                            .border_l_2()
                                            .border_color(if is_highlighted {
                                                theme.accent
                                            } else {
                                                theme.term_bg
                                            })
                                            .font_family(font_family.clone())
                                            .text_size(px(font_size))
                                            .child(
                                                div()
                                                    .w(px(46.0))
                                                    .pr(px(10.0))
                                                    .flex_shrink_0()
                                                    .text_right()
                                                    .text_color(if is_highlighted {
                                                        theme.accent
                                                    } else {
                                                        theme.text_muted
                                                    })
                                                    .child(format!("{}", line_no)),
                                            )
                                            .child(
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
                                                    }),
                                            )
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
            .child(
                // Compact File Preview Toolbar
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
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_1()
                            .min_w(px(0.0))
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
                                        .flex_shrink_0()
                                        .bg(self.theme.accent_soft)
                                        .text_color(self.theme.accent)
                                        .text_size(px(10.0))
                                        .child(badge),
                                )
                            })
                            .when_some(line_count_label, |el, cnt| {
                                el.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(10.0))
                                        .text_color(self.theme.text_muted)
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
