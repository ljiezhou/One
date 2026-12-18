use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId, Entity, GlobalElementId,
    InspectorElementId, InteractiveElement, IntoElement, LayoutId, MouseButton, Pixels,
    SharedString, Style, Window, div, prelude::*, px, relative,
};
use parking_lot::Mutex;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebView, WebViewBuilder};

use crate::model::TerminalId;
use crate::ui::theme::Theme;

pub struct BrowserView {
    pub id: TerminalId,
    theme: Theme,
    current_url: Arc<Mutex<String>>,
    current_title: Arc<Mutex<Option<String>>>,
    is_loading: Arc<AtomicBool>,
    webview: Option<WebView>,
    last_bounds: Option<(i32, i32, i32, i32)>,
    visible: bool,
    suppressed: bool,
    load_failed: Option<String>,
}

impl BrowserView {
    pub fn new(id: TerminalId, initial_url: String, theme: Theme) -> Self {
        Self {
            id,
            theme,
            current_url: Arc::new(Mutex::new(initial_url)),
            current_title: Arc::new(Mutex::new(None)),
            is_loading: Arc::new(AtomicBool::new(true)),
            webview: None,
            last_bounds: None,
            visible: false,
            suppressed: false,
            load_failed: None,
        }
    }

    pub fn url(&self) -> String {
        self.current_url.lock().clone()
    }

    pub fn latest_title(&self) -> Option<String> {
        self.current_title.lock().clone()
    }

    pub fn go_back(&self) {
        if let Some(wv) = &self.webview {
            let _ = wv.evaluate_script("window.history.back()");
        }
    }

    pub fn go_forward(&self) {
        if let Some(wv) = &self.webview {
            let _ = wv.evaluate_script("window.history.forward()");
        }
    }

    pub fn reload(&self) {
        if let Some(wv) = &self.webview {
            let _ = wv.reload();
        }
    }

    pub fn set_suppressed(&mut self, suppressed: bool) {
        self.suppressed = suppressed;
        if suppressed {
            self.set_hidden();
        }
    }

    pub fn set_hidden(&mut self) {
        if self.visible {
            if let Some(wv) = &self.webview {
                let _ = wv.set_visible(false);
                let _ = wv.focus_parent();
            }
            self.visible = false;
        }
    }

    pub fn release_focus_to_parent(&self) {
        if let Some(wv) = &self.webview {
            let _ = wv.focus_parent();
        }
    }

    fn sync_webview(&mut self, bounds: Bounds<Pixels>, should_show: bool, window: &Window) {
        let should_show = should_show && !self.suppressed;
        let x = f32::from(bounds.origin.x).round() as i32;
        let y = f32::from(bounds.origin.y).round() as i32;
        let w = (f32::from(bounds.size.width).round() as i32).max(1);
        let h = (f32::from(bounds.size.height).round() as i32).max(1);
        let rect_tuple = (x, y, w, h);

        let wry_rect = Rect {
            position: LogicalPosition::new(x as f64, y as f64).into(),
            size: LogicalSize::new(w as f64, h as f64).into(),
        };

        if self.webview.is_none() && self.load_failed.is_none() && should_show {
            let url = self.current_url.lock().clone();
            let url_slot = self.current_url.clone();
            let title_slot = self.current_title.clone();
            let loading_slot = self.is_loading.clone();

            let builder = WebViewBuilder::new()
                .with_url(&url)
                .with_bounds(wry_rect)
                .with_visible(true)
                .with_devtools(true)
                .with_navigation_handler(move |nav_url| {
                    *url_slot.lock() = nav_url;
                    true
                })
                .with_on_page_load_handler(move |event, _url| match event {
                    PageLoadEvent::Started => loading_slot.store(true, Ordering::Relaxed),
                    PageLoadEvent::Finished => loading_slot.store(false, Ordering::Relaxed),
                })
                .with_new_window_req_handler(|req_url, _features| {
                    open_in_system_default(&req_url);
                    NewWindowResponse::Deny
                })
                .with_document_title_changed_handler(move |title| {
                    let trimmed = title.trim().to_string();
                    if !trimmed.is_empty() {
                        *title_slot.lock() = Some(trimmed);
                    }
                });

            match builder.build_as_child(window) {
                Ok(wv) => {
                    self.webview = Some(wv);
                    self.last_bounds = Some(rect_tuple);
                    self.visible = true;
                }
                Err(err) => {
                    self.load_failed = Some(format!("内置浏览器初始化失败: {}", err));
                }
            }
            return;
        }

        if let Some(wv) = &self.webview {
            if should_show {
                if self.last_bounds != Some(rect_tuple) {
                    let _ = wv.set_bounds(wry_rect);
                    self.last_bounds = Some(rect_tuple);
                }
                if !self.visible {
                    let _ = wv.set_visible(true);
                    self.visible = true;
                }
            } else if self.visible {
                let _ = wv.set_visible(false);
                let _ = wv.focus_parent();
                self.visible = false;
            }
        }
    }
}

impl Drop for BrowserView {
    fn drop(&mut self) {
        if let Some(wv) = &self.webview {
            let _ = wv.set_visible(false);
            let _ = wv.focus_parent();
        }
    }
}

impl Render for BrowserView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity().clone();
        let url_display = self.url();
        let url_for_external = url_display.clone();
        let url_for_copy = url_display.clone();
        let load_failed = self.load_failed.clone();
        let loading = self.is_loading.load(Ordering::Relaxed);

        div()
            .id(SharedString::from(format!("browser-{}", self.id)))
            .size_full()
            .flex()
            .flex_col()
            .bg(self.theme.pane_bg)
            .child(
                // Compact Browser Navigation & URL Bar (cmux style, Image 2)
                div()
                    .h(px(32.0))
                    .w_full()
                    .px(px(8.0))
                    .bg(self.theme.pane_header_bg)
                    .border_b_1()
                    .border_color(self.theme.border)
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .id(SharedString::from(format!("br-back-{}", self.id)))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .text_size(px(12.0))
                            .text_color(self.theme.text_secondary)
                            .hover(|s| {
                                s.bg(self.theme.tab_hover_bg)
                                    .text_color(self.theme.text_primary)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|view, _, _, _| {
                                    view.go_back();
                                }),
                            )
                            .child("<"),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("br-fwd-{}", self.id)))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .text_size(px(12.0))
                            .text_color(self.theme.text_secondary)
                            .hover(|s| {
                                s.bg(self.theme.tab_hover_bg)
                                    .text_color(self.theme.text_primary)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|view, _, _, _| {
                                    view.go_forward();
                                }),
                            )
                            .child(">"),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("br-reload-{}", self.id)))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::PointingHand)
                            .text_size(px(12.0))
                            .text_color(self.theme.text_secondary)
                            .hover(|s| {
                                s.bg(self.theme.tab_hover_bg)
                                    .text_color(self.theme.text_primary)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|view, _, _, _| {
                                    view.reload();
                                }),
                            )
                            .child(if loading { "…" } else { "↻" }),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("br-url-{}", self.id)))
                            .flex_1()
                            .min_w(px(0.0))
                            .h(px(22.0))
                            .px(px(8.0))
                            .rounded(px(5.0))
                            .bg(self.theme.app_bg)
                            .border_1()
                            .border_color(self.theme.border)
                            .flex()
                            .items_center()
                            .cursor(CursorStyle::PointingHand)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        url_for_copy.clone(),
                                    ));
                                }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(11.0))
                                    .text_color(self.theme.text_secondary)
                                    .child(url_display),
                            ),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("br-ext-{}", self.id)))
                            .px(px(7.0))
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
                                    open_in_system_default(&url_for_external);
                                }),
                            )
                            .child("↗ 默认浏览器"),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .when_some(load_failed, |el, msg| {
                        el.flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .text_color(self.theme.danger)
                            .child(msg)
                    })
                    .child(BrowserCanvas { entity }),
            )
    }
}

struct BrowserCanvas {
    entity: Entity<BrowserView>,
}

impl Element for BrowserCanvas {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        let layout_id = window.request_layout(style, [], cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let should_show = !cx.has_active_drag();
        self.entity.update(cx, |view, _| {
            view.sync_webview(bounds, should_show, window);
        });
    }
}

pub fn open_in_system_default(target: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(target).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", target])
            .spawn();
    }
}

pub fn reveal_local_path(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    {
        if path.is_file() {
            let _ = std::process::Command::new("open")
                .args(["-R"])
                .arg(path)
                .spawn();
        } else {
            let _ = std::process::Command::new("open").arg(path).spawn();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        open_in_system_default(&path.to_string_lossy());
    }
}

/// Copy a local file or folder as a native macOS file object onto NSPasteboard,
/// so pasting into Finder copies the file and pasting into WeChat/Feishu sends it as a file attachment.
pub fn copy_file_to_clipboard(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    {
        let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        let _ = std::process::Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set the clipboard to (POSIX file (item 1 of argv))",
                "-e",
                "end run",
                "--",
            ])
            .arg(&abs)
            .spawn();
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
    }
}
