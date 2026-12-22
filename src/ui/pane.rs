use gpui::{
    ClickEvent, Context, CursorStyle, FontWeight, InteractiveElement, IntoElement, MouseButton,
    SharedString, Window, div, prelude::*, px, relative,
};

use crate::model::{DockZone, Pane, PaneId, SplitDirection, TerminalId};
use crate::services::agents;
use crate::ui::app_shell::{AppShell, render_split_h_icon, render_split_v_icon};
use crate::ui::theme::{Theme, rgb, rgba};

#[derive(Clone, Debug)]
struct DraggedTab {
    source_pane_id: PaneId,
    tab_id: TerminalId,
    title: String,
}

struct DraggedTabPreview {
    title: String,
    theme: Theme,
}

impl gpui::Render for DraggedTabPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(6.0))
            .bg(self.theme.session_row_active)
            .border_1()
            .border_color(self.theme.accent)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.theme.text_primary)
            .child(format!("▸ {}", self.title))
    }
}

impl AppShell {
    pub(crate) fn render_pane(
        &self,
        pane: &Pane,
        is_focused: bool,
        show_focus_ring: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pane_id = pane.id;
        let pane_tab_count = pane.tabs.len();
        let active_tab_id = pane.active_tab().map(|t| t.id);
        let active_terminal = active_tab_id.and_then(|id| self.terminals.get(&id).cloned());
        let active_browser = active_tab_id.and_then(|id| self.browsers.get(&id).cloned());
        let active_preview = active_tab_id.and_then(|id| self.previews.get(&id).cloned());
        let has_active_drag = cx.has_active_drag();
        let accent = self.theme.accent;
        let dock_fill = rgba(0x5b82f6, 0.24);
        let preview_theme = self.theme.clone();

        let tabs: Vec<_> = pane
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let tab_id = tab.id;
                let is_active_tab = idx == pane.active_tab;
                let is_browser = tab.is_browser();
                let is_preview = tab.is_file_preview();
                let status = self.terminal_status(tab_id);
                let is_unread_completed =
                    !is_browser && !is_preview && self.terminal_unread_completed(tab_id);
                let dot_color = if is_browser {
                    self.theme.accent
                } else if is_preview {
                    rgb(0x73daca)
                } else {
                    self.status_color(status)
                };
                let agent_spec = self.terminal_agent(tab);
                let raw_title = tab.display_title().to_string();
                let title = if let Some(spec) = agent_spec {
                    agents::strip_leading_agent_prefix(&raw_title, spec).to_string()
                } else {
                    raw_title
                };
                let drag_title = if let Some(spec) = agent_spec {
                    format!("{} · {}", spec.label, title)
                } else {
                    title.clone()
                };
                let drag_theme = preview_theme.clone();

                div()
                    .id(SharedString::from(format!("tab-{}", tab_id)))
                    .h(px(24.0))
                    .max_w(px(230.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .gap(px(5.0))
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
                    .on_drag(
                        DraggedTab {
                            source_pane_id: pane_id,
                            tab_id,
                            title: drag_title,
                        },
                        move |dragged, _, _, cx| {
                            let theme = drag_theme.clone();
                            cx.new(|_| DraggedTabPreview {
                                title: dragged.title.clone(),
                                theme,
                            })
                        },
                    )
                    .drag_over::<DraggedTab>(move |style, dragged, _, _| {
                        if dragged.tab_id != tab_id {
                            style.border_l_2().border_color(accent)
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |shell, dragged: &DraggedTab, window, cx| {
                        shell.reorder_or_move_tab(
                            dragged.source_pane_id,
                            dragged.tab_id,
                            pane_id,
                            idx,
                            window,
                            cx,
                        );
                    }))
                    .on_click(cx.listener(move |shell, _: &ClickEvent, window, cx| {
                        shell.select_tab(pane_id, idx, window, cx);
                    }))
                    .child(if is_unread_completed {
                        div()
                            .w(px(13.0))
                            .h(px(13.0))
                            .rounded(px(99.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(rgb(0x22c55e))
                            .text_size(px(8.5))
                            .font_weight(FontWeight::BOLD)
                            .text_color(rgb(0xffffff))
                            .child("✓")
                    } else {
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded(px(99.0))
                            .flex_shrink_0()
                            .bg(dot_color)
                    })
                    .when_some(agent_spec, |el, spec| {
                        el.child(
                            div()
                                .px(px(5.5))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .flex_shrink_0()
                                .bg(rgba(spec.color_hex, 0.24))
                                .border_1()
                                .border_color(rgba(spec.color_hex, 0.62))
                                .text_size(px(10.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(rgb(spec.color_hex))
                                .child(spec.label),
                        )
                    })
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
                // Pane Header / Tab Bar (supports dragging tabs in/out & reordering)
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
                            )
                            .child(
                                // Trailing drop zone in tab bar to move tab to the end of this pane
                                div()
                                    .id(SharedString::from(format!("pane-tabbar-end-{}", pane_id)))
                                    .flex_1()
                                    .min_w(px(16.0))
                                    .h(px(24.0))
                                    .rounded(px(4.0))
                                    .drag_over::<DraggedTab>(move |style, dragged, _, _| {
                                        if dragged.source_pane_id != pane_id || pane_tab_count > 1 {
                                            style.bg(dock_fill).border_1().border_color(accent)
                                        } else {
                                            style
                                        }
                                    })
                                    .on_drop(cx.listener(
                                        move |shell, dragged: &DraggedTab, window, cx| {
                                            shell.reorder_or_move_tab(
                                                dragged.source_pane_id,
                                                dragged.tab_id,
                                                pane_id,
                                                pane_tab_count,
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                            ),
                    )
                    .child(
                        // Right-side crisp pane split buttons
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .id(SharedString::from(format!("pane-splith-{}", pane_id)))
                                    .w(px(24.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(|s| s.bg(self.theme.tab_hover_bg))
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
                                    .child(render_split_h_icon(self.theme.text_muted)),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("pane-splitv-{}", pane_id)))
                                    .w(px(24.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .hover(|s| s.bg(self.theme.tab_hover_bg))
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
                                    .child(render_split_v_icon(self.theme.text_muted)),
                            ),
                    ),
            )
            .child(
                // Active Terminal, Embedded Browser, or File Preview Body + 5-Zone Docking Overlay
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .w_full()
                    .overflow_hidden()
                    .when_some(active_terminal, |el, term| el.child(term))
                    .when_some(active_browser, |el, browser| el.child(browser))
                    .when_some(active_preview, |el, preview| el.child(preview))
                    .when(has_active_drag, |el| {
                        el.child(self.render_dock_overlay(pane_id, pane_tab_count, cx))
                    }),
            )
    }

    fn render_dock_overlay(
        &self,
        pane_id: PaneId,
        pane_tab_count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let accent = self.theme.accent;
        let fill_color = rgba(0x5b82f6, 0.25);

        let make_zone = |zone: DockZone, id_suffix: &'static str| {
            let can_dock = move |dragged: &DraggedTab| -> bool {
                if dragged.source_pane_id == pane_id {
                    zone != DockZone::Center && pane_tab_count > 1
                } else {
                    true
                }
            };
            div()
                .id(SharedString::from(format!("dock-{}-{}", id_suffix, pane_id)))
                .rounded(px(6.0))
                .drag_over::<DraggedTab>(move |style, dragged, _, _| {
                    if can_dock(dragged) {
                        style.bg(fill_color).border_2().border_color(accent)
                    } else {
                        style
                    }
                })
                .on_drop(cx.listener(move |shell, dragged: &DraggedTab, window, cx| {
                    shell.dock_tab(dragged.source_pane_id, dragged.tab_id, pane_id, zone, window, cx);
                }))
        };

        // 5-zone cmux/iTerm/VSCode docking grid (Top / Bottom / Left / Center / Right)
        div()
            .absolute()
            .inset_0()
            .p(px(4.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                // Top 24%: Split Up
                make_zone(DockZone::Top, "top")
                    .w_full()
                    .h(relative(0.24)),
            )
            .child(
                // Middle 52%: Left 28% | Center 44% | Right 28%
                div()
                    .w_full()
                    .flex_1()
                    .flex()
                    .flex_row()
                    .gap(px(4.0))
                    .child(make_zone(DockZone::Left, "left").w(relative(0.28)).h_full())
                    .child(make_zone(DockZone::Center, "center").flex_1().h_full())
                    .child(make_zone(DockZone::Right, "right").w(relative(0.28)).h_full()),
            )
            .child(
                // Bottom 24%: Split Down
                make_zone(DockZone::Bottom, "bottom")
                    .w_full()
                    .h(relative(0.24)),
            )
    }
}
