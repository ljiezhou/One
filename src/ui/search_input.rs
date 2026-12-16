use std::ops::Range;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, CursorStyle, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, Pixels,
    Point, SharedString, UTF16Selection, Window, div, prelude::*, px,
};

use crate::ui::theme::{Theme, rgba};

#[derive(Clone, Debug)]
pub enum SearchInputEvent {
    Changed,
    Submit,
    Escape,
}

/// Reusable native-IME search input with blinking cursor, arrow navigation, placeholder & clear button.
pub struct SearchInput {
    text: String,
    cursor: usize,
    cursor_visible: bool,
    select_all: bool,
    marked_text: Option<String>,
    placeholder: SharedString,
    focus_handle: FocusHandle,
    theme: Theme,
}

impl EventEmitter<SearchInputEvent> for SearchInput {}

impl Focusable for SearchInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl SearchInput {
    pub fn new(placeholder: impl Into<SharedString>, theme: Theme, cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(530))
                    .await;
                let ok = this.update(cx, |input, cx| {
                    input.cursor_visible = !input.cursor_visible;
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            text: String::new(),
            cursor: 0,
            cursor_visible: true,
            select_all: false,
            marked_text: None,
            placeholder: placeholder.into(),
            focus_handle: cx.focus_handle(),
            theme,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        if !self.text.is_empty() || self.marked_text.is_some() {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
            self.marked_text = None;
            self.cursor_visible = true;
            cx.emit(SearchInputEvent::Changed);
            cx.notify();
        }
    }

    fn prev_char_boundary(&self, byte_idx: usize) -> usize {
        if byte_idx == 0 {
            return 0;
        }
        self.text[..byte_idx]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    fn next_char_boundary(&self, byte_idx: usize) -> usize {
        if byte_idx >= self.text.len() {
            return self.text.len();
        }
        let mut iter = self.text[byte_idx..].char_indices();
        let _ = iter.next();
        iter.next()
            .map(|(rel, _)| byte_idx + rel)
            .unwrap_or(self.text.len())
    }

    fn insert_at_cursor(&mut self, s: &str, cx: &mut Context<Self>) {
        self.cursor_visible = true;
        let clean: String = s.chars().filter(|&c| c != '\n' && c != '\r').collect();
        if self.select_all {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
        }
        if clean.is_empty() {
            return;
        }
        self.text.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        cx.emit(SearchInputEvent::Changed);
    }

    fn delete_backward(&mut self, cx: &mut Context<Self>) {
        self.cursor_visible = true;
        if self.select_all {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
            cx.emit(SearchInputEvent::Changed);
            return;
        }
        if self.cursor > 0 {
            let prev = self.prev_char_boundary(self.cursor);
            self.text.drain(prev..self.cursor);
            self.cursor = prev;
            cx.emit(SearchInputEvent::Changed);
        }
    }

    fn delete_forward(&mut self, cx: &mut Context<Self>) {
        self.cursor_visible = true;
        if self.select_all {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
            cx.emit(SearchInputEvent::Changed);
            return;
        }
        if self.cursor < self.text.len() {
            let next = self.next_char_boundary(self.cursor);
            self.text.drain(self.cursor..next);
            cx.emit(SearchInputEvent::Changed);
        }
    }

    fn move_left(&mut self, to_start: bool) {
        self.cursor_visible = true;
        if self.select_all {
            self.select_all = false;
            self.cursor = 0;
            return;
        }
        self.cursor = if to_start {
            0
        } else {
            self.prev_char_boundary(self.cursor)
        };
    }

    fn move_right(&mut self, to_end: bool) {
        self.cursor_visible = true;
        if self.select_all {
            self.select_all = false;
            self.cursor = self.text.len();
            return;
        }
        self.cursor = if to_end {
            self.text.len()
        } else {
            self.next_char_boundary(self.cursor)
        };
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.marked_text.is_some() {
            return;
        }
        let ks = &event.keystroke;
        match ks.key.as_str() {
            "enter" => {
                cx.emit(SearchInputEvent::Submit);
                cx.stop_propagation();
            }
            "escape" => {
                if !self.text.is_empty() {
                    self.clear(cx);
                } else {
                    cx.emit(SearchInputEvent::Escape);
                }
                cx.stop_propagation();
            }
            "left" => {
                self.move_left(ks.modifiers.platform);
                cx.notify();
                cx.stop_propagation();
            }
            "right" => {
                self.move_right(ks.modifiers.platform);
                cx.notify();
                cx.stop_propagation();
            }
            "home" => {
                self.move_left(true);
                cx.notify();
                cx.stop_propagation();
            }
            "end" => {
                self.move_right(true);
                cx.notify();
                cx.stop_propagation();
            }
            "backspace" => {
                self.delete_backward(cx);
                cx.notify();
                cx.stop_propagation();
            }
            "delete" => {
                self.delete_forward(cx);
                cx.notify();
                cx.stop_propagation();
            }
            "a" if ks.modifiers.control && !ks.modifiers.platform => {
                self.move_left(true);
                cx.notify();
                cx.stop_propagation();
            }
            "e" if ks.modifiers.control && !ks.modifiers.platform => {
                self.move_right(true);
                cx.notify();
                cx.stop_propagation();
            }
            "a" if ks.modifiers.platform => {
                self.select_all = !self.text.is_empty();
                self.cursor = self.text.len();
                cx.notify();
                cx.stop_propagation();
            }
            "v" if ks.modifiers.platform => {
                if let Some(clip) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.insert_at_cursor(&clip, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

impl EntityInputHandler for SearchInput {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        Some(self.text.clone())
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let utf16_pos = self.text[..self.cursor].encode_utf16().count();
        Some(UTF16Selection {
            range: utf16_pos..utf16_pos,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_text.as_ref().map(|m| {
            let base = self.text[..self.cursor].encode_utf16().count();
            base..(base + m.encode_utf16().count())
        })
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.marked_text = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = None;
        self.insert_at_cursor(text, cx);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        new_text: &str,
        _new_selected_range: Option<Range<usize>>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.select_all && !new_text.is_empty() {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
        }
        self.marked_text = if new_text.is_empty() {
            None
        } else {
            Some(new_text.to_string())
        };
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(element_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.text[..self.cursor].encode_utf16().count())
    }
}

impl Render for SearchInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_focused = self.focus_handle.is_focused(window);
        let is_empty = self.text.is_empty() && self.marked_text.is_none();
        let before = self.text[..self.cursor].to_string();
        let after = self.text[self.cursor..].to_string();
        let marked = self.marked_text.clone();
        let select_all = self.select_all;

        let entity = cx.entity().clone();
        let focus = self.focus_handle.clone();

        let ime_canvas = gpui::canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity.clone()), cx);
            },
        )
        .absolute()
        .size_full();

        div()
            .id("search-input")
            .relative()
            .w_full()
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .bg(self.theme.app_bg)
            .border_1()
            .border_color(if is_focused {
                self.theme.accent
            } else {
                self.theme.border
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .cursor(CursorStyle::IBeam)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|input, _, window, cx| {
                    cx.stop_propagation();
                    input.cursor_visible = true;
                    window.focus(&input.focus_handle, cx);
                    cx.notify();
                }),
            )
            .child(ime_canvas)
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .items_center()
                    .text_size(px(12.0))
                    .line_height(px(16.0))
                    .when(is_empty && !is_focused, |el| {
                        el.text_color(self.theme.text_muted)
                            .child(self.placeholder.clone())
                    })
                    .when(is_empty && is_focused, |el| {
                        el.child(
                            div()
                                .w(px(1.5))
                                .h(px(14.0))
                                .flex_shrink_0()
                                .bg(if self.cursor_visible {
                                    self.theme.accent
                                } else {
                                    gpui::transparent_black()
                                }),
                        )
                        .child(
                            div()
                                .ml(px(2.0))
                                .text_color(self.theme.text_muted)
                                .child(self.placeholder.clone()),
                        )
                    })
                    .when(!is_empty && select_all, |el| {
                        el.child(
                            div()
                                .rounded(px(2.0))
                                .bg(rgba(0x5b82f6, 0.35))
                                .text_color(self.theme.text_primary)
                                .child(SharedString::from(self.text.clone())),
                        )
                    })
                    .when(!is_empty && !select_all, |el| {
                        el.text_color(self.theme.text_primary)
                            .when(!before.is_empty(), |row| {
                                row.child(SharedString::from(before))
                            })
                            .when_some(marked, |row, m| {
                                row.child(
                                    div()
                                        .border_b_1()
                                        .border_color(self.theme.accent)
                                        .child(SharedString::from(m)),
                                )
                            })
                            .when(is_focused, |row| {
                                row.child(
                                    div()
                                        .w(px(1.5))
                                        .h(px(14.0))
                                        .flex_shrink_0()
                                        .bg(if self.cursor_visible {
                                            self.theme.accent
                                        } else {
                                            gpui::transparent_black()
                                        }),
                                )
                            })
                            .when(!after.is_empty(), |row| {
                                row.child(SharedString::from(after))
                            })
                    }),
            )
            .when(!is_empty, |el| {
                el.child(
                    div()
                        .id("search-input-clear")
                        .w(px(16.0))
                        .h(px(16.0))
                        .rounded(px(99.0))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor(CursorStyle::PointingHand)
                        .text_size(px(11.0))
                        .text_color(self.theme.text_muted)
                        .hover(|s| {
                            s.bg(self.theme.project_row_hover)
                                .text_color(self.theme.text_primary)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|input, _, _, cx| {
                                cx.stop_propagation();
                                input.clear(cx);
                            }),
                        )
                        .child("×"),
                )
            })
    }
}
