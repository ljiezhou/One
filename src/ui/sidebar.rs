use std::path::{Path, PathBuf};

use gpui::{
    Context, CursorStyle, FontWeight, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, SharedString, Window, div, prelude::*, px,
};

use crate::model::{ProjectId, SessionId, TerminalId, WorkspaceData};
use crate::services::file_link::FileLinkTarget;
use crate::services::ai_conversations::AiSource;
use crate::ui::app_shell::{AppShell, ProjectAiState, project_matches_query};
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

#[derive(Clone, Debug)]
struct DraggedSession {
    project_id: ProjectId,
    session_id: SessionId,
    title: String,
}

struct DraggedSessionPreview {
    title: String,
    theme: Theme,
}

impl gpui::Render for DraggedSessionPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.0))
            .py(px(5.0))
            .rounded(px(7.0))
            .bg(self.theme.session_row_active)
            .border_1()
            .border_color(self.theme.accent)
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(self.theme.text_primary)
            .child(self.title.clone())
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

        let sidebar_query = self.sidebar_search_input.read(cx).text().trim().to_lowercase();
        let archived_matches: Vec<_> = if sidebar_query.is_empty() {
            Vec::new()
        } else {
            self.data
                .projects
                .iter()
                .filter(|p| p.archived && project_matches_query(p, &sidebar_query))
                .map(|p| {
                    let pid = p.id;
                    let name = p.name.clone();
                    let short_path = p.root_path.as_deref().map(short_display_path);
                    div()
                        .id(SharedString::from(format!("search-archived-{}", pid)))
                        .w_full()
                        .px(px(8.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(self.theme.project_group_bg)
                        .border_1()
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
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(self.theme.text_primary)
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .child(name),
                                )
                                .when_some(short_path, |el, sp| {
                                    el.child(
                                        div()
                                            .text_size(px(10.0))
                                            .text_color(self.theme.text_muted)
                                            .overflow_hidden()
                                            .whitespace_nowrap()
                                            .text_ellipsis()
                                            .child(sp),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("search-restore-{}", pid)))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(4.0))
                                .flex_shrink_0()
                                .bg(self.theme.accent)
                                .hover(|s| s.opacity(0.9))
                                .cursor(CursorStyle::PointingHand)
                                .text_size(px(10.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(0x0b0e14))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, _, window, cx| {
                                        cx.stop_propagation();
                                        shell.sidebar_search_input.update(cx, |i, cx| i.clear(cx));
                                        shell.restore_archived_project(pid, window, cx);
                                    }),
                                )
                                .child("恢复"),
                        )
                })
                .collect()
        };

        let project_views: Vec<_> = self
            .data
            .projects
            .iter()
            .enumerate()
            .filter(|(_, p)| !p.archived && project_matches_query(p, &sidebar_query))
            .map(|(project_idx, project)| {
                let project_id = project.id;
                let collapsed = project.collapsed;
                let project_muted = project.notifications_muted;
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
                let (ai_state, ai_count, ai_sample) = self.project_ai_state(project_id);
                let unread_completed_count = self.project_unread_completed_count(project_id);
                let (ai_state_fg, ai_state_bg) = match ai_state {
                    ProjectAiState::Attention => {
                        (self.theme.status_attention, rgba(0xf59e0b, 0.14))
                    }
                    ProjectAiState::Running => (self.theme.status_running, rgba(0x34d399, 0.14)),
                    ProjectAiState::Idle => (rgb(0x7aa2f7), rgba(0x7aa2f7, 0.14)),
                    ProjectAiState::NoAi => (self.theme.text_muted, self.theme.sidebar_bg),
                };
                let ai_state_label = match (ai_state, ai_sample) {
                    (ProjectAiState::NoAi, _) => ai_state.label().to_string(),
                    (_, Some(name)) if ai_count > 1 => {
                        format!("{} · {} 等 {} 个", ai_state.label(), name, ai_count)
                    }
                    (_, Some(name)) => format!("{} · {}", ai_state.label(), name),
                    (_, None) => ai_state.label().to_string(),
                };

                let session_items: Vec<_> = if collapsed {
                    Vec::new()
                } else {
                    project
                        .sessions
                        .iter()
                        .enumerate()
                        .map(|(session_idx, session)| {
                            let sid = session.id;
                            let is_active = active_session_id == Some(sid);
                            let is_renaming = renaming_target == Some(RenameTarget::Session(sid));
                            let (status, fg_proc) = self.session_status(sid);
                            let session_agents = self.session_agents(sid);
                            let is_unread_completed = self.session_has_unread_completed(sid);
                            let status_color = self.status_color(status);
                            let rel_time = WorkspaceData::format_relative_time(session.last_active_at);
                            let term_count = session.layout.terminal_count();
                            let pane_count = session.layout.pane_count();
                            let subtitle = if !session_agents.is_empty() {
                                status.label().to_string()
                            } else {
                                match fg_proc {
                                    Some(proc_name) => format!("{} · {}", status.label(), proc_name),
                                    None => status.label().to_string(),
                                }
                            };
                            let session_images: Vec<(TerminalId, PathBuf)> = session
                                .all_terminal_ids()
                                .into_iter()
                                .filter_map(|tid| {
                                    self.terminals
                                        .get(&tid)
                                        .map(|v| (tid, v.read(cx).pasted_images().to_vec()))
                                })
                                .flat_map(|(tid, imgs)| imgs.into_iter().map(move |p| (tid, p)))
                                .collect();
                            let badge_text = if pane_count > 1 {
                                format!("{}分屏/{}终端", pane_count, term_count)
                            } else if term_count > 1 {
                                format!("{}终端", term_count)
                            } else {
                                String::new()
                            };
                            let drag_session_title = session.title.clone();
                            let drag_session_theme = preview_theme.clone();

                            div()
                                .id(SharedString::from(format!("session-slot-{}", sid)))
                                .w_full()
                                .pt(px(2.0))
                                .drag_over::<DraggedSession>(move |style, dragged, _, _| {
                                    if dragged.project_id == project_id && dragged.session_id != sid
                                    {
                                        style.border_t_2().border_color(accent_color)
                                    } else {
                                        style
                                    }
                                })
                                .on_drop(cx.listener(
                                    move |shell, dragged: &DraggedSession, _, cx| {
                                        if dragged.project_id == project_id {
                                            shell.reorder_session(
                                                project_id,
                                                dragged.session_id,
                                                session_idx,
                                                cx,
                                            );
                                        }
                                    },
                                ))
                                .child(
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
                                    self.theme.session_row_bg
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
                                } else if is_unread_completed {
                                    rgba(0x22c55e, 0.58)
                                } else {
                                    self.theme.border
                                })
                                .when(!is_renaming, |el| {
                                    el.on_drag(
                                        DraggedSession {
                                            project_id,
                                            session_id: sid,
                                            title: drag_session_title,
                                        },
                                        move |dragged, _, _, cx| {
                                            let theme = drag_session_theme.clone();
                                            cx.new(|_| DraggedSessionPreview {
                                                title: dragged.title.clone(),
                                                theme,
                                            })
                                        },
                                    )
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, _, window, cx| {
                                        shell.select_session(sid, window, cx);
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
                                                .child(if is_unread_completed {
                                                    div()
                                                        .w(px(14.0))
                                                        .h(px(14.0))
                                                        .rounded(px(99.0))
                                                        .flex_shrink_0()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .bg(rgb(0x22c55e))
                                                        .text_size(px(9.5))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(rgb(0xffffff))
                                                        .child("✓")
                                                } else {
                                                    div()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded(px(99.0))
                                                        .flex_shrink_0()
                                                        .bg(status_color)
                                                })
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
                                                        .font_weight(if is_active || is_unread_completed {
                                                            FontWeight::SEMIBOLD
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(if is_active || is_unread_completed {
                                                            self.theme.text_primary
                                                        } else {
                                                            self.theme.text_secondary
                                                        })
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(
                                                                move |shell,
                                                                      ev: &MouseDownEvent,
                                                                      window,
                                                                      cx| {
                                                                    if ev.click_count == 2 {
                                                                        cx.stop_propagation();
                                                                        shell.start_rename(
                                                                            RenameTarget::Session(
                                                                                sid,
                                                                            ),
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    }
                                                                },
                                                            ),
                                                        )
                                                        .child(session.title.clone())
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .flex_shrink_0()
                                                .when(is_unread_completed, |el| {
                                                    el.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(99.0))
                                                            .bg(rgba(0x22c55e, 0.22))
                                                            .border_1()
                                                            .border_color(rgba(0x22c55e, 0.60))
                                                            .text_size(px(9.0))
                                                            .font_weight(FontWeight::BOLD)
                                                            .text_color(rgb(0x4ade80))
                                                            .child("✓ 未读"),
                                                    )
                                                })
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
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .whitespace_nowrap()
                                                        .text_size(px(11.0))
                                                        .text_color(self.theme.text_muted)
                                                        .child(subtitle),
                                                )
                                                .children(session_agents.into_iter().map(|spec| {
                                                    div()
                                                        .px(px(6.0))
                                                        .py(px(1.5))
                                                        .rounded(px(4.5))
                                                        .flex_shrink_0()
                                                        .bg(rgba(spec.color_hex, 0.24))
                                                        .border_1()
                                                        .border_color(rgba(spec.color_hex, 0.62))
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::BOLD)
                                                        .text_color(rgb(spec.color_hex))
                                                        .child(spec.label)
                                                })),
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
                                .when(!session_images.is_empty(), |el| {
                                    el.child(self.render_session_images(
                                        sid,
                                        session_images.clone(),
                                        cx,
                                    ))
                                })
                                )
                        })
                        .collect()
                };

                // Project Group Container (outer card wrapping both header and sessions; supports drag-and-drop reordering)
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
                        div()
                            .w_full()
                            .p(px(5.0))
                            .rounded(px(10.0))
                            .bg(self.theme.project_group_bg)
                            .border_1()
                            .border_color(self.theme.border)
                            .flex()
                            .flex_col()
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
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    shell.open_project_in_finder(project_id);
                                }),
                            )
                            .on_click(cx.listener(move |shell, _, _, cx| {
                                shell.toggle_project_collapse(project_id, cx);
                            }))
                            .child(
                                // Row 1: Dedicated full-width project title (never compressed by action buttons)
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .w_full()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .w(px(12.0))
                                            .flex_shrink_0()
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
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .whitespace_normal()
                                            .text_size(px(16.5))
                                            .line_height(px(21.0))
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(self.theme.text_primary)
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(
                                                    move |shell,
                                                          ev: &MouseDownEvent,
                                                          window,
                                                          cx| {
                                                        if ev.click_count == 2 {
                                                            cx.stop_propagation();
                                                            shell.start_rename(
                                                                RenameTarget::Project(project_id),
                                                                window,
                                                                cx,
                                                            );
                                                        }
                                                    },
                                                ),
                                            )
                                            .child(project_name)
                                    }),
                            )
                            .child(
                                // Row 2: AI status pill + small branch tag + short path
                                div()
                                    .pl(px(18.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .px(px(5.0))
                                            .rounded(px(3.0))
                                            .bg(ai_state_bg)
                                            .text_size(px(9.5))
                                            .text_color(ai_state_fg)
                                            .child(
                                                div()
                                                    .w(px(6.0))
                                                    .h(px(6.0))
                                                    .rounded(px(99.0))
                                                    .bg(ai_state_fg),
                                            )
                                            .child(ai_state_label),
                                    )
                                    .when(unread_completed_count > 0, |el| {
                                        el.child(
                                            div()
                                                .flex_shrink_0()
                                                .px(px(5.0))
                                                .rounded(px(99.0))
                                                .bg(rgba(0x22c55e, 0.22))
                                                .border_1()
                                                .border_color(rgba(0x22c55e, 0.58))
                                                .text_size(px(9.0))
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(rgb(0x4ade80))
                                                .child(format!("✓ {}", unread_completed_count)),
                                        )
                                    })
                                    .when_some(branch.clone(), |el, br| {
                                        el.child(
                                            div()
                                                .px(px(4.0))
                                                .rounded(px(3.0))
                                                .flex_shrink_0()
                                                .max_w(px(110.0))
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .bg(self.theme.git_branch_bg)
                                                .text_color(self.theme.git_branch_fg)
                                                .text_size(px(9.0))
                                                .child(format!("⎇ {}", br)),
                                        )
                                    })
                                    .when_some(short_path.clone(), |el, sp| {
                                        el.child(
                                            div()
                                                .id(SharedString::from(format!(
                                                    "open-proj-dir-{}",
                                                    project_id
                                                )))
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .cursor(CursorStyle::PointingHand)
                                                .text_size(px(10.5))
                                                .text_color(self.theme.text_muted)
                                                .hover(|s| s.text_color(self.theme.accent))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |shell, ev: &MouseDownEvent, _, cx| {
                                                        if ev.modifiers.platform {
                                                            cx.stop_propagation();
                                                            shell.open_project_in_finder(project_id);
                                                        }
                                                    }),
                                                )
                                                .child(sp),
                                        )
                                    }),
                            )
                            .child(
                                // Row 3: Compact action bar (never competes with project title width)
                                div()
                                    .pl(px(18.0))
                                    .pt(px(2.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .when(collapsed, |el| {
                                                el.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(99.0))
                                                        .bg(self.theme.sidebar_bg)
                                                        .text_size(px(10.0))
                                                        .text_color(self.theme.text_muted)
                                                        .child(format!("{} 会话", session_count)),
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
                                                                shell.open_history_modal(
                                                                    project_id, cx,
                                                                );
                                                            }),
                                                        )
                                                        .child(format!("历史 {}", history_total)),
                                                )
                                            })
                                            .child({
                                                let tree_open = self
                                                    .file_tree
                                                    .as_ref()
                                                    .is_some_and(|ft| {
                                                        ft.read(cx).project_id == project_id
                                                    });
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "files-btn-{}",
                                                        project_id
                                                    )))
                                                    .h(px(20.0))
                                                    .px(px(6.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .bg(if tree_open {
                                                        self.theme.accent_soft
                                                    } else {
                                                        self.theme.sidebar_bg
                                                    })
                                                    .text_size(px(10.5))
                                                    .text_color(if tree_open {
                                                        self.theme.accent
                                                    } else {
                                                        self.theme.text_secondary
                                                    })
                                                    .hover(|s| {
                                                        s.bg(self.theme.accent_soft)
                                                            .text_color(self.theme.accent)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |shell, _, window, cx| {
                                                            cx.stop_propagation();
                                                            shell.toggle_file_tree(
                                                                project_id, window, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("文件")
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(2.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "mute-proj-{}",
                                                        project_id
                                                    )))
                                                    .w(px(20.0))
                                                    .h(px(20.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(10.5))
                                                    .bg(if project_muted {
                                                        rgba(0xf59e0b, 0.16)
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .text_color(if project_muted {
                                                        self.theme.status_attention
                                                    } else {
                                                        self.theme.text_muted
                                                    })
                                                    .hover(|s| {
                                                        s.bg(self.theme.sidebar_bg)
                                                            .text_color(self.theme.text_primary)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |shell, _, _, cx| {
                                                            cx.stop_propagation();
                                                            shell.toggle_project_mute(
                                                                project_id, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child(if project_muted { "🔕" } else { "🔔" }),
                                            )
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
                                            .child(
                                                div()
                                                    .id(SharedString::from(format!(
                                                        "archive-proj-{}",
                                                        project_id
                                                    )))
                                                    .h(px(20.0))
                                                    .px(px(5.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .text_size(px(10.0))
                                                    .text_color(self.theme.text_muted)
                                                    .hover(|s| {
                                                        s.bg(self.theme.sidebar_bg)
                                                            .text_color(self.theme.text_primary)
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |shell, _, window, cx| {
                                                            cx.stop_propagation();
                                                            shell.request_archive_project(
                                                                project_id, window, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child("隐藏"),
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
                            ),
                    )
                    .when(!collapsed, |el| {
                        el.child(
                            div()
                                .mt(px(5.0))
                                .pl(px(4.0))
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .children(session_items)
                                .when(session_count > 1, |el| {
                                    el.child(
                                        div()
                                            .id(SharedString::from(format!(
                                                "session-drop-end-{}",
                                                project_id
                                            )))
                                            .w_full()
                                            .h(px(8.0))
                                            .drag_over::<DraggedSession>(
                                                move |style, dragged, _, _| {
                                                    if dragged.project_id == project_id {
                                                        style
                                                            .border_t_2()
                                                            .border_color(accent_color)
                                                    } else {
                                                        style
                                                    }
                                                },
                                            )
                                            .on_drop(cx.listener(
                                                move |shell, dragged: &DraggedSession, _, cx| {
                                                    if dragged.project_id == project_id {
                                                        shell.reorder_session(
                                                            project_id,
                                                            dragged.session_id,
                                                            session_count,
                                                            cx,
                                                        );
                                                    }
                                                },
                                            )),
                                    )
                                }),
                        )
                    })
                    )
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
                    .px(px(8.0))
                    .py(px(6.0))
                    .border_b_1()
                    .border_color(self.theme.border)
                    .child(self.sidebar_search_input.clone()),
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
                    .when(!archived_matches.is_empty(), |el| {
                        let count = archived_matches.len();
                        el.child(
                            div()
                                .mt(px(4.0))
                                .mb(px(6.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(px(10.5))
                                        .text_color(self.theme.text_muted)
                                        .child(format!("已隐藏匹配 ({})", count)),
                                )
                                .children(archived_matches),
                        )
                    })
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
            .child({
                let archived_count = self.data.archived_project_count();
                let any_archived_ai = self
                    .data
                    .projects
                    .iter()
                    .filter(|p| p.archived)
                    .any(|p| self.project_ai_state(p.id).1 > 0);
                div().when(archived_count > 0, |el| {
                    el.px(px(10.0))
                        .py(px(6.0))
                        .border_t_1()
                        .border_color(self.theme.border)
                        .child(
                            div()
                                .id("open-archived-projects-btn")
                                .w_full()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(6.0))
                                .bg(self.theme.project_row_bg)
                                .hover(|s| s.bg(self.theme.project_row_hover))
                                .cursor(CursorStyle::PointingHand)
                                .flex()
                                .items_center()
                                .justify_between()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|shell, _, window, cx| {
                                        cx.stop_propagation();
                                        shell.open_archived_projects_modal(window, cx);
                                    }),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .when(any_archived_ai, |row| {
                                            row.child(
                                                div()
                                                    .w(px(6.0))
                                                    .h(px(6.0))
                                                    .rounded(px(99.0))
                                                    .bg(self.theme.status_running),
                                            )
                                        })
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(self.theme.text_secondary)
                                                .child(format!("已隐藏项目 ({})", archived_count)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(10.0))
                                        .text_color(self.theme.accent)
                                        .child("管理 / 恢复"),
                                ),
                        )
                })
            })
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
                            .id("toggle-notify-complete")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .cursor(CursorStyle::PointingHand)
                            .bg(if self.data.notify_on_complete {
                                self.theme.accent_soft
                            } else {
                                self.theme.project_row_bg
                            })
                            .text_color(if self.data.notify_on_complete {
                                self.theme.accent
                            } else {
                                self.theme.text_muted
                            })
                            .hover(|s| s.bg(self.theme.project_row_hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|shell, _, _, cx| {
                                    shell.toggle_notify_on_complete(cx);
                                }),
                            )
                            .child(if self.data.notify_on_complete {
                                "通知: 开"
                            } else {
                                "通知: 关"
                            }),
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
            .occlude()
            .bg(rgba(0x000000, 0.56))
            .flex()
            .items_center()
            .justify_center()
            .on_scroll(|_, _, cx| cx.stop_propagation())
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
                            .child("点击 Codex / AGY 对话会优先复用当前选中分屏的空闲终端，无空闲终端时再新开标签；客户端对话仅供查看。"),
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

impl AppShell {
    /// Collapsible list of images pasted / dropped into this session's terminals.
    /// Collapsed by default (`▸ 图片 (N)`) so long sessions stay tidy; clicking a row previews it on the right.
    fn render_session_images(
        &self,
        session_id: SessionId,
        images: Vec<(TerminalId, PathBuf)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let count = images.len();
        let expanded = self.expanded_image_sessions.contains(&session_id);
        let rows: Vec<_> = if expanded {
            images
                .into_iter()
                .enumerate()
                .map(|(idx, (tid, path))| {
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("image")
                    .to_string();
                let path_open = path.clone();
                let path_remove = path.clone();
                div()
                    .id(SharedString::from(format!("sess-img-{}-{}", session_id, idx)))
                    .w_full()
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.bg(self.theme.project_row_hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, window, cx| {
                            cx.stop_propagation();
                            if shell.data.active_session_id != Some(session_id) {
                                shell.select_session(session_id, window, cx);
                            }
                            shell.open_file_in_preview_pane(
                                FileLinkTarget {
                                    path: path_open.clone(),
                                    line_start: None,
                                    line_end: None,
                                },
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .text_size(px(10.5))
                            .text_color(self.theme.text_secondary)
                            .child(format!("[Image #{}] {}", idx + 1, name)),
                    )
                    .child(
                        div()
                            .id(SharedString::from(format!("sess-img-x-{}-{}", session_id, idx)))
                            .px(px(3.0))
                            .rounded(px(3.0))
                            .flex_shrink_0()
                            .text_size(px(10.5))
                            .text_color(self.theme.text_muted)
                            .hover(|s| s.text_color(self.theme.danger))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |shell, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(view) = shell.terminals.get(&tid).cloned() {
                                        view.update(cx, |v, cx| {
                                            v.remove_pasted_image(&path_remove, cx)
                                        });
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("×"),
                    )
            })
            .collect()
        } else {
            Vec::new()
        };

        div()
            .mt(px(5.0))
            .ml(px(12.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .id(SharedString::from(format!("sess-img-toggle-{}", session_id)))
                    .px(px(5.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .cursor(CursorStyle::PointingHand)
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(10.5))
                    .text_color(self.theme.text_muted)
                    .hover(|s| {
                        s.bg(self.theme.project_row_hover)
                            .text_color(self.theme.text_primary)
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |shell, _, _, cx| {
                            cx.stop_propagation();
                            shell.toggle_session_images_expanded(session_id, cx);
                        }),
                    )
                    .child(if expanded { "▾" } else { "▸" })
                    .child(format!("图片 ({})", count)),
            )
            .when(expanded, |el| {
                el.child(
                    div()
                        .pl(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(1.0))
                        .children(rows),
                )
            })
    }

    /// Confirmation modal when hiding/archiving a project that still has running AI conversations.
    pub(crate) fn render_archive_confirm_modal(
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
            .unwrap_or_else(|| "该项目".to_string());
        let ai_names = self.project_ai_process_names(project_id);
        let ai_count = ai_names.len();
        let detail = if ai_names.is_empty() {
            "该项目当前有运行中的 AI 对话，隐藏时是否关闭所有 AI 对话与终端进程？".to_string()
        } else {
            format!(
                "该项目当前有 {} 个 AI 对话（{}）。隐藏项目时，是否全部关闭并释放对应终端进程？（项目与会话记录会保留，随时可恢复）",
                ai_count,
                ai_names.join("、")
            )
        };

        div()
            .id("archive-confirm-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(rgba(0x000000, 0.56))
            .flex()
            .items_center()
            .justify_center()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    shell.pending_archive_project = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("archive-confirm-card")
                    .w(px(460.0))
                    .p(px(18.0))
                    .rounded(px(10.0))
                    .bg(self.theme.sidebar_bg)
                    .border_1()
                    .border_color(self.theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .text_size(px(14.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(self.theme.text_primary)
                            .child(format!("隐藏项目「{}」", project_name)),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .line_height(px(18.0))
                            .text_color(self.theme.text_secondary)
                            .child(detail),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(8.0))
                            .pt(px(4.0))
                            .child(
                                div()
                                    .id("archive-confirm-cancel")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(self.theme.project_row_bg)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(12.0))
                                    .text_color(self.theme.text_secondary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|shell, _, _, cx| {
                                            cx.stop_propagation();
                                            shell.pending_archive_project = None;
                                            cx.notify();
                                        }),
                                    )
                                    .child("取消"),
                            )
                            .child(
                                div()
                                    .id("archive-confirm-keep")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(self.theme.project_row_bg)
                                    .border_1()
                                    .border_color(self.theme.border)
                                    .hover(|s| s.bg(self.theme.project_row_hover))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(12.0))
                                    .text_color(self.theme.text_primary)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.confirm_archive_project(
                                                project_id, false, window, cx,
                                            );
                                        }),
                                    )
                                    .child("保留后台运行并隐藏"),
                            )
                            .child(
                                div()
                                    .id("archive-confirm-close-all")
                                    .px(px(12.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(self.theme.danger)
                                    .hover(|s| s.opacity(0.9))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(0x0b0e14))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.confirm_archive_project(
                                                project_id, true, window, cx,
                                            );
                                        }),
                                    )
                                    .child("关闭全部 AI 并隐藏"),
                            ),
                    ),
            )
    }

    /// Centered modal listing all archived/hidden projects with 1-click restore.
    pub(crate) fn render_archived_projects_modal(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let query = self.archived_search_input.read(cx).text().trim().to_lowercase();
        let rows: Vec<_> = self
            .data
            .projects
            .iter()
            .filter(|p| p.archived && project_matches_query(p, &query))
            .map(|p| {
                let pid = p.id;
                let name = p.name.clone();
                let short_path = p.root_path.as_deref().map(short_display_path);
                let (ai_state, ai_count, ai_sample) = self.project_ai_state(pid);
                let ai_label = match (ai_state, ai_sample) {
                    (ProjectAiState::NoAi, _) => None,
                    (_, Some(proc_name)) if ai_count > 1 => {
                        Some(format!("{} · {} 等 {} 个", ai_state.label(), proc_name, ai_count))
                    }
                    (_, Some(proc_name)) => Some(format!("{} · {}", ai_state.label(), proc_name)),
                    (_, None) => Some(ai_state.label().to_string()),
                };
                let ai_fg = match ai_state {
                    ProjectAiState::Attention => self.theme.status_attention,
                    ProjectAiState::Running => self.theme.status_running,
                    ProjectAiState::Idle => rgb(0x7aa2f7),
                    ProjectAiState::NoAi => self.theme.text_muted,
                };
                let can_delete = self.data.projects.len() > 1;

                div()
                    .id(SharedString::from(format!("archived-item-{}", pid)))
                    .w_full()
                    .px(px(10.0))
                    .py(px(9.0))
                    .rounded(px(7.0))
                    .bg(self.theme.project_row_bg)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(13.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(self.theme.text_primary)
                                            .child(name),
                                    )
                                    .when_some(ai_label, |el, lbl| {
                                        el.child(
                                            div()
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(3.0))
                                                .bg(self.theme.sidebar_bg)
                                                .text_size(px(10.0))
                                                .text_color(ai_fg)
                                                .child(lbl),
                                        )
                                    }),
                            )
                            .when_some(short_path, |el, sp| {
                                el.child(
                                    div()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(px(10.5))
                                        .text_color(self.theme.text_muted)
                                        .child(sp),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .flex_shrink_0()
                            .when(ai_count > 0, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("archived-kill-ai-{}", pid)))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(5.0))
                                        .bg(self.theme.sidebar_bg)
                                        .hover(|s| s.text_color(self.theme.danger))
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(px(11.0))
                                        .text_color(self.theme.text_muted)
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |shell, _, _, cx| {
                                                cx.stop_propagation();
                                                shell.close_project_terminals(pid);
                                                cx.notify();
                                            }),
                                        )
                                        .child("关闭 AI"),
                                )
                            })
                            .child(
                                div()
                                    .id(SharedString::from(format!("archived-restore-{}", pid)))
                                    .px(px(10.0))
                                    .py(px(5.0))
                                    .rounded(px(5.0))
                                    .bg(self.theme.accent)
                                    .hover(|s| s.opacity(0.9))
                                    .cursor(CursorStyle::PointingHand)
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(0x0b0e14))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |shell, _, window, cx| {
                                            cx.stop_propagation();
                                            shell.restore_archived_project(pid, window, cx);
                                        }),
                                    )
                                    .child("恢复"),
                            )
                            .when(can_delete, |el| {
                                el.child(
                                    div()
                                        .id(SharedString::from(format!("archived-del-{}", pid)))
                                        .w(px(22.0))
                                        .h(px(22.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor(CursorStyle::PointingHand)
                                        .text_size(px(12.0))
                                        .text_color(self.theme.text_muted)
                                        .hover(|s| {
                                            s.bg(self.theme.sidebar_bg)
                                                .text_color(self.theme.danger)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |shell, _, window, cx| {
                                                cx.stop_propagation();
                                                shell.remove_project(pid, window, cx);
                                                if shell.data.archived_project_count() == 0 {
                                                    shell.archived_projects_modal = false;
                                                    cx.notify();
                                                }
                                            }),
                                        )
                                        .child("×"),
                                )
                            }),
                    )
            })
            .collect();

        div()
            .id("archived-modal-overlay")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .bg(rgba(0x000000, 0.56))
            .flex()
            .items_center()
            .justify_center()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| {
                    shell.archived_projects_modal = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("archived-modal-card")
                    .w(px(500.0))
                    .max_h(px(520.0))
                    .p(px(16.0))
                    .rounded(px(10.0))
                    .bg(self.theme.sidebar_bg)
                    .border_1()
                    .border_color(self.theme.border)
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.theme.text_primary)
                                    .child(format!(
                                        "已隐藏项目 ({})",
                                        self.data.archived_project_count()
                                    )),
                            )
                            .child(
                                div()
                                    .id("archived-modal-close")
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
                                            shell.archived_projects_modal = false;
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
                            .child("点击「恢复」可将项目重新显示回左侧列表，会话与布局结构均完整保留。"),
                    )
                    .child(self.archived_search_input.clone())
                    .child(
                        div()
                            .id("archived-modal-list")
                            .flex_1()
                            .min_h(px(0.0))
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .when(rows.is_empty(), |el| {
                                el.child(
                                    div()
                                        .py(px(20.0))
                                        .text_size(px(12.0))
                                        .text_color(self.theme.text_muted)
                                        .child("暂无已隐藏项目"),
                                )
                            })
                            .children(rows),
                    ),
            )
    }
}
