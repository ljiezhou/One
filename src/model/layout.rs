use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

pub type TerminalId = Uuid;
pub type PaneId = Uuid;
pub type SplitId = Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitDirection {
    /// Side by side: left | right
    Horizontal,
    /// Stacked: top / bottom
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavDirection {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalTab {
    pub id: TerminalId,
    pub title: String,
    #[serde(default)]
    pub custom_title: Option<String>,
    pub cwd: PathBuf,
}

impl TerminalTab {
    pub fn new(cwd: PathBuf, title: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            custom_title: None,
            cwd,
        }
    }

    pub fn display_title(&self) -> &str {
        self.custom_title.as_deref().unwrap_or(&self.title)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pane {
    pub id: PaneId,
    pub tabs: Vec<TerminalTab>,
    pub active_tab: usize,
}

impl Pane {
    pub fn new(initial_tab: TerminalTab) -> Self {
        Self {
            id: Uuid::new_v4(),
            tabs: vec![initial_tab],
            active_tab: 0,
        }
    }

    pub fn active_tab(&self) -> Option<&TerminalTab> {
        self.tabs.get(self.active_tab).or_else(|| self.tabs.first())
    }

    pub fn add_tab(&mut self, tab: TerminalTab) -> TerminalId {
        let id = tab.id;
        self.tabs.push(tab);
        self.active_tab = self.tabs.len() - 1;
        id
    }

    pub fn select_tab(&mut self, idx: usize) {
        if idx < self.tabs.len() {
            self.active_tab = idx;
        }
    }

    pub fn select_next_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_tab = (self.active_tab + 1) % self.tabs.len();
        }
    }

    pub fn select_prev_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active_tab = (self.active_tab + self.tabs.len() - 1) % self.tabs.len();
        }
    }

    /// Removes a tab by ID. Returns the removed tab if found.
    pub fn remove_tab(&mut self, tab_id: TerminalId) -> Option<TerminalTab> {
        let idx = self.tabs.iter().position(|t| t.id == tab_id)?;
        let removed = self.tabs.remove(idx);
        if self.tabs.is_empty() {
            self.active_tab = 0;
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if idx < self.active_tab {
            self.active_tab = self.active_tab.saturating_sub(1);
        }
        Some(removed)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum SplitNode {
    Leaf(Pane),
    Split {
        id: SplitId,
        direction: SplitDirection,
        ratio: f32,
        first: Box<SplitNode>,
        second: Box<SplitNode>,
    },
}

#[derive(Clone, Copy, Debug)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl SplitNode {
    pub fn leaf(pane: Pane) -> Self {
        Self::Leaf(pane)
    }

    pub fn first_pane_id(&self) -> PaneId {
        match self {
            SplitNode::Leaf(pane) => pane.id,
            SplitNode::Split { first, .. } => first.first_pane_id(),
        }
    }

    pub fn pane(&self, pane_id: PaneId) -> Option<&Pane> {
        match self {
            SplitNode::Leaf(pane) if pane.id == pane_id => Some(pane),
            SplitNode::Leaf(_) => None,
            SplitNode::Split { first, second, .. } => {
                first.pane(pane_id).or_else(|| second.pane(pane_id))
            }
        }
    }

    pub fn pane_mut(&mut self, pane_id: PaneId) -> Option<&mut Pane> {
        match self {
            SplitNode::Leaf(pane) if pane.id == pane_id => Some(pane),
            SplitNode::Leaf(_) => None,
            SplitNode::Split { first, second, .. } => {
                first.pane_mut(pane_id).or_else(|| second.pane_mut(pane_id))
            }
        }
    }

    pub fn all_panes(&self) -> Vec<&Pane> {
        let mut out = Vec::new();
        self.collect_panes(&mut out);
        out
    }

    fn collect_panes<'a>(&'a self, out: &mut Vec<&'a Pane>) {
        match self {
            SplitNode::Leaf(pane) => out.push(pane),
            SplitNode::Split { first, second, .. } => {
                first.collect_panes(out);
                second.collect_panes(out);
            }
        }
    }

    pub fn all_terminal_ids(&self) -> Vec<TerminalId> {
        self.all_panes()
            .into_iter()
            .flat_map(|p| p.tabs.iter().map(|t| t.id))
            .collect()
    }

    pub fn terminal_count(&self) -> usize {
        self.all_panes().into_iter().map(|p| p.tabs.len()).sum()
    }

    pub fn pane_count(&self) -> usize {
        self.all_panes().len()
    }

    pub fn find_tab_mut(&mut self, terminal_id: TerminalId) -> Option<&mut TerminalTab> {
        match self {
            SplitNode::Leaf(pane) => pane.tabs.iter_mut().find(|t| t.id == terminal_id),
            SplitNode::Split { first, second, .. } => first
                .find_tab_mut(terminal_id)
                .or_else(|| second.find_tab_mut(terminal_id)),
        }
    }

    /// Split `target_pane_id` along `direction`, placing `new_pane` as the second child.
    pub fn split_pane(
        &mut self,
        target_pane_id: PaneId,
        direction: SplitDirection,
        new_pane: Pane,
    ) -> bool {
        match self {
            SplitNode::Leaf(pane) if pane.id == target_pane_id => {
                let existing = pane.clone();
                *self = SplitNode::Split {
                    id: Uuid::new_v4(),
                    direction,
                    ratio: 0.5,
                    first: Box::new(SplitNode::Leaf(existing)),
                    second: Box::new(SplitNode::Leaf(new_pane)),
                };
                true
            }
            SplitNode::Leaf(_) => false,
            SplitNode::Split { first, second, .. } => {
                if first.split_pane(target_pane_id, direction, new_pane.clone()) {
                    true
                } else {
                    second.split_pane(target_pane_id, direction, new_pane)
                }
            }
        }
    }

    /// Remove a pane from the split tree. Returns `Ok(Some(replacement_focus_pane))` if removed,
    /// `Ok(None)` if this node was the sole remaining leaf (caller should handle empty session),
    /// or `Err(())` if `target_pane_id` was not found.
    pub fn remove_pane(&mut self, target_pane_id: PaneId) -> Result<Option<PaneId>, ()> {
        match self {
            SplitNode::Leaf(pane) => {
                if pane.id == target_pane_id {
                    Ok(None)
                } else {
                    Err(())
                }
            }
            SplitNode::Split { first, second, .. } => {
                if matches!(first.as_ref(), SplitNode::Leaf(p) if p.id == target_pane_id) {
                    let surviving = second.as_ref().clone();
                    let next_focus = surviving.first_pane_id();
                    *self = surviving;
                    return Ok(Some(next_focus));
                }
                if matches!(second.as_ref(), SplitNode::Leaf(p) if p.id == target_pane_id) {
                    let surviving = first.as_ref().clone();
                    let next_focus = surviving.first_pane_id();
                    *self = surviving;
                    return Ok(Some(next_focus));
                }
                if let Ok(res) = first.remove_pane(target_pane_id) {
                    return Ok(res.or_else(|| Some(second.first_pane_id())));
                }
                if let Ok(res) = second.remove_pane(target_pane_id) {
                    return Ok(res.or_else(|| Some(first.first_pane_id())));
                }
                Err(())
            }
        }
    }

    pub fn set_split_ratio(&mut self, split_id: SplitId, new_ratio: f32) -> bool {
        let clamped = new_ratio.clamp(0.12, 0.88);
        match self {
            SplitNode::Leaf(_) => false,
            SplitNode::Split {
                id,
                ratio,
                first,
                second,
                ..
            } => {
                if *id == split_id {
                    *ratio = clamped;
                    true
                } else {
                    first.set_split_ratio(split_id, clamped)
                        || second.set_split_ratio(split_id, clamped)
                }
            }
        }
    }

    /// Geometric directional focus navigation across arbitrary nested splits.
    pub fn find_adjacent_pane(
        &self,
        current_pane_id: PaneId,
        dir: NavDirection,
    ) -> Option<PaneId> {
        let mut rects = Vec::new();
        self.collect_rects(
            RectF {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
            },
            &mut rects,
        );
        let cur = rects.iter().find(|(id, _)| *id == current_pane_id)?.1;
        let cur_cx = cur.x + cur.w * 0.5;
        let cur_cy = cur.y + cur.h * 0.5;

        let mut best: Option<(PaneId, f32)> = None;
        for &(id, r) in &rects {
            if id == current_pane_id {
                continue;
            }
            let cx = r.x + r.w * 0.5;
            let cy = r.y + r.h * 0.5;
            let valid = match dir {
                NavDirection::Left => r.x + r.w <= cur.x + 0.001,
                NavDirection::Right => r.x >= cur.x + cur.w - 0.001,
                NavDirection::Up => r.y + r.h <= cur.y + 0.001,
                NavDirection::Down => r.y >= cur.y + cur.h - 0.001,
            };
            if !valid {
                continue;
            }
            let primary_dist = match dir {
                NavDirection::Left => cur.x - (r.x + r.w),
                NavDirection::Right => r.x - (cur.x + cur.w),
                NavDirection::Up => cur.y - (r.y + r.h),
                NavDirection::Down => r.y - (cur.y + cur.h),
            }
            .max(0.0);
            let secondary_dist = match dir {
                NavDirection::Left | NavDirection::Right => (cy - cur_cy).abs(),
                NavDirection::Up | NavDirection::Down => (cx - cur_cx).abs(),
            };
            let score = primary_dist * 10.0 + secondary_dist;
            if best.is_none_or(|(_, best_score)| score < best_score) {
                best = Some((id, score));
            }
        }
        best.map(|(id, _)| id)
    }

    fn collect_rects(&self, rect: RectF, out: &mut Vec<(PaneId, RectF)>) {
        match self {
            SplitNode::Leaf(pane) => out.push((pane.id, rect)),
            SplitNode::Split {
                direction,
                ratio,
                first,
                second,
                ..
            } => match direction {
                SplitDirection::Horizontal => {
                    let w1 = rect.w * *ratio;
                    first.collect_rects(
                        RectF {
                            x: rect.x,
                            y: rect.y,
                            w: w1,
                            h: rect.h,
                        },
                        out,
                    );
                    second.collect_rects(
                        RectF {
                            x: rect.x + w1,
                            y: rect.y,
                            w: rect.w - w1,
                            h: rect.h,
                        },
                        out,
                    );
                }
                SplitDirection::Vertical => {
                    let h1 = rect.h * *ratio;
                    first.collect_rects(
                        RectF {
                            x: rect.x,
                            y: rect.y,
                            w: rect.w,
                            h: h1,
                        },
                        out,
                    );
                    second.collect_rects(
                        RectF {
                            x: rect.x,
                            y: rect.y + h1,
                            w: rect.w,
                            h: rect.h - h1,
                        },
                        out,
                    );
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_and_remove_collapses_tree() {
        let p1 = Pane::new(TerminalTab::new(PathBuf::from("/tmp"), "t1"));
        let p1_id = p1.id;
        let mut tree = SplitNode::leaf(p1);

        let p2 = Pane::new(TerminalTab::new(PathBuf::from("/tmp"), "t2"));
        let p2_id = p2.id;
        assert!(tree.split_pane(p1_id, SplitDirection::Horizontal, p2));
        assert_eq!(tree.pane_count(), 2);

        let p3 = Pane::new(TerminalTab::new(PathBuf::from("/tmp"), "t3"));
        let p3_id = p3.id;
        assert!(tree.split_pane(p2_id, SplitDirection::Vertical, p3));
        assert_eq!(tree.pane_count(), 3);

        // Directional navigation matches Image 1 layout (left | right-top / right-bottom)
        assert_eq!(
            tree.find_adjacent_pane(p1_id, NavDirection::Right),
            Some(p2_id)
        );
        assert_eq!(
            tree.find_adjacent_pane(p2_id, NavDirection::Down),
            Some(p3_id)
        );
        assert_eq!(
            tree.find_adjacent_pane(p3_id, NavDirection::Left),
            Some(p1_id)
        );

        let focus_after_remove = tree.remove_pane(p3_id).unwrap();
        assert_eq!(focus_after_remove, Some(p2_id));
        assert_eq!(tree.pane_count(), 2);

        let focus_after_remove2 = tree.remove_pane(p1_id).unwrap();
        assert_eq!(focus_after_remove2, Some(p2_id));
        assert_eq!(tree.pane_count(), 1);
    }
}
