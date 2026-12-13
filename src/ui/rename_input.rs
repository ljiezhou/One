use std::ops::Range;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, Pixels, Point,
    SharedString, UTF16Selection, Window, div, prelude::*, px,
};

use crate::model::{ProjectId, SessionId};
use crate::ui::theme::{Theme, rgba};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameTarget {
    Project(ProjectId),
    Session(SessionId),
}

#[derive(Clone, Debug)]
pub enum RenameInputEvent {
    Commit(RenameTarget, String),
    Cancel,
}

/// Native-IME text input with movable cursor (`←`/`→`/`Home`/`End`/`Backspace`/`Delete`/`⌘A`/`⌘V`)
/// used for inline project & session renaming in the sidebar.
pub struct RenameInput {
    pub target: RenameTarget,
    text: String,
    /// UTF-8 byte offset into `text` (always on a valid char boundary).
    cursor: usize,
    cursor_visible: bool,
    select_all: bool,
    marked_text: Option<String>,
    focus_handle: FocusHandle,
    theme: Theme,
}

impl EventEmitter<RenameInputEvent> for RenameInput {}

impl Focusable for RenameInput {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RenameInput {
    pub fn new(
        target: RenameTarget,
        initial_text: String,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let cursor = initial_text.len();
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
            target,
            text: initial_text,
            cursor,
            cursor_visible: true,
            select_all: false,
            marked_text: None,
            focus_handle: cx.focus_handle(),
            theme,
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

    fn insert_at_cursor(&mut self, s: &str) {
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
    }

    fn delete_backward(&mut self) {
        self.cursor_visible = true;
        if self.select_all {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        if self.cursor > 0 {
            let prev = self.prev_char_boundary(self.cursor);
            self.text.drain(prev..self.cursor);
            self.cursor = prev;
        }
    }

    fn delete_forward(&mut self) {
        self.cursor_visible = true;
        if self.select_all {
            self.text.clear();
            self.cursor = 0;
            self.select_all = false;
            return;
        }
        if self.cursor < self.text.len() {
            let next = self.next_char_boundary(self.cursor);
            self.text.drain(self.cursor..next);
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
                let trimmed = self.text.trim().to_string();
                if !trimmed.is_empty() {
                    cx.emit(RenameInputEvent::Commit(self.target, trimmed));
                } else {
                    cx.emit(RenameInputEvent::Cancel);
                }
                cx.stop_propagation();
            }
            "escape" => {
                cx.emit(RenameInputEvent::Cancel);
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
                self.delete_backward();
                cx.notify();
                cx.stop_propagation();
            }
            "delete" => {
                self.delete_forward();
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
                    self.insert_at_cursor(&clip);
                    cx.notify();
                }
                cx.stop_propagation();
            }
            _ => {}
        }
    }
}

impl EntityInputHandler for RenameInput {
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
        self.insert_at_cursor(text);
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

impl Render for RenameInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            .id("rename-input")
            .relative()
            .w_full()
            .px(px(6.0))
            .py(px(3.0))
            .rounded(px(4.0))
            .bg(self.theme.app_bg)
            .border_1()
            .border_color(self.theme.accent)
            .text_size(px(13.0))
            .line_height(px(18.0))
            .text_color(self.theme.text_primary)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down_out(cx.listener(|_, _, _, cx| {
                cx.emit(RenameInputEvent::Cancel);
            }))
            .child(ime_canvas)
            .child(
                div()
                    .w_full()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .flex()
                    .items_center()
                    .when(select_all, |el| {
                        el.child(
                            div()
                                .rounded(px(2.0))
                                .bg(rgba(0x5b82f6, 0.35))
                                .child(SharedString::from(self.text.clone())),
                        )
                    })
                    .when(!select_all, |el| {
                        el.when(!before.is_empty(), |row| {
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
                        .child(
                            div()
                                .w(px(1.5))
                                .h(px(15.0))
                                .flex_shrink_0()
                                .bg(if self.cursor_visible {
                                    self.theme.accent
                                } else {
                                    gpui::transparent_black()
                                }),
                        )
                        .when(!after.is_empty(), |row| {
                            row.child(SharedString::from(after))
                        })
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cursor_navigation_and_editing_with_cjk() {
        let mut text = "100_微信Bot".to_string();
        let mut cursor = text.len();

        // Move left 3 ASCII chars ('t', 'o', 'B')
        for _ in 0..3 {
            cursor = text[..cursor].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
        }
        assert_eq!(&text[..cursor], "100_微信");
        assert_eq!(&text[cursor..], "Bot");

        // Move left 1 CJK char ('信')
        cursor = text[..cursor].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
        assert_eq!(&text[..cursor], "100_微");
        assert_eq!(&text[cursor..], "信Bot");

        // Insert at cursor
        text.insert_str(cursor, "小");
        cursor += "小".len();
        assert_eq!(text, "100_微小信Bot");

        // Delete backward ('小')
        let prev = text[..cursor].char_indices().next_back().map(|(i, _)| i).unwrap_or(0);
        text.drain(prev..cursor);
        assert_eq!(text, "100_微信Bot");
    }
}
