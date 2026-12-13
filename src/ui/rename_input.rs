use std::ops::Range;

use gpui::{
    App, Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, KeyDownEvent, MouseButton, Pixels, Point,
    SharedString, UTF16Selection, Window, div, prelude::*, px,
};

use crate::model::{ProjectId, SessionId};
use crate::ui::theme::Theme;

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

/// Lightweight native-IME text input used for inline project & session renaming in the sidebar.
pub struct RenameInput {
    pub target: RenameTarget,
    text: String,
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
        Self {
            target,
            text: initial_text,
            marked_text: None,
            focus_handle: cx.focus_handle(),
            theme,
        }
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
        match event.keystroke.key.as_str() {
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
            "backspace" => {
                self.text.pop();
                cx.notify();
                cx.stop_propagation();
            }
            _ => {
                if event.keystroke.modifiers.platform && event.keystroke.key == "a" {
                    self.text.clear();
                    cx.notify();
                    cx.stop_propagation();
                }
            }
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
        let len = self.text.encode_utf16().count();
        Some(UTF16Selection {
            range: len..len,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        self.marked_text.as_ref().map(|m| {
            let base = self.text.encode_utf16().count();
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
        self.text.push_str(text);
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
        Some(self.text.encode_utf16().count())
    }
}

impl Render for RenameInput {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let display = match &self.marked_text {
            Some(m) => format!("{}{}|", self.text, m),
            None => format!("{}|", self.text),
        };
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
            .py(px(2.0))
            .rounded(px(4.0))
            .bg(self.theme.app_bg)
            .border_1()
            .border_color(self.theme.accent)
            .text_size(px(12.5))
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
            .child(SharedString::from(display))
    }
}
