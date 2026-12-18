use std::ops::Range;
use std::path::PathBuf;

use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point as TermPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::{CursorShape, Handler};
use crossbeam_channel::Sender;
use gpui::{
    App, Bounds, ClipboardEntry, ClipboardItem, Context, Corners, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, ExternalPaths, FocusHandle,
    Focusable, Font, FontStyle, FontWeight, GlobalElementId, Hsla, ImageFormat, InspectorElementId,
    InteractiveElement, IntoElement, KeyDownEvent, Keystroke, LayoutId, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, ScrollDelta, ScrollEvent,
    SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, div, fill,
    outline, point, prelude::*, px, relative, size,
};

use crate::model::{TerminalId, TerminalStatus};
use crate::services::file_link;
use crate::terminal::backend::TerminalBackend;
use crate::terminal::graphics::ImagePlacement;
use crate::ui::theme::Theme;

#[derive(Clone, Debug)]
pub enum TerminalViewEvent {
    Clicked(TerminalId),
    LinkClicked { url: String, alt_pressed: bool },
    LinkRightClicked { url: String },
    PastedImagesChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct HoveredLink {
    url: String,
    row: usize,
    col_start: usize,
    col_end: usize,
}

#[derive(Clone, Copy, Debug)]
struct CellMetrics {
    cell_width: Pixels,
    line_height: Pixels,
    font_size: Pixels,
}

#[derive(Clone)]
struct PaintedCell {
    row: usize,
    col: usize,
    ch: char,
    zerowidth: Option<Vec<char>>,
    fg: Hsla,
    bg: Hsla,
    flags: Flags,
    selected: bool,
}

struct Snapshot {
    rows: usize,
    display_offset: usize,
    history_size: usize,
    cursor_col: usize,
    cursor_row: Option<usize>,
    cursor_shape: CursorShape,
    cells: Vec<PaintedCell>,
    images: Vec<ImagePlacement>,
}

pub struct TerminalView {
    pub id: TerminalId,
    backend: TerminalBackend,
    focus_handle: FocusHandle,
    theme: Theme,
    font_family: SharedString,
    font_size: f32,
    line_height_mult: f32,
    last_bounds: Bounds<Pixels>,
    last_metrics: CellMetrics,
    dragging_selection: bool,
    mouse_down_pos: Option<Point<Pixels>>,
    pending_mouse_mode_click: Option<(Point<Pixels>, TermPoint, Side, usize, usize)>,
    hovered_link: Option<HoveredLink>,
    marked_text: Option<String>,
    cursor_screen_bounds: Bounds<Pixels>,
    pasted_images: Vec<PathBuf>,
}

impl EventEmitter<TerminalViewEvent> for TerminalView {}

impl Focusable for TerminalView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl TerminalView {
    pub fn new(
        id: TerminalId,
        cwd: PathBuf,
        scrollback_lines: usize,
        font_family: String,
        font_size: f32,
        line_height_mult: f32,
        theme: Theme,
        ui_wakeup_tx: Sender<TerminalId>,
        cx: &mut Context<Self>,
    ) -> std::io::Result<Self> {
        let backend = TerminalBackend::spawn(
            id,
            cwd,
            scrollback_lines,
            theme.term_bg_rgb(),
            theme.term_fg_rgb(),
            ui_wakeup_tx,
        )?;
        let focus_handle = cx.focus_handle();

        Ok(Self {
            id,
            backend,
            focus_handle,
            theme,
            font_family: SharedString::from(font_family),
            font_size,
            line_height_mult,
            last_bounds: Bounds::default(),
            last_metrics: CellMetrics {
                cell_width: px(8.0),
                line_height: px(18.0),
                font_size: px(font_size),
            },
            dragging_selection: false,
            mouse_down_pos: None,
            pending_mouse_mode_click: None,
            hovered_link: None,
            marked_text: None,
            cursor_screen_bounds: Bounds::default(),
            pasted_images: Vec::new(),
        })
    }

    pub fn set_font_size(&mut self, font_size: f32, cx: &mut Context<Self>) {
        let clamped = font_size.clamp(9.0, 28.0);
        if (self.font_size - clamped).abs() > 0.05 {
            self.font_size = clamped;
            cx.notify();
        }
    }

    pub fn paste_text(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        let bracketed = {
            let term = self.backend.term.lock();
            term.mode().contains(TermMode::BRACKETED_PASTE)
        };
        if bracketed {
            let mut buf = Vec::with_capacity(text.len() + 12);
            buf.extend_from_slice(b"\x1b[200~");
            buf.extend_from_slice(text.as_bytes());
            buf.extend_from_slice(b"\x1b[201~");
            self.backend.write_bytes(buf);
        } else {
            // Normalize CRLF/LF to CR for standard terminal paste
            let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
            self.backend.write_bytes(normalized.into_bytes());
        }
    }

    pub fn send_command(&self, cmd: &str) {
        let mut bytes = cmd.as_bytes().to_vec();
        bytes.push(b'\r');
        self.backend.write_bytes(bytes);
    }

    pub fn write_raw_input(&self, text: &str, press_enter: bool) {
        if !text.is_empty() {
            if text.contains('\n') || text.contains('\r') {
                self.paste_text(text);
            } else {
                self.backend.write_bytes(text.as_bytes().to_vec());
            }
        }
        if press_enter {
            self.backend.write_bytes(vec![b'\r']);
        }
    }

    /// Read up to the last `max_lines` non-empty visible/scrollback lines from the terminal grid.
    pub fn read_recent_lines(&self, max_lines: usize) -> Vec<String> {
        let cap = max_lines.clamp(1, 500);
        let term = self.backend.term.lock();
        let grid = term.grid();
        let top = grid.topmost_line().0;
        let bottom = grid.bottommost_line().0;
        let start = top.max(bottom.saturating_sub(cap as i32 - 1));
        let cols = grid.columns();

        let mut out = Vec::new();
        for line_idx in start..=bottom {
            let row = &grid[Line(line_idx)];
            let mut s = String::with_capacity(cols);
            for col in 0..cols {
                let cell = &row[Column(col)];
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                s.push(cell.c);
            }
            let trimmed = s.trim_end().to_string();
            out.push(trimmed);
        }
        while out.last().is_some_and(|l| l.is_empty()) {
            out.pop();
        }
        out
    }

    fn track_pasted_images(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut changed = false;
        for p in paths {
            if file_link::is_image_path(p) && !self.pasted_images.contains(p) {
                self.pasted_images.push(p.clone());
                changed = true;
            }
        }
        if self.pasted_images.len() > 24 {
            let overflow = self.pasted_images.len() - 24;
            self.pasted_images.drain(0..overflow);
        }
        if changed {
            cx.emit(TerminalViewEvent::PastedImagesChanged);
        }
    }

    /// Record any image(s) from the clipboard (used both by Cmd+V and Ctrl+V for Codex/AGY).
    fn record_clipboard_images(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        for entry in item.entries() {
            if let ClipboardEntry::ExternalPaths(ext) = entry {
                self.track_pasted_images(ext.paths(), cx);
                return;
            }
        }
        for entry in item.entries() {
            if let ClipboardEntry::Image(img) = entry {
                if let Some(saved_path) = save_clipboard_image_to_temp(img.format, &img.bytes) {
                    self.track_pasted_images(std::slice::from_ref(&saved_path), cx);
                }
                return;
            }
        }
        if let Some(text) = item.text() {
            let mut found = Vec::new();
            for tok in text.split_whitespace() {
                let cleaned = tok.trim_matches(|c| matches!(c, '\'' | '"' | '`' | ',' | ';'));
                let unescaped = cleaned.replace("\\ ", " ");
                let p = if let Some(rest) = unescaped.strip_prefix("~/") {
                    dirs::home_dir()
                        .map(|h| h.join(rest))
                        .unwrap_or_else(|| PathBuf::from(&unescaped))
                } else {
                    PathBuf::from(&unescaped)
                };
                if file_link::is_image_path(&p) && p.exists() {
                    found.push(p);
                }
            }
            if !found.is_empty() {
                self.track_pasted_images(&found, cx);
            }
        }
    }

    pub fn pasted_images(&self) -> &[PathBuf] {
        &self.pasted_images
    }

    pub fn remove_pasted_image(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let before = self.pasted_images.len();
        self.pasted_images.retain(|p| p != path);
        if self.pasted_images.len() != before {
            cx.emit(TerminalViewEvent::PastedImagesChanged);
        }
    }

    pub fn paste_clipboard_item(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        // 1. Finder-copied files/images (ExternalPaths) take priority over fallback filename string
        for entry in item.entries() {
            if let ClipboardEntry::ExternalPaths(ext) = entry {
                self.track_pasted_images(ext.paths(), cx);
                let formatted = format_paths_for_paste(ext.paths());
                if !formatted.is_empty() {
                    self.paste_text(&formatted);
                    return;
                }
            }
        }

        // 2. Plain text
        if let Some(text) = item.text() {
            if !text.is_empty() {
                self.record_clipboard_images(item, cx);
                self.paste_text(&text);
                return;
            }
        }

        // 3. Screenshot / copied image in clipboard -> save as PNG file and paste path (works in agy, codex, claude!)
        for entry in item.entries() {
            if let ClipboardEntry::Image(img) = entry {
                if let Some(saved_path) = save_clipboard_image_to_temp(img.format, &img.bytes) {
                    self.track_pasted_images(std::slice::from_ref(&saved_path), cx);
                    let formatted = format_paths_for_paste(&[saved_path]);
                    self.paste_text(&formatted);
                    return;
                }
            }
        }
    }

    pub fn selected_text(&self) -> Option<String> {
        let term = self.backend.term.lock();
        term.selection_to_string()
    }

    pub fn clear_selection(&mut self, cx: &mut Context<Self>) {
        {
            let mut term = self.backend.term.lock();
            term.selection = None;
        }
        cx.notify();
    }

    pub fn clear_attention(&self) {
        self.backend.clear_attention();
    }

    pub fn handle_wakeup(&mut self, cx: &mut Context<Self>) {
        if let Some(clip) = self.backend.take_pending_clipboard() {
            cx.write_to_clipboard(ClipboardItem::new_string(clip));
        }
        if self.backend.take_wakeup_flag() {
            cx.notify();
        }
    }

    pub fn latest_title(&self) -> Option<String> {
        self.backend.latest_title()
    }

    pub fn current_cwd(&self) -> Option<PathBuf> {
        self.backend.current_cwd()
    }

    pub fn active_child_process(&self) -> Option<(u32, String)> {
        self.backend.active_child_process()
    }

    pub fn inspect_status(&self) -> (TerminalStatus, Option<String>) {
        self.backend.inspect_status()
    }

    pub fn is_recently_active(&self) -> bool {
        self.backend.is_recently_active()
    }

    fn base_font(&self, bold: bool, italic: bool) -> Font {
        Font {
            family: self.font_family.clone(),
            features: Default::default(),
            fallbacks: None,
            weight: if bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        }
    }

    fn measure_metrics(&self, window: &Window) -> CellMetrics {
        let font_size = px(self.font_size);
        let font = self.base_font(false, false);
        let text_system = window.text_system();
        let font_id = text_system.resolve_font(&font);
        let cell_width = text_system
            .advance(font_id, font_size, 'M')
            .map(|s| s.width)
            .unwrap_or(px(self.font_size * 0.6))
            .max(px(4.0));
        let line_height = px((self.font_size * self.line_height_mult).round().max(10.0));
        CellMetrics {
            cell_width,
            line_height,
            font_size,
        }
    }

    fn pixel_to_grid(&self, pos: Point<Pixels>) -> (TermPoint, Side) {
        let padding_x = px(8.0);
        let padding_y = px(6.0);
        let rel_x = (pos.x - self.last_bounds.origin.x - padding_x).max(px(0.0));
        let rel_y = (pos.y - self.last_bounds.origin.y - padding_y).max(px(0.0));

        let cw = f32::from(self.last_metrics.cell_width).max(1.0);
        let lh = f32::from(self.last_metrics.line_height).max(1.0);

        let col_f = f32::from(rel_x) / cw;
        let row_f = f32::from(rel_y) / lh;

        let term = self.backend.term.lock();
        let max_col = term.columns().saturating_sub(1);
        let max_row = term.screen_lines().saturating_sub(1);
        let display_offset = term.grid().display_offset() as i32;

        let col = (col_f.floor() as usize).min(max_col);
        let viewport_row = (row_f.floor() as usize).min(max_row) as i32;
        let grid_line = Line(viewport_row - display_offset);
        let side = if (col_f - col as f32) < 0.5 {
            Side::Left
        } else {
            Side::Right
        };

        (TermPoint::new(grid_line, Column(col)), side)
    }

    fn detect_link_at_pixel(&self, pos: Point<Pixels>) -> Option<HoveredLink> {
        let padding_x = px(8.0);
        let padding_y = px(6.0);
        if pos.x < self.last_bounds.origin.x + padding_x
            || pos.y < self.last_bounds.origin.y + padding_y
        {
            return None;
        }
        let rel_x = pos.x - self.last_bounds.origin.x - padding_x;
        let rel_y = pos.y - self.last_bounds.origin.y - padding_y;

        let cw = f32::from(self.last_metrics.cell_width).max(1.0);
        let lh = f32::from(self.last_metrics.line_height).max(1.0);

        let term = self.backend.term.lock();
        let cols = term.columns();
        let rows = term.screen_lines();
        if cols == 0 || rows == 0 {
            return None;
        }

        let col = (f32::from(rel_x) / cw).floor() as usize;
        let viewport_row = (f32::from(rel_y) / lh).floor() as usize;
        if col >= cols || viewport_row >= rows {
            return None;
        }

        let display_offset = term.grid().display_offset() as i32;
        let grid_line = Line(viewport_row as i32 - display_offset);
        let grid = term.grid();

        // 1. Check native OSC 8 hyperlink on the hovered cell first (used by agy, codex, claude, ls --hyperlink).
        // Handle 2-column CJK wide chars where the right half (`WIDE_CHAR_SPACER`) may inherit from `col - 1`.
        let hovered_cell = &grid[grid_line][Column(col)];
        let effective_col = if hovered_cell.hyperlink().is_none()
            && hovered_cell.flags.contains(Flags::WIDE_CHAR_SPACER)
            && col > 0
        {
            col - 1
        } else {
            col
        };
        if let Some(hl) = grid[grid_line][Column(effective_col)].hyperlink() {
            let uri = hl.uri().to_string();
            let mut start = effective_col;
            while start > 0 {
                let prev = &grid[grid_line][Column(start - 1)];
                if prev.hyperlink().is_some_and(|h| h.uri() == uri)
                    || (prev.flags.contains(Flags::WIDE_CHAR_SPACER)
                        && start >= 2
                        && grid[grid_line][Column(start - 2)]
                            .hyperlink()
                            .is_some_and(|h| h.uri() == uri))
                {
                    start -= 1;
                } else {
                    break;
                }
            }
            let mut end = effective_col;
            while end + 1 < cols {
                let next = &grid[grid_line][Column(end + 1)];
                if next.hyperlink().is_some_and(|h| h.uri() == uri)
                    || next.flags.contains(Flags::WIDE_CHAR_SPACER)
                        && grid[grid_line][Column(end)]
                            .hyperlink()
                            .is_some_and(|h| h.uri() == uri)
                {
                    end += 1;
                } else {
                    break;
                }
            }
            return Some(HoveredLink {
                url: uri,
                row: viewport_row,
                col_start: start,
                col_end: end,
            });
        }

        // 2. Fallback: detect plain-text http:// or https:// URL on the row
        let mut row_chars: Vec<(usize, char)> = Vec::with_capacity(cols);
        for c in 0..cols {
            let cell = &grid[grid_line][Column(c)];
            if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            row_chars.push((c, cell.c));
        }

        if let Some((url, col_start, col_end)) = find_url_at_col(&row_chars, col) {
            return Some(HoveredLink {
                url,
                row: viewport_row,
                col_start,
                col_end,
            });
        }

        // 2.5. Detect `[Image #N]` placeholders (Codex / AGY) mapped to pasted images in this terminal
        if let Some((img_idx, col_start, col_end)) = find_image_tag_at_col(&row_chars, col) {
            if let Some(path) = img_idx.checked_sub(1).and_then(|i| self.pasted_images.get(i)) {
                return Some(HoveredLink {
                    url: path.to_string_lossy().into_owned(),
                    row: viewport_row,
                    col_start,
                    col_end,
                });
            }
        }

        // 3. Fallback: detect plain-text local file path (`~/...`, `/...`, `src/foo.rs:10-20`)
        let cwd = self.backend.current_cwd();
        file_link::find_file_path_at_col(&row_chars, col, cwd.as_deref()).map(
            |(path_tok, col_start, col_end)| HoveredLink {
                url: path_tok,
                row: viewport_row,
                col_start,
                col_end,
            },
        )
    }

    fn encode_sgr_mouse(&self, button_code: u8, col: usize, row: usize, pressed: bool) {
        let suffix = if pressed { 'M' } else { 'm' };
        let seq = format!("\x1b[<{};{};{}{}", button_code, col + 1, row + 1, suffix);
        self.backend.write_bytes(seq.into_bytes());
    }

    fn handle_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.backend.clear_attention();
        window.focus(&self.focus_handle, cx);
        cx.emit(TerminalViewEvent::Clicked(self.id));

        let (pt, side) = self.pixel_to_grid(event.position);
        if event.button == MouseButton::Left {
            if let Some((_, _, _, sgr_col, sgr_row)) = self.pending_mouse_mode_click.take() {
                self.encode_sgr_mouse(0, sgr_col, sgr_row, true);
                self.encode_sgr_mouse(0, sgr_col, sgr_row, false);
                return;
            }
        }

        let term_mode = *self.backend.term.lock().mode();
        let force_local_selection = event.modifiers.shift;

        // Right-click on any detected link/file/directory opens/reveals it in Finder (even in TUI mouse mode!)
        if event.button == MouseButton::Right {
            if let Some(link) = self.detect_link_at_pixel(event.position) {
                cx.emit(TerminalViewEvent::LinkRightClicked { url: link.url });
                cx.stop_propagation();
                return;
            }
        }

        if !force_local_selection && term_mode.intersects(TermMode::MOUSE_MODE) {
            // In TUI mouse mode (e.g. Codex CLI):
            // - Left-click on unpreviewable files (.docx/.pdf/.xlsx/.apk...) or directories opens Finder directly
            // - Cmd+Click on any link handles it in One instead of forwarding to the TUI
            if event.button == MouseButton::Left {
                if let Some(link) = self.detect_link_at_pixel(event.position) {
                    let cwd = self.backend.current_cwd();
                    if event.modifiers.platform
                        || file_link::is_finder_only_link(&link.url, cwd.as_deref())
                    {
                        cx.emit(TerminalViewEvent::LinkClicked {
                            url: link.url,
                            alt_pressed: event.modifiers.alt,
                        });
                        cx.stop_propagation();
                        return;
                    }
                }
            }
            let display_offset = self.backend.term.lock().grid().display_offset() as i32;
            let row = (pt.line.0 + display_offset).max(0) as usize;
            if event.button == MouseButton::Left {
                // Defer SGR click until mouse-up: if the user drags (>= 4px), promote seamlessly
                // to local text selection so normal drag + Cmd+C works inside Codex / TUI apps!
                self.backend.term.lock().selection = None;
                self.pending_mouse_mode_click =
                    Some((event.position, pt, side, pt.column.0, row));
                cx.notify();
                return;
            }
            let btn = match event.button {
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                _ => return,
            };
            self.encode_sgr_mouse(btn, pt.column.0, row, true);
            return;
        }

        if event.button == MouseButton::Left {
            self.mouse_down_pos = Some(event.position);
            let sel_type = match event.click_count {
                2 => SelectionType::Semantic,
                3 => SelectionType::Lines,
                _ => SelectionType::Simple,
            };
            {
                let mut term = self.backend.term.lock();
                term.selection = Some(Selection::new(sel_type, pt, side));
            }
            self.dragging_selection = true;
            cx.notify();
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((down_pos, down_pt, down_side, _, _)) = self.pending_mouse_mode_click {
            if event.pressed_button != Some(MouseButton::Left) {
                self.pending_mouse_mode_click = None;
                return;
            }
            let dx = (f32::from(event.position.x) - f32::from(down_pos.x)).abs();
            let dy = (f32::from(event.position.y) - f32::from(down_pos.y)).abs();
            if dx >= 4.0 || dy >= 4.0 {
                self.pending_mouse_mode_click = None;
                let (pt, side) = self.pixel_to_grid(event.position);
                {
                    let mut term = self.backend.term.lock();
                    let mut sel = Selection::new(SelectionType::Simple, down_pt, down_side);
                    sel.update(pt, side);
                    term.selection = Some(sel);
                }
                self.mouse_down_pos = Some(down_pos);
                self.dragging_selection = true;
                cx.notify();
            }
            return;
        }

        if !self.dragging_selection {
            let next_hover = self.detect_link_at_pixel(event.position);
            if self.hovered_link != next_hover {
                self.hovered_link = next_hover;
                cx.notify();
            }
            return;
        }
        let (pt, side) = self.pixel_to_grid(event.position);
        {
            let mut term = self.backend.term.lock();
            if let Some(sel) = term.selection.as_mut() {
                sel.update(pt, side);
            }
        }
        cx.notify();
    }

    fn handle_mouse_up(
        &mut self,
        event: &MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button == MouseButton::Left {
            if let Some((_, _, _, sgr_col, sgr_row)) = self.pending_mouse_mode_click.take() {
                self.encode_sgr_mouse(0, sgr_col, sgr_row, true);
                self.encode_sgr_mouse(0, sgr_col, sgr_row, false);
                return;
            }
        }

        let term_mode = *self.backend.term.lock().mode();
        if !self.dragging_selection && !event.modifiers.shift && term_mode.intersects(TermMode::MOUSE_MODE) {
            let (pt, _) = self.pixel_to_grid(event.position);
            let display_offset = self.backend.term.lock().grid().display_offset() as i32;
            let row = (pt.line.0 + display_offset).max(0) as usize;
            let btn = match event.button {
                MouseButton::Left => 0,
                MouseButton::Middle => 1,
                MouseButton::Right => 2,
                _ => return,
            };
            self.encode_sgr_mouse(btn, pt.column.0, row, false);
            return;
        }

        if self.dragging_selection {
            self.dragging_selection = false;
            let down_pos = self.mouse_down_pos.take();
            let was_simple_click = down_pos.is_some_and(|p| {
                let dx = (f32::from(event.position.x) - f32::from(p.x)).abs();
                let dy = (f32::from(event.position.y) - f32::from(p.y)).abs();
                dx < 4.0 && dy < 4.0
            });

            if event.button == MouseButton::Left && was_simple_click {
                if let Some(link) = self.detect_link_at_pixel(event.position) {
                    self.backend.term.lock().selection = None;
                    cx.emit(TerminalViewEvent::LinkClicked {
                        url: link.url,
                        alt_pressed: event.modifiers.alt,
                    });
                    cx.notify();
                    return;
                }
            }

            // Clear empty single-click selection
            let empty = {
                let term = self.backend.term.lock();
                term.selection.as_ref().is_some_and(|s| s.is_empty())
            };
            if empty {
                self.backend.term.lock().selection = None;
            }
            cx.notify();
        }
    }

    fn handle_scroll_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lines_f = match event.delta {
            ScrollDelta::Lines(delta) => delta.y * 3.0,
            ScrollDelta::Pixels(delta) => {
                let lh = f32::from(self.last_metrics.line_height).max(12.0);
                f32::from(delta.y) / lh
            }
        };
        let lines = if lines_f.abs() < 0.01 {
            return;
        } else if lines_f > 0.0 {
            lines_f.ceil() as i32
        } else {
            lines_f.floor() as i32
        };

        let mode = *self.backend.term.lock().mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !event.modifiers.shift {
            let (pt, _) = self.pixel_to_grid(event.position);
            let display_offset = self.backend.term.lock().grid().display_offset() as i32;
            let row = (pt.line.0 + display_offset).max(0) as usize;
            let btn = if lines > 0 { 64 } else { 65 };
            for _ in 0..lines.unsigned_abs().min(5) {
                self.encode_sgr_mouse(btn, pt.column.0, row, true);
            }
            return;
        }

        if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
            let seq = if lines > 0 {
                if mode.contains(TermMode::APP_CURSOR) {
                    b"\x1bOA"
                } else {
                    b"\x1b[A"
                }
            } else if mode.contains(TermMode::APP_CURSOR) {
                b"\x1bOB"
            } else {
                b"\x1b[B"
            };
            let mut out = Vec::new();
            for _ in 0..lines.unsigned_abs().min(5) {
                out.extend_from_slice(seq);
            }
            self.backend.write_bytes(out);
            return;
        }

        {
            let mut term = self.backend.term.lock();
            term.scroll_display(Scroll::Delta(lines));
        }
        cx.notify();
    }

    fn handle_key_down(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // When macOS IME is composing Chinese preedit text, let IME handle keys
        if self.marked_text.is_some() {
            return;
        }

        let ks = &event.keystroke;

        // Cmd shortcuts are handled at app/workspace level, except Cmd+C (smart copy) & Cmd+V (paste)
        if ks.modifiers.platform {
            if !ks.modifiers.control && !ks.modifiers.alt && !ks.modifiers.shift {
                match ks.key.as_str() {
                    "c" => {
                        if let Some(sel) = self.selected_text() {
                            if !sel.is_empty() {
                                cx.write_to_clipboard(ClipboardItem::new_string(sel));
                                self.clear_selection(cx);
                                cx.stop_propagation();
                                return;
                            }
                        }
                        // No selection: don't eat Cmd+C unless needed; actually in macOS terminals Cmd+C with no selection is a no-op
                        cx.stop_propagation();
                        return;
                    }
                    "v" => {
                        if let Some(item) = cx.read_from_clipboard() {
                            self.paste_clipboard_item(&item, cx);
                        }
                        cx.stop_propagation();
                        return;
                    }
                    "k" => {
                        // Cmd+K clear scrollback & viewport (classic iTerm2 shortcut!)
                        {
                            let mut term = self.backend.term.lock();
                            term.clear_screen(alacritty_terminal::vte::ansi::ClearMode::Saved);
                        }
                        self.backend.write_bytes(vec![0x0c]); // Ctrl+L redraw prompt
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    _ => {}
                }
            }
            // Let other Cmd shortcuts propagate up to AppShell
            return;
        }

        // Ctrl+V in Codex CLI reads the macOS clipboard directly; mirror-record any image so `[Image #N]` is clickable!
        if ks.modifiers.control
            && !ks.modifiers.alt
            && !ks.modifiers.platform
            && ks.key.eq_ignore_ascii_case("v")
        {
            if let Some(item) = cx.read_from_clipboard() {
                self.record_clipboard_images(&item, cx);
            }
        }

        let mode = *self.backend.term.lock().mode();
        if let Some(bytes) = encode_non_printable_or_modified_key(ks, mode) {
            // Scroll back to bottom when typing
            {
                let mut term = self.backend.term.lock();
                if term.grid().display_offset() > 0 {
                    term.scroll_display(Scroll::Bottom);
                }
                term.selection = None;
            }
            self.backend.write_bytes(bytes);
            cx.notify();
            cx.stop_propagation();
        }
        // Plain printable keys (no Ctrl/Alt/Cmd) fall through to GPUI's EntityInputHandler (IME)!
    }

    fn snapshot(&self) -> Snapshot {
        let term = self.backend.term.lock();
        let content = term.renderable_content();
        let cols = term.columns();
        let rows = term.screen_lines();
        let display_offset = content.display_offset;
        let history_size = term.grid().history_size();
        let selection = content.selection;
        let mode = content.mode;

        let cursor_point = content.cursor.point;
        let cursor_row_i32 = cursor_point.line.0 + display_offset as i32;
        let cursor_row = if cursor_row_i32 >= 0 && (cursor_row_i32 as usize) < rows {
            Some(cursor_row_i32 as usize)
        } else {
            None
        };
        let cursor_col = cursor_point.column.0.min(cols.saturating_sub(1));
        let cursor_shape = if mode.contains(TermMode::SHOW_CURSOR) {
            content.cursor.shape
        } else {
            CursorShape::Hidden
        };

        let mut cells = Vec::with_capacity(cols * rows / 2);
        for indexed in content.display_iter {
            let row_i32 = indexed.point.line.0 + display_offset as i32;
            if row_i32 < 0 || (row_i32 as usize) >= rows {
                continue;
            }
            let row = row_i32 as usize;
            let col = indexed.point.column.0;
            let cell = indexed.cell;
            let flags = cell.flags;

            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }

            let selected = selection
                .as_ref()
                .is_some_and(|sel| sel.contains_cell(&indexed, cursor_point, cursor_shape));

            let dim = flags.contains(Flags::DIM);
            let mut fg = self.theme.resolve_term_color(cell.fg, true, dim);
            let mut bg = self.theme.resolve_term_color(cell.bg, false, false);

            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }

            let is_default_bg = bg == self.theme.term_bg;
            let is_blank = cell.c == ' '
                && cell.zerowidth().is_none()
                && !flags.intersects(
                    Flags::UNDERLINE
                        | Flags::DOUBLE_UNDERLINE
                        | Flags::UNDERCURL
                        | Flags::DOTTED_UNDERLINE
                        | Flags::DASHED_UNDERLINE
                        | Flags::STRIKEOUT,
                );

            if is_blank && is_default_bg && !selected {
                continue;
            }

            cells.push(PaintedCell {
                row,
                col,
                ch: cell.c,
                zerowidth: cell.zerowidth().map(|z| z.to_vec()),
                fg,
                bg,
                flags,
                selected,
            });
        }

        let images = self
            .backend
            .active_images(mode.contains(TermMode::ALT_SCREEN));

        Snapshot {
            rows,
            display_offset,
            history_size,
            cursor_col,
            cursor_row,
            cursor_shape,
            cells,
            images,
        }
    }
}

impl EntityInputHandler for TerminalView {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        self.marked_text.clone()
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let len = self
            .marked_text
            .as_ref()
            .map(|s| s.encode_utf16().count())
            .unwrap_or(0);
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
        self.marked_text.as_ref().map(|s| 0..s.encode_utf16().count())
    }

    fn unmark_text(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.marked_text.take().is_some() {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        text: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked_text = None;
        if !text.is_empty() {
            {
                let mut term = self.backend.term.lock();
                if term.grid().display_offset() > 0 {
                    term.scroll_display(Scroll::Bottom);
                }
                term.selection = None;
            }
            self.backend.write_bytes(text.as_bytes().to_vec());
        }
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
        if new_text.is_empty() {
            self.marked_text = None;
        } else {
            self.marked_text = Some(new_text.to_string());
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        _element_bounds: Bounds<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(self.cursor_screen_bounds)
    }

    fn character_index_for_point(
        &mut self,
        _point: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        Some(0)
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity().clone();
        let focus_handle = self.focus_handle.clone();

        div()
            .id(SharedString::from(format!("term-{}", self.id)))
            .size_full()
            .bg(self.theme.term_bg)
            .cursor(if self.hovered_link.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .track_focus(&focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::handle_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::handle_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::handle_mouse_up))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .on_drop(cx.listener(|view, ext: &ExternalPaths, window, cx| {
                window.focus(&view.focus_handle, cx);
                view.track_pasted_images(ext.paths(), cx);
                let formatted = format_paths_for_paste(ext.paths());
                if !formatted.is_empty() {
                    view.paste_text(&formatted);
                }
            }))
            .relative()
            .child(TerminalCanvas {
                entity,
                focus_handle,
            })
    }
}

struct TerminalCanvas {
    entity: Entity<TerminalView>,
    focus_handle: FocusHandle,
}

struct CanvasPrepaint {
    metrics: CellMetrics,
}

impl Element for TerminalCanvas {
    type RequestLayoutState = ();
    type PrepaintState = CanvasPrepaint;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = relative(1.0).into();
        style.size.height = relative(1.0).into();
        let layout_id = window.request_layout(style, [], cx);
        (layout_id, ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let metrics = self.entity.read(cx).measure_metrics(window);
        let padding_x = px(16.0);
        let padding_y = px(12.0);
        let usable_w = (bounds.size.width - padding_x).max(metrics.cell_width * 2.0);
        let usable_h = (bounds.size.height - padding_y).max(metrics.line_height * 2.0);

        let cols = (f32::from(usable_w) / f32::from(metrics.cell_width)).floor() as usize;
        let rows = (f32::from(usable_h) / f32::from(metrics.line_height)).floor() as usize;

        self.entity.update(cx, |view, _| {
            view.last_bounds = bounds;
            view.last_metrics = metrics;
            view.backend.resize(
                cols.max(2),
                rows.max(2),
                f32::from(metrics.cell_width).round() as u16,
                f32::from(metrics.line_height).round() as u16,
            );
        });

        CanvasPrepaint { metrics }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        // Register native IME handler while focused
        window.handle_input(
            &self.focus_handle,
            ElementInputHandler::new(bounds, self.entity.clone()),
            cx,
        );

        let metrics = prepaint.metrics;
        let padding_x = px(8.0);
        let padding_y = px(6.0);
        let origin_x = bounds.origin.x + padding_x;
        let origin_y = bounds.origin.y + padding_y;

        let (snapshot, theme, font_family, marked_text, hovered_link) = {
            let view = self.entity.read(cx);
            (
                view.snapshot(),
                view.theme.clone(),
                view.font_family.clone(),
                view.marked_text.clone(),
                view.hovered_link.clone(),
            )
        };
        let is_focused = self.focus_handle.is_focused(window);

        // 1. Canvas background
        window.paint_quad(fill(bounds, theme.term_bg));

        // 2. Group cells by row for batched background + text run rendering
        let mut by_row: Vec<Vec<&PaintedCell>> = vec![Vec::new(); snapshot.rows];
        for cell in &snapshot.cells {
            if cell.row < snapshot.rows {
                by_row[cell.row].push(cell);
            }
        }

        let make_font = |bold: bool, italic: bool| Font {
            family: font_family.clone(),
            features: Default::default(),
            fallbacks: None,
            weight: if bold {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        };

        // Paint backgrounds first (batched per row)
        for (row_idx, row_cells) in by_row.iter().enumerate() {
            if row_cells.is_empty() {
                continue;
            }
            let y = origin_y + metrics.line_height * row_idx as f32;
            let mut run_start_col: Option<usize> = None;
            let mut run_end_col: usize = 0;
            let mut run_bg: Hsla = theme.term_bg;

            for cell in row_cells {
                let width_cols = if cell.flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                };
                let effective_bg = if cell.selected {
                    theme.term_selection_bg
                } else if cell.bg != theme.term_bg {
                    cell.bg
                } else {
                    continue;
                };

                if let Some(start) = run_start_col {
                    if cell.col == run_end_col && effective_bg == run_bg {
                        run_end_col = cell.col + width_cols;
                        continue;
                    }
                    let rect = Bounds::new(
                        point(origin_x + metrics.cell_width * start as f32, y),
                        size(
                            metrics.cell_width * (run_end_col - start) as f32,
                            metrics.line_height,
                        ),
                    );
                    window.paint_quad(fill(rect, run_bg));
                }
                run_start_col = Some(cell.col);
                run_end_col = cell.col + width_cols;
                run_bg = effective_bg;
            }

            if let Some(start) = run_start_col {
                let rect = Bounds::new(
                    point(origin_x + metrics.cell_width * start as f32, y),
                    size(
                        metrics.cell_width * (run_end_col - start) as f32,
                        metrics.line_height,
                    ),
                );
                window.paint_quad(fill(rect, run_bg));
            }
        }

        // 3. Paint text runs (narrow cells batched with force_width = cell_width; wide CJK cells exact at 2*cell_width)
        for (row_idx, row_cells) in by_row.iter().enumerate() {
            if row_cells.is_empty() {
                continue;
            }
            let y = origin_y + metrics.line_height * row_idx as f32;

            let mut i = 0;
            while i < row_cells.len() {
                let cell = row_cells[i];
                let has_underline = cell.flags.intersects(
                    Flags::UNDERLINE
                        | Flags::DOUBLE_UNDERLINE
                        | Flags::UNDERCURL
                        | Flags::DOTTED_UNDERLINE
                        | Flags::DASHED_UNDERLINE,
                );
                let has_strike = cell.flags.contains(Flags::STRIKEOUT);
                if cell.ch == ' ' && cell.zerowidth.is_none() && !has_underline && !has_strike {
                    i += 1;
                    continue;
                }

                let bold = cell.flags.contains(Flags::BOLD);
                let italic = cell.flags.contains(Flags::ITALIC);
                let fg = cell.fg;

                let underline = if has_underline {
                    Some(UnderlineStyle {
                        thickness: px(1.0),
                        color: Some(fg),
                        wavy: cell.flags.contains(Flags::UNDERCURL),
                    })
                } else {
                    None
                };
                let strikethrough = if has_strike {
                    Some(gpui::StrikethroughStyle {
                        thickness: px(1.0),
                        color: Some(fg),
                    })
                } else {
                    None
                };

                // Wide cell (CJK / emoji): paint individually at exact column origin for crisp alignment
                if cell.flags.contains(Flags::WIDE_CHAR) || cell.zerowidth.is_some() {
                    let mut text = String::new();
                    text.push(cell.ch);
                    if let Some(zw) = &cell.zerowidth {
                        for &z in zw {
                            text.push(z);
                        }
                    }
                    let text_len = text.len();
                    let run = TextRun {
                        len: text_len,
                        font: make_font(bold, italic),
                        color: fg,
                        background_color: None,
                        underline,
                        strikethrough,
                    };
                    let force_w = if cell.flags.contains(Flags::WIDE_CHAR) {
                        Some(metrics.cell_width * 2.0)
                    } else {
                        Some(metrics.cell_width)
                    };
                    let shaped = window.text_system().shape_line(
                        SharedString::from(text),
                        metrics.font_size,
                        &[run],
                        force_w,
                    );
                    let pos = point(origin_x + metrics.cell_width * cell.col as f32, y);
                    let _ = shaped.paint(pos, metrics.line_height, TextAlign::Left, None, window, cx);
                    i += 1;
                    continue;
                }

                // Narrow cells: batch contiguous cells with identical visual attributes
                let start_col = cell.col;
                let mut next_col = cell.col + 1;
                let mut text = String::with_capacity(32);
                text.push(cell.ch);
                i += 1;

                while i < row_cells.len() {
                    let c = row_cells[i];
                    if c.col != next_col
                        || c.flags.contains(Flags::WIDE_CHAR)
                        || c.zerowidth.is_some()
                        || c.fg != fg
                        || c.flags.contains(Flags::BOLD) != bold
                        || c.flags.contains(Flags::ITALIC) != italic
                        || c.flags.intersects(
                            Flags::UNDERLINE
                                | Flags::DOUBLE_UNDERLINE
                                | Flags::UNDERCURL
                                | Flags::DOTTED_UNDERLINE
                                | Flags::DASHED_UNDERLINE,
                        ) != has_underline
                        || c.flags.contains(Flags::STRIKEOUT) != has_strike
                    {
                        break;
                    }
                    text.push(c.ch);
                    next_col += 1;
                    i += 1;
                }

                let text_len = text.len();
                let run = TextRun {
                    len: text_len,
                    font: make_font(bold, italic),
                    color: fg,
                    background_color: None,
                    underline,
                    strikethrough,
                };
                let shaped = window.text_system().shape_line(
                    SharedString::from(text),
                    metrics.font_size,
                    &[run],
                    Some(metrics.cell_width),
                );
                let pos = point(origin_x + metrics.cell_width * start_col as f32, y);
                let _ = shaped.paint(pos, metrics.line_height, TextAlign::Left, None, window, cx);
            }
        }

        // 3.2 Paint Kitty Graphics inline images (Codex A.png/B.png preview, yazi, viu, chafa, etc.)
        if !snapshot.images.is_empty() {
            let cw = f32::from(metrics.cell_width).max(1.0);
            let lh = f32::from(metrics.line_height).max(1.0);
            let scale = window.scale_factor().max(1.0);
            let max_w = (f32::from(bounds.size.width) - 16.0).max(cw);
            let max_h = (f32::from(bounds.size.height) - 12.0).max(lh);

            for img in &snapshot.images {
                let row_i32 = if img.alt_screen {
                    img.grid_row
                } else {
                    img.grid_row + snapshot.display_offset as i32
                };
                if row_i32 >= snapshot.rows as i32 {
                    continue;
                }
                let x = origin_x + metrics.cell_width * img.col as f32;
                let y = origin_y + metrics.line_height * row_i32 as f32;

                let nat_w = (img.pixel_width as f32 / scale).max(1.0);
                let nat_h = (img.pixel_height as f32 / scale).max(1.0);
                let aspect = nat_w / nat_h;

                let (box_w, box_h) = match (img.cols, img.rows) {
                    (Some(c), Some(r)) => (c as f32 * cw, r as f32 * lh),
                    (Some(c), None) => {
                        let w = c as f32 * cw;
                        (w, (w / aspect).min(max_h))
                    }
                    (None, Some(r)) => {
                        let h = r as f32 * lh;
                        ((h * aspect).min(max_w), h)
                    }
                    (None, None) => (nat_w.min(max_w), nat_h.min(max_h)),
                };

                // Aspect-fit inside the requested cell box (centered) so images never stretch
                let (draw_w, draw_h) = if box_w / box_h.max(1.0) > aspect {
                    let h = box_h;
                    (h * aspect, h)
                } else {
                    let w = box_w;
                    (w, w / aspect)
                };
                let draw_x = x + px(((box_w - draw_w) * 0.5).max(0.0));
                let draw_y = y + px(((box_h - draw_h) * 0.5).max(0.0));
                let draw_bounds = Bounds::new(point(draw_x, draw_y), size(px(draw_w), px(draw_h)));

                let _ = window.paint_image(
                    draw_bounds,
                    draw_bounds,
                    Corners::all(px(0.0)),
                    img.render_image.clone(),
                    0,
                    false,
                );
            }
        }

        // 3.5 Paint crisp hover underline for clickable terminal links (OSC 8 or http(s)://)
        if let Some(link) = hovered_link {
            if link.row < snapshot.rows && link.col_end >= link.col_start {
                let ul_x = origin_x + metrics.cell_width * link.col_start as f32;
                let ul_w = metrics.cell_width * (link.col_end - link.col_start + 1) as f32;
                let ul_y = origin_y + metrics.line_height * (link.row + 1) as f32 - px(2.0);
                let ul_rect = Bounds::new(point(ul_x, ul_y), size(ul_w, px(1.5)));
                window.paint_quad(fill(ul_rect, theme.accent));
            }
        }

        // 4. Paint cursor & record cursor bounds for macOS IME candidate box placement
        if let Some(cur_row) = snapshot.cursor_row {
            let cur_x = origin_x + metrics.cell_width * snapshot.cursor_col as f32;
            let cur_y = origin_y + metrics.line_height * cur_row as f32;
            let cursor_bounds = Bounds::new(
                point(cur_x, cur_y),
                size(metrics.cell_width, metrics.line_height),
            );
            self.entity.update(cx, |view, _| {
                view.cursor_screen_bounds = cursor_bounds;
            });

            if snapshot.cursor_shape != CursorShape::Hidden {
                if !is_focused {
                    window.paint_quad(outline(cursor_bounds, theme.term_cursor, gpui::BorderStyle::Solid));
                } else {
                    match snapshot.cursor_shape {
                        CursorShape::Block => {
                            let mut c = theme.term_cursor;
                            c.a = 0.72;
                            window.paint_quad(fill(cursor_bounds, c));
                        }
                        CursorShape::HollowBlock => {
                            window.paint_quad(outline(
                                cursor_bounds,
                                theme.term_cursor,
                                gpui::BorderStyle::Solid,
                            ));
                        }
                        CursorShape::Beam => {
                            let beam = Bounds::new(
                                point(cur_x, cur_y),
                                size(px(2.0), metrics.line_height),
                            );
                            window.paint_quad(fill(beam, theme.term_cursor));
                        }
                        CursorShape::Underline => {
                            let ul = Bounds::new(
                                point(cur_x, cur_y + metrics.line_height - px(2.0)),
                                size(metrics.cell_width, px(2.0)),
                            );
                            window.paint_quad(fill(ul, theme.term_cursor));
                        }
                        CursorShape::Hidden => {}
                    }
                }
            }

            // 5. Paint IME preedit (Chinese composition preview) right at the cursor
            if let Some(preedit) = marked_text {
                if !preedit.is_empty() {
                    let run = TextRun {
                        len: preedit.len(),
                        font: make_font(false, false),
                        color: theme.text_primary,
                        background_color: None,
                        underline: Some(UnderlineStyle {
                            thickness: px(1.5),
                            color: Some(theme.accent),
                            wavy: false,
                        }),
                        strikethrough: None,
                    };
                    let shaped = window.text_system().shape_line(
                        SharedString::from(preedit),
                        metrics.font_size,
                        &[run],
                        None,
                    );
                    let preedit_bounds = Bounds::new(
                        point(cur_x, cur_y),
                        size(shaped.width() + px(4.0), metrics.line_height),
                    );
                    window.paint_quad(fill(preedit_bounds, theme.tab_active_bg));
                    let _ = shaped.paint(
                        point(cur_x + px(2.0), cur_y),
                        metrics.line_height,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
        }

        // 6. Subtle scrollback indicator when scrolled up in history
        if snapshot.history_size > 0 && snapshot.display_offset > 0 {
            let total = (snapshot.history_size + snapshot.rows) as f32;
            let track_h = f32::from(bounds.size.height) - 12.0;
            if track_h > 20.0 {
                let thumb_h = ((snapshot.rows as f32 / total) * track_h).clamp(24.0, track_h);
                let ratio_from_top = 1.0 - (snapshot.display_offset as f32 / snapshot.history_size as f32);
                let thumb_y = f32::from(bounds.origin.y) + 6.0 + ratio_from_top * (track_h - thumb_h);
                let thumb_rect = Bounds::new(
                    point(bounds.origin.x + bounds.size.width - px(6.0), px(thumb_y)),
                    size(px(4.0), px(thumb_h)),
                );
                let mut thumb_color = theme.accent;
                thumb_color.a = 0.55;
                window.paint_quad(fill(thumb_rect, thumb_color));
            }
        }
    }
}

/// Encode special keys & Ctrl/Alt combinations to standard xterm/VT sequences.
/// Returns `None` for plain printable keys so macOS IME (`EntityInputHandler`) handles them cleanly.
fn encode_non_printable_or_modified_key(ks: &Keystroke, mode: TermMode) -> Option<Vec<u8>> {
    let ctrl = ks.modifiers.control;
    let alt = ks.modifiers.alt;
    let shift = ks.modifiers.shift;
    let app_cursor = mode.contains(TermMode::APP_CURSOR);

    let mod_param = || -> u8 {
        let mut m = 1u8;
        if shift {
            m += 1;
        }
        if alt {
            m += 2;
        }
        if ctrl {
            m += 4;
        }
        m
    };

    match ks.key.as_str() {
        "enter" => {
            if alt {
                return Some(b"\x1b\r".to_vec());
            }
            // Shift+Enter sends CSI 13;2u / newline for modern AI CLIs (Codex / Claude / agy multi-line prompt!)
            if shift {
                return Some(b"\x1b[13;2u".to_vec());
            }
            return Some(b"\r".to_vec());
        }
        "backspace" => {
            if alt {
                return Some(b"\x1b\x7f".to_vec());
            }
            if ctrl {
                return Some(b"\x08".to_vec());
            }
            return Some(b"\x7f".to_vec());
        }
        "tab" => {
            if shift {
                return Some(b"\x1b[Z".to_vec());
            }
            return Some(b"\t".to_vec());
        }
        "escape" => return Some(b"\x1b".to_vec()),
        "up" | "down" | "right" | "left" => {
            let code = match ks.key.as_str() {
                "up" => 'A',
                "down" => 'B',
                "right" => 'C',
                "left" => 'D',
                _ => unreachable!(),
            };
            let m = mod_param();
            if m > 1 {
                return Some(format!("\x1b[1;{}{}", m, code).into_bytes());
            }
            if app_cursor {
                return Some(format!("\x1bO{}", code).into_bytes());
            }
            return Some(format!("\x1b[{}", code).into_bytes());
        }
        "home" | "end" => {
            let code = if ks.key == "home" { 'H' } else { 'F' };
            let m = mod_param();
            if m > 1 {
                return Some(format!("\x1b[1;{}{}", m, code).into_bytes());
            }
            if app_cursor {
                return Some(format!("\x1bO{}", code).into_bytes());
            }
            return Some(format!("\x1b[{}", code).into_bytes());
        }
        "delete" => {
            let m = mod_param();
            if m > 1 {
                return Some(format!("\x1b[3;{}~", m).into_bytes());
            }
            return Some(b"\x1b[3~".to_vec());
        }
        "insert" => return Some(b"\x1b[2~".to_vec()),
        "pageup" => {
            let m = mod_param();
            if m > 1 {
                return Some(format!("\x1b[5;{}~", m).into_bytes());
            }
            return Some(b"\x1b[5~".to_vec());
        }
        "pagedown" => {
            let m = mod_param();
            if m > 1 {
                return Some(format!("\x1b[6;{}~", m).into_bytes());
            }
            return Some(b"\x1b[6~".to_vec());
        }
        "f1" => return Some(b"\x1bOP".to_vec()),
        "f2" => return Some(b"\x1bOQ".to_vec()),
        "f3" => return Some(b"\x1bOR".to_vec()),
        "f4" => return Some(b"\x1bOS".to_vec()),
        "f5" => return Some(b"\x1b[15~".to_vec()),
        "f6" => return Some(b"\x1b[17~".to_vec()),
        "f7" => return Some(b"\x1b[18~".to_vec()),
        "f8" => return Some(b"\x1b[19~".to_vec()),
        "f9" => return Some(b"\x1b[20~".to_vec()),
        "f10" => return Some(b"\x1b[21~".to_vec()),
        "f11" => return Some(b"\x1b[23~".to_vec()),
        "f12" => return Some(b"\x1b[24~".to_vec()),
        _ => {}
    }

    // Ctrl + key combinations
    if ctrl {
        if let Some(ch) = ks.key.chars().next() {
            if ks.key.len() == 1 {
                let lower = ch.to_ascii_lowercase();
                let byte = match lower {
                    'a'..='z' => Some((lower as u8) - b'a' + 1),
                    '@' | ' ' => Some(0x00),
                    '[' => Some(0x1b),
                    '\\' => Some(0x1c),
                    ']' => Some(0x1d),
                    '^' | '6' => Some(0x1e),
                    '_' | '-' | '/' => Some(0x1f),
                    _ => None,
                };
                if let Some(b) = byte {
                    if alt {
                        return Some(vec![0x1b, b]);
                    }
                    return Some(vec![b]);
                }
            }
        }
    }

    // Option/Alt + ASCII key (Meta prefix ESC + char for word movement Opt+B / Opt+F etc.)
    if alt && !ctrl {
        if ks.key.len() == 1 {
            let mut buf = vec![0x1b];
            buf.extend_from_slice(ks.key.as_bytes());
            return Some(buf);
        }
    }

    None
}

fn find_url_at_col(row_chars: &[(usize, char)], target_col: usize) -> Option<(String, usize, usize)> {
    let mut line = String::with_capacity(row_chars.len());
    let mut byte_to_col: Vec<(usize, usize)> = Vec::with_capacity(row_chars.len());
    for &(col, ch) in row_chars {
        let start_b = line.len();
        line.push(ch);
        byte_to_col.push((start_b, col));
    }

    let mut search_from = 0usize;
    while search_from < line.len() {
        let rest = &line[search_from..];
        let next_http = rest.find("http://").map(|i| (i, 7));
        let next_https = rest.find("https://").map(|i| (i, 8));
        let Some((rel_idx, _)) = (match (next_http, next_https) {
            (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }) else {
            break;
        };

        let start_byte = search_from + rel_idx;
        let mut end_byte = start_byte;
        for (offset, ch) in line[start_byte..].char_indices() {
            if ch.is_whitespace()
                || matches!(ch, '"' | '\'' | '<' | '>' | '`' | '\u{3000}')
                || ch > '\u{007e}'
            {
                break;
            }
            end_byte = start_byte + offset + ch.len_utf8();
        }

        // Trim common trailing punctuation (e.g. `https://example.com).`)
        while end_byte > start_byte {
            let slice = &line[start_byte..end_byte];
            let Some(last_ch) = slice.chars().next_back() else {
                break;
            };
            if matches!(last_ch, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}') {
                end_byte -= last_ch.len_utf8();
            } else {
                break;
            }
        }

        let start_col = byte_to_col
            .iter()
            .find(|(b, _)| *b == start_byte)
            .map(|(_, c)| *c)?;
        let end_col = byte_to_col
            .iter()
            .rev()
            .find(|(b, _)| *b < end_byte)
            .map(|(_, c)| *c)?;

        if target_col >= start_col && target_col <= end_col && end_byte > start_byte + 8 {
            return Some((line[start_byte..end_byte].to_string(), start_col, end_col));
        }

        search_from = end_byte.max(start_byte + 1);
    }

    None
}

fn format_paths_for_paste(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| {
            let s = p.to_string_lossy();
            let mut out = String::with_capacity(s.len());
            for ch in s.chars() {
                if matches!(
                    ch,
                    ' ' | '\\' | '\'' | '"' | '(' | ')' | '[' | ']' | '&' | ';' | '$' | '!' | '*' | '?' | '#'
                ) {
                    out.push('\\');
                }
                out.push(ch);
            }
            out
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn save_clipboard_image_to_temp(format: ImageFormat, bytes: &[u8]) -> Option<PathBuf> {
    use std::time::{SystemTime, UNIX_EPOCH};

    if bytes.is_empty() {
        return None;
    }

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join("one-clipboard");
    let _ = std::fs::create_dir_all(&dir);

    let ext = match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Svg => "svg",
        _ => "png",
    };

    let raw_path = dir.join(format!("paste-{}.{}", ts, ext));
    std::fs::write(&raw_path, bytes).ok()?;

    // Convert TIFF/BMP screenshots to universal PNG on macOS so all AI CLIs (agy/codex/claude) accept them
    #[cfg(target_os = "macos")]
    if matches!(format, ImageFormat::Tiff | ImageFormat::Bmp) {
        let png_path = dir.join(format!("paste-{}.png", ts));
        let status = std::process::Command::new("/usr/bin/sips")
            .args(["-s", "format", "png"])
            .arg(&raw_path)
            .arg("--out")
            .arg(&png_path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        if status.is_ok_and(|s| s.success()) && png_path.is_file() {
            let _ = std::fs::remove_file(&raw_path);
            return Some(png_path);
        }
    }

    Some(raw_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Modifiers;

    fn ks(key: &str, mods: Modifiers) -> Keystroke {
        Keystroke {
            modifiers: mods,
            key: key.to_string(),
            key_char: None,
        }
    }

    #[test]
    fn encodes_terminal_control_and_nav_keys() {
        let normal = TermMode::NONE;
        let app_cursor = TermMode::APP_CURSOR;

        // Ctrl+C -> ETX (0x03)
        let ctrl = Modifiers {
            control: true,
            ..Default::default()
        };
        assert_eq!(
            encode_non_printable_or_modified_key(&ks("c", ctrl), normal),
            Some(vec![0x03])
        );

        // Shift+Enter -> CSI 13;2u (multi-line prompt in AI CLIs)
        let shift = Modifiers {
            shift: true,
            ..Default::default()
        };
        assert_eq!(
            encode_non_printable_or_modified_key(&ks("enter", shift), normal),
            Some(b"\x1b[13;2u".to_vec())
        );

        // Up arrow normal vs app cursor
        assert_eq!(
            encode_non_printable_or_modified_key(&ks("up", Modifiers::default()), normal),
            Some(b"\x1b[A".to_vec())
        );
        assert_eq!(
            encode_non_printable_or_modified_key(&ks("up", Modifiers::default()), app_cursor),
            Some(b"\x1bOA".to_vec())
        );

        // Option+B -> Meta+b (word backward)
        let alt = Modifiers {
            alt: true,
            ..Default::default()
        };
        assert_eq!(
            encode_non_printable_or_modified_key(&ks("b", alt), normal),
            Some(b"\x1bb".to_vec())
        );

        // Plain printable keys return None so macOS IME handles ASCII & Chinese seamlessly
        assert_eq!(
            encode_non_printable_or_modified_key(&ks("a", Modifiers::default()), normal),
            None
        );
    }

    #[test]
    fn formats_paths_for_terminal_paste() {
        assert_eq!(
            format_paths_for_paste(&[PathBuf::from("/tmp/one-clipboard/paste-1.png")]),
            "/tmp/one-clipboard/paste-1.png"
        );
        assert_eq!(
            format_paths_for_paste(&[PathBuf::from("/Users/me/My Shots/screen 1.png")]),
            "/Users/me/My\\ Shots/screen\\ 1.png"
        );
    }

    #[test]
    fn detects_plain_http_urls_and_trims_punctuation() {
        let s = "预览: http://fir.yaooqu.com/gdyepm9f?release_id=6b1be0bef94548392ff8ccd2。";
        let chars: Vec<(usize, char)> = s.chars().enumerate().collect();
        let (url, start, end) = find_url_at_col(&chars, 12).unwrap();
        assert_eq!(
            url,
            "http://fir.yaooqu.com/gdyepm9f?release_id=6b1be0bef94548392ff8ccd2"
        );
        assert!(start <= 12 && 12 <= end);
        assert!(find_url_at_col(&chars, 0).is_none());
    }

    #[test]
    fn detects_image_placeholder_tags_on_row() {
        let s = "> /Users/me/base-2.apk [Image #1] [Image #2]";
        let chars: Vec<(usize, char)> = s.chars().enumerate().collect();
        let (idx1, s1, e1) = find_image_tag_at_col(&chars, 26).unwrap();
        assert_eq!(idx1, 1);
        assert_eq!(&s[s1..=e1], "[Image #1]");

        let (idx2, s2, e2) = find_image_tag_at_col(&chars, 38).unwrap();
        assert_eq!(idx2, 2);
        assert_eq!(&s[s2..=e2], "[Image #2]");

        assert!(find_image_tag_at_col(&chars, 5).is_none());
    }
}

/// Detect `[Image #N]` (1-based index) on a terminal row at `target_col`.
fn find_image_tag_at_col(row_chars: &[(usize, char)], target_col: usize) -> Option<(usize, usize, usize)> {
    let text: String = row_chars.iter().map(|(_, c)| *c).collect();
    let mut search_from = 0usize;
    while let Some(rel_start) = text[search_from..].find("[Image #") {
        let byte_start = search_from + rel_start;
        let after_prefix = byte_start + "[Image #".len();
        if let Some(rel_close) = text[after_prefix..].find(']') {
            let num_str = &text[after_prefix..after_prefix + rel_close];
            let byte_end = after_prefix + rel_close; // index of ']'
            if !num_str.is_empty() && num_str.bytes().all(|b| b.is_ascii_digit()) {
                if let Ok(idx) = num_str.parse::<usize>() {
                    let char_start = text[..byte_start].chars().count();
                    let char_end = text[..byte_end].chars().count();
                    let col_start = row_chars.get(char_start)?.0;
                    let col_end = row_chars.get(char_end)?.0;
                    if target_col >= col_start && target_col <= col_end {
                        return Some((idx, col_start, col_end));
                    }
                }
            }
            search_from = byte_end + 1;
        } else {
            break;
        }
    }
    None
}
