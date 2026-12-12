use std::path::Path;

use gpui::{
    ClickEvent, Context, CursorStyle, FontWeight, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, SharedString, Window, div, prelude::*, px,
};

use crate::model::{ProjectId, WorkspaceData};
use crate::services::ai_conversations::AiSource;
use crate::ui::app_shell::AppShell;
use crate::ui::rename_input::RenameTarget;
use crate::ui::theme::{Theme, rgb, rgba};

#[derive(Clone, Debug)]
struct DraggedProject {
    id: ProjectId,
    name: String,
}

struct DraggedProjectPreview {
    name: String,
    theme: Theme,
}

impl gpui::Render for DraggedProjectPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(7.0))
            .bg(self.theme.session_row_active)
            .border_1()
            .border_color(self.theme.accent)
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(self.theme.text_primary)
            .child(self.name.clone())
    }
}

fn short_display_path(path: &Path) -> String {
    if let Some(home) = dirs::home_dir() {
        if let Ok(stripped) = path.strip_prefix(&home) {
            let s = stripped.to_string_lossy();
            return if s.is_empty() {
                "~".to_string()
            } else {
                format!("~/{}", s)
            };
        }
    }
    path.to_string_lossy().to_string()
}

impl AppShell {
    pub(crate) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_session_id = self.data.active_session_id;
        let can_delete_project = self.data.projects.len() > 1;
        let renaming_target = self
            .rename_input
            .as_ref()
            .map(|input| input.read(cx).target);

        let project_count = self.data.projects.len();
        let accent_color = self.theme.accent;
        let preview_theme = self.theme.clone();

        let project_views: Vec<_> = self
            .data
            .projects
            .iter()
            .enumerate()
            .map(|(project_idx, project)| {
                let project_id = project.id;
                let collapsed = project.collapsed;
                let project_name = project.name.clone();
                let drag_name = project_name.clone();
                let drag_theme = preview_theme.clone();
                let short_path = project.root_path.as_deref().map(short_display_path);
                let has_bound_path = project.root_path.is_some();
                let branch = self.git_branches.get(&project_id).cloned().flatten();
                let session_count = project.sessions.len();
                let is_renaming_project = renaming_target == Some(RenameTarget::Project(project_id));
                let history_total = self
                    .ai_summaries
                    .get(&project_id)
                    .map(|s| s.total())
                    .unwrap_or(0);

                let session_items: Vec<_> = if collapsed {
                    Vec::new()
                } else {
                    project
                        .sessions
                        .iter()
                        .map(|session| {
                            let sid = session.id;
                            let is_active = active_session_id == Some(sid);
                            let is_renaming = renaming_target == Some(RenameTarget::Session(sid));
                            let (status, fg_proc) = self.session_status(sid);
                            let status_color = self.status_color(status);
                            let rel_time = WorkspaceData::format_relative_time(session.last_active_at);
                            let term_count = session.layout.terminal_count();
                            let pane_count = session.layout.pane_count();
                            let subtitle = match fg_proc {
                                Some(proc_name) => format!("{} · {}", status.label(), proc_name),
                                None => status.label().to_string(),
                            };
                            let badge_text = if pane_count > 1 {
                                format!("{}分屏/{}终端", pane_count, term_count)
                            } else if term_count > 1 {
                                format!("{}终端", term_count)
                            } else {
                                String::new()
                            };

                            div()
                                .id(SharedString::from(format!("session-{}", sid)))
                                .group("session-card")
                                .relative()
                                .w_full()
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(7.0))
                                .cursor(CursorStyle::PointingHand)
                                .bg(if is_active {
                                    self.theme.session_row_active
                                } else {
                                    self.theme.sidebar_bg
                                })
                                .hover(|s| {
                                    if is_active {
                                        s
                                    } else {
                                        s.bg(self.theme.session_row_hover)
                                    }
                                })
                                .border_1()
                                .border_color(if is_active {
                                    self.theme.border_focused
                                } else {
                                    self.theme.sidebar_bg
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, ev: &MouseDownEvent, window, cx| {
                                        if ev.click_count == 2 {
                                            shell.start_rename(
                                                RenameTarget::Session(sid),
                                                window,
                                                cx,
                                            );
                                        } else {
                                            shell.select_session(sid, window, cx);
                                        }
                                    }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(7.0))
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .child(
                                                    div()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded(px(99.0))
                                                        .flex_shrink_0()
                                                        .bg(status_color),
                                                )
                                                .child(if is_renaming {
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .when_some(
                                                            self.rename_input.clone(),
                                                            |el, inp| el.child(inp),
                                                        )
                                                } else {
                                                    div()
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .overflow_hidden()
                                                        .whitespace_nowrap()
                                                        .text_ellipsis()
                                                        .text_size(px(11.5))
                                                        .font_weight(if is_active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if is_active {
                                                            self.theme.text_primary
                                                        } else {
                                                            self.theme.text_secondary
                                                        })
                                                        .child(session.title.clone())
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
                                                        .text_size(px(10.5))
                                                        .text_color(self.theme.text_muted)
                                                        .child(rel_time),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "rename-btn-{}",
                                                            sid
                                                        )))
                                                        .px(px(3.0))
                                                        .rounded(px(3.0))
                                                        .text_size(px(10.5))
                                                        .text_color(self.theme.text_muted)
                                                        .hover(|s| {
                                                            s.bg(self.theme.project_row_hover)
                                                                .text_color(self.theme.text_primary)
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |shell, _, window, cx| {
                                                                cx.stop_propagation();
                                                                shell.start_rename(
                                                                    RenameTarget::Session(sid),
                                                                    window,
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .child("✎"),
                                                )
                                                .child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "close-sess-{}",
                                                            sid
                                                        )))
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
                                                                shell.remove_session(
                                                                    sid, window, cx,
                                                                );
                                                            }),
                                                        )
                                                        .child("×"),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .mt(px(4.0))
                                        .pl(px(14.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .text_size(px(11.0))
                                                .text_color(self.theme.text_muted)
                                                .child(subtitle),
                                        )
                                        .when(!badge_text.is_empty(), |el| {
                                            el.child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(self.theme.project_row_bg)
                                                    .text_size(px(10.0))
                                                    .text_color(self.theme.text_secondary)
                                                    .flex_shrink_0()
                                                    .child(badge_text),
                                            )
                                        }),
                                )
                        })
                        .collect()
                };

                // Project Group Container (supports drag-and-drop reordering, never auto-sorts)
                div()
                    .id(SharedString::from(format!("project-group-{}", project_id)))
                    .w_full()
                    .mb(px(8.0))
                    .pt(px(2.0))
                    .flex()
                    .flex_col()
                    .drag_over::<DraggedProject>(move |style, dragged, _, _| {
                        if dragged.id != project_id {
                            style.border_t_2().border_color(accent_color)
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |shell, dragged: &DraggedProject, _, cx| {
                        shell.reorder_project(dragged.id, project_idx, cx);
                    }))
                    .child(
                        // Project Header Row (draggable!)
                        div()
                            .id(SharedString::from(format!("project-hdr-{}", project_id)))
                            .w_full()
                            .px(px(8.0))
                            .py(px(7.0))
                            .rounded(px(7.0))
                            .bg(self.theme.project_row_bg)
                            .hover(|s| s.bg(self.theme.project_row_hover))
                            .cursor(CursorStyle::PointingHand)
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .on_drag(
                                DraggedProject {
                                    id: project_id,
                                    name: drag_name,
                                },
                                move |dragged, _, _, cx| {
                                    let theme = drag_theme.clone();
                                    cx.new(|_| DraggedProjectPreview {
                                        name: dragged.name.clone(),
                                        theme,
                                    })
                                },
                            )
                            .on_click(cx.listener(move |shell, ev: &ClickEvent, window, cx| {
                                if ev.click_count() == 2 {
                                    shell.start_rename(
                                        RenameTarget::Project(project_id),
                                        window,
                                        cx,
                                    );
                                } else {
                                    shell.toggle_project_collapse(project_id, cx);
                                }
                            }))
                            .child(
                                div()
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
                                                    .w(px(12.0))
                                                    .text_size(px(11.0))
                                                    .text_color(self.theme.text_muted)
                                                    .child(if collapsed { "▸" } else { "▾" }),
                                            )
                                            .child(if is_renaming_project {
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .when_some(
                                                        self.rename_input.clone(),
                                                        |el, inp| el.child(inp),
                                                    )
                                            } else {
                                                div()
                                                    .overflow_hidden()
                                                    .whitespace_nowrap()
                                                    .text_ellipsis()
                                                    .text_size(px(14.5))
                                                    .font_weight(FontWeight::BOLD)
                                                    .text_color(self.theme.text_primary)
                                                    .child(project_name)
                                            })
                                            .when(!is_renaming_project, |el| {
                                                el.when_some(branch, |el, br| {
                                                    el.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(self.theme.git_branch_bg)
                                                            .text_color(self.theme.git_branch_fg)
                                                            .text_size(px(10.0))
                                                            .flex_shrink_0()
                                                            .child(br),
                                                    )
                                                })
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.0))
                                            .flex_shrink_0()
                                            .when(collapsed, |el| {
                                                el.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(99.0))
                                                        .bg(self.theme.sidebar_bg)
                                                        .text_size(px(10.0))
                                                        .text_color(self.theme.text_muted)
                                                        .child(format!("{}", session_count)),
                                                )
                                            })
                                            .when(history_total > 0, |el| {
                                                el.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "history-btn-{}",
                                                            project_id
                                                        )))
                                                        .h(px(20.0))
                                                        .px(px(6.0))
                                                        .mr(px(2.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(3.0))
                                                        .bg(self.theme.sidebar_bg)
                                                        .text_size(px(10.5))
                                                        .text_color(self.theme.text_secondary)
                                                        .hover(|s| {
                                                            s.bg(self.theme.accent_soft)
                                                                .text_color(self.theme.accent)
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |shell, _, _, cx| {
                                                                cx.stop_propagation();
                                                                shell.open_history_modal(project_id, cx);
                                                            }),
                                                        )
                                                        .child(format!("历史 {}", history_total)),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "bind-dir-{}",
                                                        project_id
                                                    )))
                                                    .w(px(20.0))
                                                    .h(px(20.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(10.5))
                                                    .text_color(if has_bound_path {
                                                        self.theme.text_secondary
                                                    } else {
                                                        self.theme.text_muted
                                                    })
                                                    .hover(|s| {
                                                        s.bg(self.theme.sidebar_bg)
                                                            .text_color(self.theme.accent)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |shell, _, window, cx| {
                                                            cx.stop_propagation();
                                                            shell.open_bind_project_dir_picker(
                                                                project_id, window, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("📁"),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "rename-proj-{}",
                                                        project_id
                                                    )))
                                                    .w(px(20.0))
                                                    .h(px(20.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(10.5))
                                                    .text_color(self.theme.text_muted)
                                                    .hover(|s| {
                                                        s.bg(self.theme.sidebar_bg)
                                                            .text_color(self.theme.text_primary)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |shell, _, window, cx| {
                                                            cx.stop_propagation();
                                                            shell.start_rename(
                                                                RenameTarget::Project(project_id),
                                                                window,
                                                                cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("✎"),
                                            )
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "add-sess-{}",
                                                        project_id
                                                    )))
                                                    .w(px(20.0))
                                                    .h(px(20.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(13.0))
                                                    .text_color(self.theme.text_secondary)
                                                    .hover(|s| {
                                                        s.bg(self.theme.accent_soft)
                                                            .text_color(self.theme.accent)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |shell, _, window, cx| {
                                                            cx.stop_propagation();
                                                            shell.create_session(
                                                                project_id, window, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("+"),
                                            )
                                            .when(can_delete_project, |el| {
                                                el.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "del-proj-{}",
                                                            project_id
                                                        )))
                                                        .w(px(20.0))
                                                        .h(px(20.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .text_size(px(12.0))
                                                        .text_color(self.theme.text_muted)
                                                        .hover(|s| {
                                                            s.bg(self.theme.sidebar_bg)
                                                                .text_color(self.theme.danger)
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(
                                                                move |shell, _, window, cx| {
                                                                    cx.stop_propagation();
                                                                    shell.remove_project(
                                                                        project_id, window, cx,
                                                                    );
                                                                },
                                                            ),
                                                        )
                                                        .child("×"),
                                                )
                                            }),
                                    ),
                            )
                            .when_some(short_path, |el, sp| {
                                el.child(
                                    div()
                                        .pl(px(18.0))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(10.5))
                                        .text_color(self.theme.text_muted)
                                        .child(sp),
                                )
                            })
                    )
                    .when(!collapsed, |el| {
                        el.child(
                            div()
                                .mt(px(4.0))
                                .ml(px(10.0))
                                .pl(px(8.0))
                                .border_l_1()
                                .border_color(self.theme.border)
                                .flex()
                                .flex_col()
                                .gap(px(3.0))
                                .children(session_items),
                        )
                    })
            })
            .collect();

        div()
            .size_full()
            .bg(self.theme.sidebar_bg)
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(self.theme.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.theme.text_secondary)
                            .child("项目与会话"),
                    )
                    .child(
                        div()
                            .id("add-project-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(6.0))
                            .bg(self.theme.accent_soft)
                            .hover(|s| s.bg(self.theme.project_row_hover))
                            .cursor(CursorStyle::PointingHand)
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(self.theme.accent)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|shell, _, window, cx| {
                                    shell.create_blank_project_and_rename(window, cx);
                                }),
                            )
                            .child("+ 新建项目"),
                    ),
            )
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .px(px(8.0))
                    .py(px(8.0))
                    .children(project_views)
                    .child(
                        // Bottom drop slot so any project can be dragged to the very end of the list
                        div()
                            .id("project-drop-end")
                            .w_full()
                            .h(px(32.0))
                            .drag_over::<DraggedProject>(move |style, _, _, _| {
                                style.border_t_2().border_color(accent_color)
                            })
                            .on_drop(cx.listener(move |shell, dragged: &DraggedProject, _, cx| {
                                shell.reorder_project(dragged.id, project_count, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .px(px(10.0))
                    .py(px(7.0))
                    .border_t_1()
                    .border_color(self.theme.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(4.0))
                    .text_size(px(10.0))
                    .text_color(self.theme.text_muted)
                    .child(
                        div()
                            .id("toggle-link-mode")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .cursor(CursorStyle::PointingHand)
                            .bg(self.theme.project_row_bg)
                            .text_color(self.theme.text_secondary)
                            .hover(|s| s.bg(self.theme.project_row_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|shell, _, _, cx| {
                                    shell.cycle_link_open_mode(cx);
                                }),
                            )
                            .child(self.data.link_open_mode.label()),
                    )
                    .child(
                        div()
                            .id("toggle-auto-archive")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .cursor(CursorStyle::PointingHand)
                            .bg(if self.data.auto_archive {
                                self.theme.accent_soft
                            } else {
                                self.theme.project_row_bg
                            })
                            .text_color(if self.data.auto_archive {
                                self.theme.accent
                            } else {
                                self.theme.text_muted
                            })
                            .hover(|s| s.bg(self.theme.project_row_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|shell, _, _, cx| {
                                    shell.toggle_auto_archive(cx);
                                }),
                            )
                            .child(if self.data.auto_archive {
                                "自动归档: 开"
                            } else {
                                "自动归档: 关"
                            }),
                    ),
            )
    }
}

impl AppShell {
    /// Centered modal listing the project's historical Codex / AGY CLI / AGY client conversations.
    pub(crate) fn render_history_modal(
        &self,
        project_id: ProjectId,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let project_name = self
            .data
            .projects
            .iter()
            .find(|p| p.id == project_id)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let summary = self.ai_summaries.get(&project_id).cloned().unwrap_or_default();

        let rows: Vec<_> = summary
            .items
            .iter()
            .cloned()
            .map(|item| {
                let (badge_bg, badge_fg) = match item.source {
                    AiSource::Codex => (rgba(0x34d399, 0.15), rgb(0x34d399)),
                    AiSource::AgyCli => (rgba(0x6b8cff, 0.16), rgb(0x8db0ff)),
                    AiSource::AgyDesktop => (rgba(0xc084fc, 0.16), rgb(0xd8b4fe)),
                };
                let can_resume = item.source.resume_command(&item.id).is_some();
                let rel_time = WorkspaceData::format_relative_time(item.updated_at_secs);
                let item_id = item.id.clone();
                let item_title = item.title.clone();
                let source_label = item.source.short_label();
                let item_for_click = item.clone();

                div()
                    .id(SharedString::from(format!("history-item-{}", item_id)))
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .when(can_resume, |row| {
                        row.cursor(CursorStyle::PointingHand)
                            .hover(|s| s.bg(self.theme.session_row_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |shell, _, window, cx| {
                                    cx.stop_propagation();
                                    shell.history_modal = None;
                                    shell.open_ai_conversation_in_terminal(
                                        project_id,
                                        item_for_click.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                            )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_1()
                            .min_w(px(0.0))
                            .child(
                                div()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .flex_shrink_0()
                                    .bg(badge_bg)
                                    .text_color(badge_fg)
                                    .text_size(px(10.0))
                                    .child(source_label),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .text_ellipsis()
                                    .text_size(px(12.5))
                                    .text_color(if can_resume {
                                        self.theme.text_primary
                                    } else {
                                        self.theme.text_muted
                                    })
                                    .child(item_title),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(10.5))
                            .text_color(self.theme.text_muted)
                            .child(if can_resume {
                                rel_time
                            } else {
                                format!("{} · 仅客户端", rel_time)
                            }),
                    )
            })
            .collect();

        div()
            .id("history-modal-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x000000, 0.56))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    shell.history_modal = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("history-modal-card")
                    .w(px(560.0))
                    .max_h(px(560.0))
                    .p(px(16.0))
                    .rounded(px(12.0))
                    .bg(self.theme.sidebar_bg)
                    .border_1()
                    .border_color(self.theme.border_focused)
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(14.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.theme.text_primary)
                                            .child(format!("{} · 历史对话", project_name)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(self.theme.text_muted)
                                            .child(format!(
                                                "Codex {} · AGY {} · 客户端 {}",
                                                summary.codex_count,
                                                summary.agy_cli_count,
                                                summary.agy_desktop_count
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id("history-modal-close")
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(14.0))
                                    .text_color(self.theme.text_muted)
                                    .hover(|s| {
                                        s.bg(self.theme.project_row_hover)
                                            .text_color(self.theme.text_primary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.history_modal = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child("×"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(11.0))
                            .text_color(self.theme.text_muted)
                            .child("点击 Codex / AGY 对话会在当前项目新开终端标签并恢复；客户端对话仅供查看。"),
                    )
                    .child(
                        div()
                            .id("history-modal-list")
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .when(rows.is_empty(), |el| {
                                el.child(
                                    div()
                                        .py(px(20.0))
                                        .text_size(px(12.0))
                                        .text_color(self.theme.text_muted)
                                        .child("暂无历史对话"),
                                )
                            })
                            .children(rows),
                    ),
            )
    }
}
