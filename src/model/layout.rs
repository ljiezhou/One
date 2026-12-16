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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DockZone {
    Left,
    Right,
    Top,
    Bottom,
    Center,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TabKind {
    #[default]
    Terminal,
    Browser {
        url: String,
    },
    FilePreview {
        path: PathBuf,
        #[serde(default)]
        line_start: Option<usize>,
        #[serde(default)]
        line_end: Option<usize>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TerminalTab {
    pub id: TerminalId,
    pub title: String,
    #[serde(default)]
    pub custom_title: Option<String>,
    pub cwd: PathBuf,
    #[serde(default)]
    pub kind: TabKind,
    /// Optional AI CLI resume command (e.g. `agy --resume <id>` or `codex resume <id>`)
    /// persisted so active AI conversations automatically resume after restarting One.
    #[serde(default)]
    pub resume_command: Option<String>,
}

impl TerminalTab {
    pub fn new(cwd: PathBuf, title: impl Into<String>) -> Self {
        Self {
            id: Uuid::new_v4(),
            title: title.into(),
            custom_title: None,
            cwd,
            kind: TabKind::Terminal,
            resume_command: None,
        }
    }

    pub fn new_browser(url: impl Into<String>) -> Self {
        let url_str = url.into();
        let host = url_str
            .strip_prefix("https://")
            .or_else(|| url_str.strip_prefix("http://"))
            .unwrap_or(&url_str)
            .split('/')
            .next()
            .unwrap_or("网页")
            .to_string();
        Self {
            id: Uuid::new_v4(),
            title: host,
            custom_title: None,
            cwd: PathBuf::new(),
            kind: TabKind::Browser { url: url_str },
            resume_command: None,
        }
    }

    pub fn new_file_preview(
        path: PathBuf,
        line_start: Option<usize>,
        line_end: Option<usize>,
    ) -> Self {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("文件预览")
            .to_string();
        Self {
            id: Uuid::new_v4(),
            title: name,
            custom_title: None,
            cwd: path.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
            kind: TabKind::FilePreview {
                path,
                line_start,
                line_end,
            },
            resume_command: None,
        }
    }

    pub fn is_browser(&self) -> bool {
        matches!(self.kind, TabKind::Browser { .. })
    }

    pub fn is_file_preview(&self) -> bool {
        matches!(self.kind, TabKind::FilePreview { .. })
    }

    pub fn is_side_panel(&self) -> bool {
        self.is_browser() || self.is_file_preview()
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

    /// Attach `new_pane` at the far-right edge of the entire layout tree (never sandwiched in the middle).
    pub fn dock_at_right_edge(&mut self, new_pane: Pane, ratio: f32) {
        let placeholder = SplitNode::Leaf(Pane {
            id: Uuid::nil(),
            tabs: Vec::new(),
            active_tab: 0,
        });
        let existing = std::mem::replace(self, placeholder);
        *self = SplitNode::Split {
            id: Uuid::new_v4(),
            direction: SplitDirection::Horizontal,
            ratio: ratio.clamp(0.2, 0.85),
            first: Box::new(existing),
            second: Box::new(SplitNode::Leaf(new_pane)),
        };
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
        self.split_pane_with_side(target_pane_id, direction, false, new_pane)
    }

    /// Split `target_pane_id` along `direction`. When `place_first` is true, `new_pane`
    /// is placed on the left/top; otherwise on the right/bottom.
    pub fn split_pane_with_side(
        &mut self,
        target_pane_id: PaneId,
        direction: SplitDirection,
        place_first: bool,
        new_pane: Pane,
    ) -> bool {
        match self {
            SplitNode::Leaf(pane) if pane.id == target_pane_id => {
                let existing = pane.clone();
                let (first, second) = if place_first {
                    (SplitNode::Leaf(new_pane), SplitNode::Leaf(existing))
                } else {
                    (SplitNode::Leaf(existing), SplitNode::Leaf(new_pane))
                };
                *self = SplitNode::Split {
                    id: Uuid::new_v4(),
                    direction,
                    ratio: 0.5,
                    first: Box::new(first),
                    second: Box::new(second),
                };
                true
            }
            SplitNode::Leaf(_) => false,
            SplitNode::Split { first, second, .. } => {
                if first.split_pane_with_side(
                    target_pane_id,
                    direction,
                    place_first,
                    new_pane.clone(),
                ) {
                    true
                } else {
                    second.split_pane_with_side(target_pane_id, direction, place_first, new_pane)
                }
            }
        }
    }

    /// Drag a terminal tab to a pane's dock zone (Left/Right/Top/Bottom to split, Center to merge as tab).
    /// Automatically collapses the source pane if it becomes empty.
    /// Returns the pane ID that should receive focus.
    pub fn move_tab_to_dock(
        &mut self,
        source_pane_id: PaneId,
        tab_id: TerminalId,
        target_pane_id: PaneId,
        zone: DockZone,
    ) -> Option<PaneId> {
        if source_pane_id == target_pane_id {
            if zone == DockZone::Center {
                return None;
            }
            let src_len = self.pane(source_pane_id)?.tabs.len();
            if src_len <= 1 {
                return None;
            }
        }

        let tab = self.pane_mut(source_pane_id)?.remove_tab(tab_id)?;
        let source_now_empty = self
            .pane(source_pane_id)
            .is_some_and(|p| p.tabs.is_empty());

        let focus_pane_id = match zone {
            DockZone::Center => {
                let target = self.pane_mut(target_pane_id)?;
                target.add_tab(tab);
                target_pane_id
            }
            DockZone::Left | DockZone::Right | DockZone::Top | DockZone::Bottom => {
                let (dir, place_first) = match zone {
                    DockZone::Left => (SplitDirection::Horizontal, true),
                    DockZone::Right => (SplitDirection::Horizontal, false),
                    DockZone::Top => (SplitDirection::Vertical, true),
                    DockZone::Bottom => (SplitDirection::Vertical, false),
                    DockZone::Center => unreachable!(),
                };
                let new_pane = Pane::new(tab);
                let new_id = new_pane.id;
                if !self.split_pane_with_side(target_pane_id, dir, place_first, new_pane) {
                    return None;
                }
                new_id
            }
        };

        if source_now_empty && source_pane_id != focus_pane_id {
            let _ = self.remove_pane(source_pane_id);
        }

        Some(focus_pane_id)
    }

    /// Reorder a tab within the same pane or move it into a specific slot of another pane's tab bar.
    pub fn reorder_or_move_tab(
        &mut self,
        source_pane_id: PaneId,
        tab_id: TerminalId,
        target_pane_id: PaneId,
        target_index: usize,
    ) -> Option<PaneId> {
        if source_pane_id == target_pane_id {
            let pane = self.pane_mut(source_pane_id)?;
            let from_idx = pane.tabs.iter().position(|t| t.id == tab_id)?;
            let bounded = target_index.min(pane.tabs.len());
            if from_idx == bounded || from_idx + 1 == bounded {
                return None;
            }
            let tab = pane.tabs.remove(from_idx);
            let insert_idx = if from_idx < bounded {
                bounded - 1
            } else {
                bounded
            };
            pane.tabs.insert(insert_idx, tab);
            pane.active_tab = insert_idx;
            return Some(source_pane_id);
        }

        let tab = self.pane_mut(source_pane_id)?.remove_tab(tab_id)?;
        let source_now_empty = self
            .pane(source_pane_id)
            .is_some_and(|p| p.tabs.is_empty());

        if let Some(target) = self.pane_mut(target_pane_id) {
            let idx = target_index.min(target.tabs.len());
            target.tabs.insert(idx, tab);
            target.active_tab = idx;
        } else {
            return None;
        }

        if source_now_empty {
            let _ = self.remove_pane(source_pane_id);
        }

        Some(target_pane_id)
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

    #[test]
    fn dock_tab_splits_same_pane_and_merges_back_collapsing_empty() {
        let t1 = TerminalTab::new(PathBuf::from("/tmp"), "t1");
        let t2 = TerminalTab::new(PathBuf::from("/tmp"), "t2");
        let t2_id = t2.id;
        let mut p1 = Pane::new(t1);
        p1.add_tab(t2);
        let p1_id = p1.id;
        let mut tree = SplitNode::leaf(p1);

        // Drag t2 to Right edge of its own pane -> splits into 2 side-by-side panes!
        let p2_id = tree
            .move_tab_to_dock(p1_id, t2_id, p1_id, DockZone::Right)
            .unwrap();
        assert_eq!(tree.pane_count(), 2);
        assert_eq!(tree.pane(p1_id).unwrap().tabs.len(), 1);
        assert_eq!(tree.pane(p2_id).unwrap().tabs.len(), 1);
        assert_eq!(tree.find_adjacent_pane(p1_id, NavDirection::Right), Some(p2_id));

        // Drag t2 from p2 to Top edge of p1 -> places p2 ABOVE p1 and collapses old p2!
        let p3_id = tree
            .move_tab_to_dock(p2_id, t2_id, p1_id, DockZone::Top)
            .unwrap();
        assert_eq!(tree.pane_count(), 2);
        assert_eq!(tree.find_adjacent_pane(p1_id, NavDirection::Up), Some(p3_id));

        // Drag t2 into Center of p1 -> merges back as tab, collapses p3!
        let merged_id = tree
            .move_tab_to_dock(p3_id, t2_id, p1_id, DockZone::Center)
            .unwrap();
        assert_eq!(merged_id, p1_id);
        assert_eq!(tree.pane_count(), 1);
        assert_eq!(tree.pane(p1_id).unwrap().tabs.len(), 2);
    }
}
