use gpui::{
    AnyElement, Context, CursorStyle, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    SharedString, div, prelude::*, px,
};

use crate::model::{PaneId, SplitDirection, SplitNode};
use crate::ui::app_shell::{AppShell, DragState};

impl AppShell {
    pub(crate) fn render_workspace(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((_, session)) = self.data.active_session() else {
            return div()
                .size_full()
                .bg(self.theme.app_bg)
                .flex()
                .items_center()
                .justify_center()
                .text_color(self.theme.text_muted)
                .text_size(px(13.0))
                .child("点击左侧「+ 添加项目」开始使用 One")
                .into_any_element();
        };

        let layout = session.layout.clone();
        let focused_pane_id = session.focused_pane_id;
        let show_focus_ring = layout.pane_count() > 1;
        let has_right_side_panel = matches!(
            &layout,
            SplitNode::Split {
                direction: SplitDirection::Horizontal,
                second,
                ..
            } if matches!(second.as_ref(), SplitNode::Leaf(p) if p.tabs.iter().any(|t| t.is_side_panel()))
        );
        let file_tree_between = self.file_tree.is_some() && has_right_side_panel;
        let file_tree_trailing = if !has_right_side_panel {
            self.file_tree.clone()
        } else {
            None
        };

        div()
            .size_full()
            .p(px(4.0))
            .bg(self.theme.app_bg)
            .flex()
            .flex_row()
            .gap(px(4.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .h_full()
                    .overflow_hidden()
                    .child(self.render_split_node(
                        &layout,
                        focused_pane_id,
                        show_focus_ring,
                        file_tree_between,
                        cx,
                    )),
            )
            .when_some(file_tree_trailing, |el, ft| {
                let width = self.data.file_tree_width;
                el.child(
                    div()
                        .id("file-tree-resizer-left")
                        .w(px(5.0))
                        .h_full()
                        .flex_shrink_0()
                        .cursor(CursorStyle::ResizeLeftRight)
                        .flex()
                        .items_center()
                        .justify_center()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, ev: &MouseDownEvent, _, _| {
                                shell.drag_state = Some(DragState::FileTree {
                                    start_x: f32::from(ev.position.x),
                                    start_width: shell.data.file_tree_width,
                                    grow_left: true,
                                });
                            }),
                        )
                        .child(
                            div()
                                .w(px(1.5))
                                .h_full()
                                .bg(self.theme.divider)
                                .hover(|s| s.bg(self.theme.divider_hover)),
                        ),
                )
                .child(div().w(px(width)).h_full().flex_shrink_0().child(ft))
            })
            .into_any_element()
    }

    fn render_split_node(
        &self,
        node: &SplitNode,
        focused_pane_id: PaneId,
        show_focus_ring: bool,
        insert_file_tree: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match node {
            SplitNode::Leaf(pane) => {
                let is_focused = pane.id == focused_pane_id;
                self.render_pane(pane, is_focused, show_focus_ring, cx)
                    .into_any_element()
            }
            SplitNode::Split {
                id,
                direction,
                ratio,
                first,
                second,
            } => {
                let split_id = *id;
                let dir = *direction;
                let r1 = ratio.clamp(0.12, 0.88);
                let r2 = 1.0 - r1;

                let first_el =
                    self.render_split_node(first, focused_pane_id, show_focus_ring, false, cx);
                let second_el =
                    self.render_split_node(second, focused_pane_id, show_focus_ring, false, cx);
                let middle_tree = if insert_file_tree && dir == SplitDirection::Horizontal {
                    self.file_tree.clone()
                } else {
                    None
                };

                match dir {
                    SplitDirection::Horizontal => div()
                        .size_full()
                        .flex()
                        .flex_row()
                        .min_w(px(0.0))
                        .min_h(px(0.0))
                        .child(
                            div()
                                .flex_grow(r1)
                                .flex_shrink(1.0)
                                .flex_basis(px(0.0))
                                .min_w(px(0.0))
                                .h_full()
                                .overflow_hidden()
                                .child(first_el),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("split-div-{}", split_id)))
                                .w(px(5.0))
                                .h_full()
                                .flex_shrink_0()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, ev: &MouseDownEvent, _, _| {
                                        let extent = shell.compute_split_extent(split_id);
                                        shell.drag_state = Some(DragState::Split {
                                            split_id,
                                            direction: SplitDirection::Horizontal,
                                            start_pos: f32::from(ev.position.x),
                                            start_ratio: r1,
                                            container_extent: extent,
                                        });
                                    }),
                                )
                                .child(
                                    div()
                                        .w(px(1.5))
                                        .h_full()
                                        .bg(self.theme.divider)
                                        .hover(|s| s.bg(self.theme.divider_hover)),
                                ),
                        )
                        .when_some(middle_tree, |el, ft| {
                            let width = self.data.file_tree_width;
                            el.child(div().w(px(width)).h_full().flex_shrink_0().child(ft))
                                .child(
                                    div()
                                        .id("file-tree-resizer-right")
                                        .w(px(5.0))
                                        .h_full()
                                        .flex_shrink_0()
                                        .cursor(CursorStyle::ResizeLeftRight)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |shell, ev: &MouseDownEvent, _, _| {
                                                shell.drag_state = Some(DragState::FileTree {
                                                    start_x: f32::from(ev.position.x),
                                                    start_width: shell.data.file_tree_width,
                                                    grow_left: false,
                                                });
                                            }),
                                        )
                                        .child(
                                            div()
                                                .w(px(1.5))
                                                .h_full()
                                                .bg(self.theme.divider)
                                                .hover(|s| s.bg(self.theme.divider_hover)),
                                        ),
                                )
                        })
                        .child(
                            div()
                                .flex_grow(r2)
                                .flex_shrink(1.0)
                                .flex_basis(px(0.0))
                                .min_w(px(0.0))
                                .h_full()
                                .overflow_hidden()
                                .child(second_el),
                        )
                        .into_any_element(),

                    SplitDirection::Vertical => div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .min_w(px(0.0))
                        .min_h(px(0.0))
                        .child(
                            div()
                                .flex_grow(r1)
                                .flex_shrink(1.0)
                                .flex_basis(px(0.0))
                                .min_h(px(0.0))
                                .w_full()
                                .overflow_hidden()
                                .child(first_el),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("split-div-{}", split_id)))
                                .h(px(5.0))
                                .w_full()
                                .flex_shrink_0()
                                .cursor(CursorStyle::ResizeUpDown)
                                .flex()
                                .items_center()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |shell, ev: &MouseDownEvent, _, _| {
                                        let extent = shell.compute_split_extent(split_id);
                                        shell.drag_state = Some(DragState::Split {
                                            split_id,
                                            direction: SplitDirection::Vertical,
                                            start_pos: f32::from(ev.position.y),
                                            start_ratio: r1,
                                            container_extent: extent,
                                        });
                                    }),
                                )
                                .child(
                                    div()
                                        .h(px(1.5))
                                        .w_full()
                                        .bg(self.theme.divider)
                                        .hover(|s| s.bg(self.theme.divider_hover)),
                                ),
                        )
                        .child(
                            div()
                                .flex_grow(r2)
                                .flex_shrink(1.0)
                                .flex_basis(px(0.0))
                                .min_h(px(0.0))
                                .w_full()
                                .overflow_hidden()
                                .child(second_el),
                        )
                        .into_any_element(),
                }
            }
        }
    }
}
