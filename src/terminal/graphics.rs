use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use gpui::RenderImage;
use image::{Frame, RgbaImage};

#[derive(Clone)]
pub struct StoredImage {
    pub id: u32,
    pub render_image: Arc<RenderImage>,
    pub pixel_width: u32,
    pub pixel_height: u32,
}

#[derive(Clone)]
pub struct ImagePlacement {
    pub image_id: u32,
    pub placement_id: u32,
    pub render_image: Arc<RenderImage>,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub grid_row: i32,
    pub col: usize,
    pub cols: Option<usize>,
    pub rows: Option<usize>,
    pub alt_screen: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StreamSegment {
    TerminalBytes(Vec<u8>),
    KittyApc(Vec<u8>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParserState {
    Normal,
    SawEsc,
    SawApc,
    InKitty,
    InKittySawEsc,
}

/// Streaming byte-level splitter that cleanly extracts Kitty Graphics APC sequences
/// (`ESC _ G ... ESC \`) while keeping all other terminal bytes in exact order.
pub struct KittyStreamParser {
    state: ParserState,
    kitty_buf: Vec<u8>,
}

impl Default for KittyStreamParser {
    fn default() -> Self {
        Self::new()
    }
}

impl KittyStreamParser {
    pub fn new() -> Self {
        Self {
            state: ParserState::Normal,
            kitty_buf: Vec::new(),
        }
    }

    pub fn feed(&mut self, input: &[u8]) -> Vec<StreamSegment> {
        let mut out = Vec::new();
        let mut normal = Vec::new();

        for &b in input {
            match self.state {
                ParserState::Normal => {
                    if b == 0x1b {
                        self.state = ParserState::SawEsc;
                    } else {
                        normal.push(b);
                    }
                }
                ParserState::SawEsc => {
                    if b == b'_' {
                        self.state = ParserState::SawApc;
                    } else if b == 0x1b {
                        normal.push(0x1b);
                    } else {
                        normal.push(0x1b);
                        normal.push(b);
                        self.state = ParserState::Normal;
                    }
                }
                ParserState::SawApc => {
                    if b == b'G' {
                        if !normal.is_empty() {
                            out.push(StreamSegment::TerminalBytes(std::mem::take(&mut normal)));
                        }
                        self.kitty_buf.clear();
                        self.state = ParserState::InKitty;
                    } else {
                        normal.push(0x1b);
                        normal.push(b'_');
                        if b == 0x1b {
                            self.state = ParserState::SawEsc;
                        } else {
                            normal.push(b);
                            self.state = ParserState::Normal;
                        }
                    }
                }
                ParserState::InKitty => {
                    if b == 0x1b {
                        self.state = ParserState::InKittySawEsc;
                    } else if b == 0x07 {
                        // Tolerate BEL terminator as well
                        out.push(StreamSegment::KittyApc(std::mem::take(&mut self.kitty_buf)));
                        self.state = ParserState::Normal;
                    } else {
                        // Guard against runaway malformed APC (> 64MB)
                        if self.kitty_buf.len() < 64 * 1024 * 1024 {
                            self.kitty_buf.push(b);
                        }
                    }
                }
                ParserState::InKittySawEsc => {
                    if b == b'\\' {
                        out.push(StreamSegment::KittyApc(std::mem::take(&mut self.kitty_buf)));
                        self.state = ParserState::Normal;
                    } else if b == 0x1b {
                        self.kitty_buf.push(0x1b);
                    } else {
                        self.kitty_buf.push(0x1b);
                        self.kitty_buf.push(b);
                        self.state = ParserState::InKitty;
                    }
                }
            }
        }

        if !normal.is_empty() {
            out.push(StreamSegment::TerminalBytes(normal));
        }
        out
    }
}

struct PendingChunk {
    params: HashMap<String, String>,
    payload: Vec<u8>,
}

pub struct GraphicsState {
    images: HashMap<u32, StoredImage>,
    image_order: Vec<u32>,
    placements: Vec<ImagePlacement>,
    next_auto_id: u32,
    pending: Option<PendingChunk>,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self::new()
    }
}

impl GraphicsState {
    pub fn new() -> Self {
        Self {
            images: HashMap::new(),
            image_order: Vec::new(),
            placements: Vec::new(),
            next_auto_id: 1_000_000,
            pending: None,
        }
    }

    pub fn placements_for_screen(&self, alt_screen: bool) -> Vec<ImagePlacement> {
        self.placements
            .iter()
            .filter(|p| p.alt_screen == alt_screen)
            .cloned()
            .collect()
    }

    pub fn clear_screen_placements(&mut self, alt_screen: bool) {
        self.placements.retain(|p| p.alt_screen != alt_screen);
    }

    /// Process a single Kitty Graphics APC payload (the bytes between `ESC _ G` and `ESC \`).
    /// Returns an optional response escape sequence to write back to the PTY.
    pub fn handle_command(
        &mut self,
        raw: &[u8],
        cursor_row: i32,
        cursor_col: usize,
        alt_screen: bool,
    ) -> Option<Vec<u8>> {
        let (ctrl_bytes, payload_bytes) = match raw.iter().position(|&b| b == b';') {
            Some(idx) => (&raw[..idx], &raw[idx + 1..]),
            None => (raw, &[][..]),
        };

        let mut params = parse_control_params(ctrl_bytes);
        let more_chunks = params.get("m").map(|v| v == "1").unwrap_or(false);

        let final_payload = if let Some(mut pending) = self.pending.take() {
            pending.payload.extend_from_slice(payload_bytes);
            if more_chunks {
                self.pending = Some(pending);
                return None;
            }
            // Merge any override keys from final chunk, keeping initial chunk's metadata
            for (k, v) in params {
                pending.params.entry(k).or_insert(v);
            }
            params = pending.params;
            pending.payload
        } else if more_chunks {
            self.pending = Some(PendingChunk {
                params,
                payload: payload_bytes.to_vec(),
            });
            return None;
        } else {
            payload_bytes.to_vec()
        };

        let action = params.get("a").map(|s| s.as_str()).unwrap_or("t");
        let quiet: u8 = params
            .get("q")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let req_id: u32 = params
            .get("i")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let placement_id: u32 = params
            .get("p")
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);

        match action {
            "q" => {
                // Capability query: reply OK so Codex / yazi / viu enables Kitty Graphics!
                if quiet >= 2 {
                    return None;
                }
                let id = if req_id > 0 { req_id } else { 1 };
                return Some(format!("\x1b_Gi={};OK\x1b\\", id).into_bytes());
            }
            "d" => {
                let d = params.get("d").map(|s| s.as_str()).unwrap_or("a");
                match d {
                    "a" | "A" => {
                        self.placements.retain(|p| p.alt_screen != alt_screen);
                        if d == "A" {
                            self.images.clear();
                            self.image_order.clear();
                        }
                    }
                    "i" | "I" => {
                        if req_id > 0 {
                            self.placements.retain(|p| p.image_id != req_id);
                            if d == "I" {
                                self.images.remove(&req_id);
                                self.image_order.retain(|&id| id != req_id);
                            }
                        }
                    }
                    "p" | "P" => {
                        self.placements.retain(|p| {
                            !(p.image_id == req_id && (placement_id == 0 || p.placement_id == placement_id))
                        });
                    }
                    "c" | "C" => {
                        self.placements.retain(|p| {
                            if p.alt_screen != alt_screen {
                                return true;
                            }
                            let h = p.rows.unwrap_or(1) as i32;
                            let w = p.cols.unwrap_or(1);
                            let in_row = cursor_row >= p.grid_row && cursor_row < p.grid_row + h;
                            let in_col = cursor_col >= p.col && cursor_col < p.col + w;
                            !(in_row && in_col)
                        });
                    }
                    "x" | "X" => {
                        if let Some(x) = params.get("x").and_then(|s| s.parse::<usize>().ok()) {
                            let target_col = x.saturating_sub(1);
                            self.placements.retain(|p| {
                                if p.alt_screen != alt_screen {
                                    return true;
                                }
                                let w = p.cols.unwrap_or(1);
                                !(target_col >= p.col && target_col < p.col + w)
                            });
                        }
                    }
                    "y" | "Y" => {
                        if let Some(y) = params.get("y").and_then(|s| s.parse::<i32>().ok()) {
                            let target_row = y.saturating_sub(1);
                            self.placements.retain(|p| {
                                if p.alt_screen != alt_screen {
                                    return true;
                                }
                                let h = p.rows.unwrap_or(1) as i32;
                                !(target_row >= p.grid_row && target_row < p.grid_row + h)
                            });
                        }
                    }
                    _ => {
                        self.placements.retain(|p| p.alt_screen != alt_screen);
                    }
                }
                return None;
            }
            "p" => {
                // Display an already-transmitted image
                if let Some(stored) = self.images.get(&req_id).cloned() {
                    let cols = params.get("c").and_then(|s| s.parse::<usize>().ok()).filter(|&n| n > 0);
                    let rows = params.get("r").and_then(|s| s.parse::<usize>().ok()).filter(|&n| n > 0);
                    self.add_placement(ImagePlacement {
                        image_id: stored.id,
                        placement_id,
                        render_image: stored.render_image,
                        pixel_width: stored.pixel_width,
                        pixel_height: stored.pixel_height,
                        grid_row: cursor_row,
                        col: cursor_col,
                        cols,
                        rows,
                        alt_screen,
                    });
                    if quiet == 0 && req_id > 0 {
                        return Some(format!("\x1b_Gi={};OK\x1b\\", req_id).into_bytes());
                    }
                }
                return None;
            }
            "t" | "T" => {
                let format: u32 = params
                    .get("f")
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(32);
                let medium = params.get("t").map(|s| s.as_str()).unwrap_or("d");
                let raw_bytes = match decode_kitty_medium(medium, &final_payload) {
                    Some(b) => b,
                    None => return None,
                };
                let src_w = params.get("s").and_then(|s| s.parse::<u32>().ok());
                let src_h = params.get("v").and_then(|s| s.parse::<u32>().ok());
                let Some((render_image, pixel_width, pixel_height)) =
                    decode_image_to_render_image(format, &raw_bytes, src_w, src_h)
                else {
                    return None;
                };

                let id = if req_id > 0 {
                    req_id
                } else {
                    self.next_auto_id = self.next_auto_id.wrapping_add(1);
                    self.next_auto_id
                };

                let stored = StoredImage {
                    id,
                    render_image: render_image.clone(),
                    pixel_width,
                    pixel_height,
                };
                self.store_image(stored);

                if action == "T" {
                    let cols = params.get("c").and_then(|s| s.parse::<usize>().ok()).filter(|&n| n > 0);
                    let rows = params.get("r").and_then(|s| s.parse::<usize>().ok()).filter(|&n| n > 0);
                    self.add_placement(ImagePlacement {
                        image_id: id,
                        placement_id,
                        render_image,
                        pixel_width,
                        pixel_height,
                        grid_row: cursor_row,
                        col: cursor_col,
                        cols,
                        rows,
                        alt_screen,
                    });
                }

                if quiet == 0 && req_id > 0 {
                    return Some(format!("\x1b_Gi={};OK\x1b\\", req_id).into_bytes());
                }
                return None;
            }
            _ => None,
        }
    }

    fn store_image(&mut self, img: StoredImage) {
        let id = img.id;
        self.images.insert(id, img);
        self.image_order.retain(|&x| x != id);
        self.image_order.push(id);
        while self.image_order.len() > 48 {
            let oldest = self.image_order.remove(0);
            self.images.remove(&oldest);
        }
    }

    fn add_placement(&mut self, placement: ImagePlacement) {
        // Replace any existing placement at the exact same grid anchor or same (image_id, placement_id)
        self.placements.retain(|p| {
            let same_id = placement.placement_id > 0
                && p.image_id == placement.image_id
                && p.placement_id == placement.placement_id;
            let same_anchor = p.alt_screen == placement.alt_screen
                && p.grid_row == placement.grid_row
                && p.col == placement.col;
            !same_id && !same_anchor
        });
        self.placements.push(placement);
        if self.placements.len() > 64 {
            let overflow = self.placements.len() - 64;
            self.placements.drain(0..overflow);
        }
    }
}

fn parse_control_params(ctrl: &[u8]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let s = String::from_utf8_lossy(ctrl);
    for pair in s.split(',') {
        if let Some((k, v)) = pair.split_once('=') {
            let k = k.trim();
            if !k.is_empty() {
                map.insert(k.to_string(), v.trim().to_string());
            }
        }
    }
    map
}

fn decode_base64_clean(data: &[u8]) -> Option<Vec<u8>> {
    let cleaned: Vec<u8> = data
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    BASE64.decode(&cleaned).ok()
}

fn decode_kitty_medium(medium: &str, payload: &[u8]) -> Option<Vec<u8>> {
    match medium {
        "d" => decode_base64_clean(payload),
        "f" | "t" => {
            let path_bytes = decode_base64_clean(payload)?;
            let path_str = String::from_utf8(path_bytes).ok()?;
            let path = PathBuf::from(path_str.trim());
            let bytes = std::fs::read(&path).ok()?;
            if medium == "t" {
                let s = path.to_string_lossy();
                if s.starts_with("/tmp/") || s.starts_with("/var/folders/") {
                    let _ = std::fs::remove_file(&path);
                }
            }
            Some(bytes)
        }
        _ => None,
    }
}

fn rgba_to_render_image(mut rgba: RgbaImage) -> (Arc<RenderImage>, u32, u32) {
    let (w, h) = rgba.dimensions();
    // GPUI RenderImage expects BGRA pixel layout on macOS Metal
    for px in rgba.pixels_mut() {
        px.0.swap(0, 2);
    }
    let frame = Frame::new(rgba);
    (Arc::new(RenderImage::new(vec![frame])), w, h)
}

fn decode_image_to_render_image(
    format: u32,
    raw: &[u8],
    width: Option<u32>,
    height: Option<u32>,
) -> Option<(Arc<RenderImage>, u32, u32)> {
    match format {
        100 => {
            let dyn_img = image::load_from_memory(raw).ok()?;
            Some(rgba_to_render_image(dyn_img.to_rgba8()))
        }
        32 => {
            let (w, h) = (width?, height?);
            let rgba = RgbaImage::from_raw(w, h, raw.to_vec())?;
            Some(rgba_to_render_image(rgba))
        }
        24 => {
            let (w, h) = (width?, height?);
            let expected = (w as usize).checked_mul(h as usize)?.checked_mul(3)?;
            if raw.len() < expected {
                return None;
            }
            let mut rgba_bytes = Vec::with_capacity((w as usize) * (h as usize) * 4);
            for chunk in raw[..expected].chunks_exact(3) {
                rgba_bytes.push(chunk[0]);
                rgba_bytes.push(chunk[1]);
                rgba_bytes.push(chunk[2]);
                rgba_bytes.push(255);
            }
            let rgba = RgbaImage::from_raw(w, h, rgba_bytes)?;
            Some(rgba_to_render_image(rgba))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_kitty_apc_across_chunk_boundaries() {
        let mut parser = KittyStreamParser::new();
        let segs1 = parser.feed(b"hello \x1b");
        assert_eq!(segs1, vec![StreamSegment::TerminalBytes(b"hello ".to_vec())]);

        let segs2 = parser.feed(b"_Gi=31,a=q;AA");
        assert!(segs2.is_empty());

        let segs3 = parser.feed(b"AA\x1b\\world");
        assert_eq!(
            segs3,
            vec![
                StreamSegment::KittyApc(b"i=31,a=q;AAAA".to_vec()),
                StreamSegment::TerminalBytes(b"world".to_vec()),
            ]
        );
    }

    #[test]
    fn replies_ok_to_codex_kitty_capability_query() {
        let mut gfx = GraphicsState::new();
        let resp = gfx.handle_command(b"i=31,s=1,v=1,a=q,t=d,f=24;AAAA", 0, 0, false);
        assert_eq!(resp, Some(b"\x1b_Gi=31;OK\x1b\\".to_vec()));
    }

    #[test]
    fn transmits_displays_and_deletes_raw_rgba_image() {
        let mut gfx = GraphicsState::new();
        // 1x1 red pixel RGBA = [255, 0, 0, 255] -> base64 "/wAA/w=="
        let payload = b"a=T,t=d,f=32,s=1,v=1,c=10,r=5,i=7,q=2;/wAA/w==";
        let resp = gfx.handle_command(payload, 3, 20, true);
        assert!(resp.is_none());

        let placements = gfx.placements_for_screen(true);
        assert_eq!(placements.len(), 1);
        assert_eq!(placements[0].image_id, 7);
        assert_eq!(placements[0].grid_row, 3);
        assert_eq!(placements[0].col, 20);
        assert_eq!(placements[0].cols, Some(10));
        assert_eq!(placements[0].rows, Some(5));

        // Delete all placements on alt screen
        gfx.handle_command(b"a=d,d=a", 0, 0, true);
        assert!(gfx.placements_for_screen(true).is_empty());
    }
}
