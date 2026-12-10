use gpui::{
    Context, CursorStyle, FontWeight, InteractiveElement, IntoElement, MouseButton, SharedString,
    div, prelude::*, px,
};

use crate::model::{Pane, SplitDirection};
use crate::ui::app_shell::AppShell;

impl AppShell {
    pub(crate) fn render_pane(
        &self,
        pane: &Pane,
        is_focused: bool,
        show_focus_ring: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pane_id = pane.id;
        let active_tab_id = pane.active_tab().map(|t| t.id);
        let active_terminal = active_tab_id.and_then(|id| self.terminals.get(&id).cloned());

        let tabs: Vec<_> = pane
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let tab_id = tab.id;
                let is_active_tab = idx == pane.active_tab;
                let status = self.terminal_status(tab_id);
                let dot_color = self.status_color(status);
                let title = tab.display_title().to_string();

                div()
                    .id(SharedString::from(format!("tab-{}", tab_id)))
                    .h(px(24.0))
                    .max_w(px(180.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .bg(if is_active_tab {
                        self.theme.tab_active_bg
                    } else {
                        self.theme.pane_header_bg
                    })
                    .hover(|s| {
                        if is_active_tab {
                            s
                        } else {
                            s.bg(self.theme.tab_hover_bg)
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, window, cx| {
                            shell.select_tab(pane_id, idx, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded(px(99.0))
                            .flex_shrink_0()
                            .bg(dot_color),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(11.5))
                            .font_weight(if is_active_tab {
                                FontWeight::MEDIUM
                            } else {
                                FontWeight::NORMAL
                            })
                            .text_color(if is_active_tab {
                                self.theme.text_primary
                            } else {
                                self.theme.text_muted
                            })
                            .child(title),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("close-tab-{}", tab_id)))
                            .px(px(3.0))
                            .rounded(px(3.0))
                            .text_size(px(11.0))
                            .text_color(self.theme.text_muted)
                            .hover(|s| {
                                s.bg(self.theme.project_row_hover)
                                    .text_color(self.theme.danger)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |shell, _, window, cx| {
                                    cx.stop_propagation();
                                    shell.close_tab(pane_id, tab_id, window, cx);
                                }),
                            )
                            .child("×"),
                    )
            })
            .collect();

        div()
            .id(SharedString::from(format!("pane-{}", pane_id)))
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(6.0))
            .overflow_hidden()
            .bg(self.theme.pane_bg)
            .border_1()
            .border_color(if is_focused && show_focus_ring {
                self.theme.border_focused
            } else {
                self.theme.border
            })
            .child(
                // Pane Header / Tab Bar (Image 1 style)
                div()
                    .h(px(31.0))
                    .w_full()
                    .px(px(6.0))
                    .bg(self.theme.pane_header_bg)
                    .border_b_1()
                    .border_color(self.theme.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, window, cx| {
                            shell.focus_pane(pane_id, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .children(tabs)
                            .child(
                                div()
                                    .id(SharedString::from(format!("pane-add-tab-{}", pane_id)))
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(13.0))
                                    .text_color(self.theme.text_muted)
                                    .hover(|s| {
                                        s.bg(self.theme.tab_hover_bg)
                                            .text_color(self.theme.text_primary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.new_tab_in_pane(pane_id, window, cx);
                                        }),
                                    )
                                    .child("+"),
                            ),
                    )
                    .child(
                        // Right-side pane split controls
                        div()
                            .flex()
                            .items_center()
                            .gap(px(3.0))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("pane-splith-{}", pane_id)))
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(12.0))
                                    .text_color(self.theme.text_muted)
                                    .hover(|s| {
                                        s.bg(self.theme.tab_hover_bg)
                                            .text_color(self.theme.text_primary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.split_pane(
                                                pane_id,
                                                SplitDirection::Horizontal,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child("◫"),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("pane-splitv-{}", pane_id)))
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(12.0))
                                    .text_color(self.theme.text_muted)
                                    .hover(|s| {
                                        s.bg(self.theme.tab_hover_bg)
                                            .text_color(self.theme.text_primary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.split_pane(
                                                pane_id,
                                                SplitDirection::Vertical,
                                                window,
                                                cx,
                                            );
                                        }),
                                    )
                                    .child("⬓"),
                            ),
                    ),
            )
            .child(
                // Active Terminal View Body
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .when_some(active_terminal, |el, term| el.child(term)),
            )
    }
}
