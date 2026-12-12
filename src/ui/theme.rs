use gpui::{Hsla, Rgba, hsla};

#[derive(Clone, Debug)]
pub struct Theme {
    pub app_bg: Hsla,
    pub titlebar_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub project_group_bg: Hsla,
    pub project_row_bg: Hsla,
    pub project_row_hover: Hsla,
    pub session_row_bg: Hsla,
    pub session_row_hover: Hsla,
    pub session_row_active: Hsla,
    pub pane_bg: Hsla,
    pub pane_header_bg: Hsla,
    pub tab_active_bg: Hsla,
    pub tab_hover_bg: Hsla,
    pub border: Hsla,
    pub border_focused: Hsla,
    pub divider: Hsla,
    pub divider_hover: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub status_running: Hsla,
    pub status_attention: Hsla,
    pub status_idle: Hsla,
    pub status_exited: Hsla,
    pub git_branch_bg: Hsla,
    pub git_branch_fg: Hsla,
    pub danger: Hsla,

    // Terminal colors
    pub term_bg: Hsla,
    pub term_fg: Hsla,
    pub term_cursor: Hsla,
    pub term_selection_bg: Hsla,
    pub ansi: [Hsla; 16],
}

pub fn rgb(hex: u32) -> Hsla {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

pub fn rgba(hex: u32, alpha: f32) -> Hsla {
    Rgba {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: alpha,
    }
    .into()
}

pub fn rgb_u8(r: u8, g: u8, b: u8) -> Hsla {
    Rgba {
        r: r as f32 / 255.0,
        g: g as f32 / 255.0,
        b: b as f32 / 255.0,
        a: 1.0,
    }
    .into()
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            app_bg: rgb(0x0f1117),
            titlebar_bg: rgb(0x131620),
            sidebar_bg: rgb(0x11141e),
            project_group_bg: rgb(0x161a27),
            project_row_bg: rgb(0x1e2436),
            project_row_hover: rgb(0x252c42),
            session_row_bg: rgb(0x1a1f2e),
            session_row_hover: rgb(0x21283c),
            session_row_active: rgb(0x273049),
            pane_bg: rgb(0x0e1017),
            pane_header_bg: rgb(0x151823),
            tab_active_bg: rgb(0x1f2436),
            tab_hover_bg: rgb(0x1b2030),
            border: rgb(0x24293b),
            border_focused: rgb(0x5b82f6),
            divider: rgb(0x202536),
            divider_hover: rgb(0x5b82f6),
            text_primary: rgb(0xe6edf7),
            text_secondary: rgb(0x9aa6bf),
            text_muted: rgb(0x64708a),
            accent: rgb(0x6b8cff),
            accent_soft: rgba(0x6b8cff, 0.16),
            status_running: rgb(0x34d399),
            status_attention: rgb(0xf59e0b),
            status_idle: rgb(0x64748b),
            status_exited: rgb(0xf87171),
            git_branch_bg: rgba(0x818cf8, 0.14),
            git_branch_fg: rgb(0xa5b4fc),
            danger: rgb(0xf87171),

            term_bg: rgb(0x0e1017),
            term_fg: rgb(0xe2e8f0),
            term_cursor: rgb(0x7aa2f7),
            term_selection_bg: rgba(0x5b82f6, 0.34),
            ansi: [
                rgb(0x1d202f), // 0 Black
                rgb(0xf7768e), // 1 Red
                rgb(0x73daca), // 2 Green
                rgb(0xe0af68), // 3 Yellow
                rgb(0x7aa2f7), // 4 Blue
                rgb(0xbb9af7), // 5 Magenta
                rgb(0x7dcfff), // 6 Cyan
                rgb(0xc0caf5), // 7 White
                rgb(0x565f89), // 8 Bright Black
                rgb(0xff7a93), // 9 Bright Red
                rgb(0x9ece6a), // 10 Bright Green
                rgb(0xffd080), // 11 Bright Yellow
                rgb(0x8db0ff), // 12 Bright Blue
                rgb(0xcab0ff), // 13 Bright Magenta
                rgb(0x9be2ff), // 14 Bright Cyan
                rgb(0xf1f5f9), // 15 Bright White
            ],
        }
    }
}

impl Theme {
    /// Convert an `alacritty_terminal` color to GPUI `Hsla`.
    pub fn resolve_term_color(
        &self,
        color: alacritty_terminal::vte::ansi::Color,
        is_fg: bool,
        dim: bool,
    ) -> Hsla {
        use alacritty_terminal::vte::ansi::{Color, NamedColor};

        let mut resolved = match color {
            Color::Spec(c) => rgb_u8(c.r, c.g, c.b),
            Color::Indexed(idx) => self.indexed_color(idx),
            Color::Named(named) => match named {
                NamedColor::Black => self.ansi[0],
                NamedColor::Red => self.ansi[1],
                NamedColor::Green => self.ansi[2],
                NamedColor::Yellow => self.ansi[3],
                NamedColor::Blue => self.ansi[4],
                NamedColor::Magenta => self.ansi[5],
                NamedColor::Cyan => self.ansi[6],
                NamedColor::White => self.ansi[7],
                NamedColor::BrightBlack => self.ansi[8],
                NamedColor::BrightRed => self.ansi[9],
                NamedColor::BrightGreen => self.ansi[10],
                NamedColor::BrightYellow => self.ansi[11],
                NamedColor::BrightBlue => self.ansi[12],
                NamedColor::BrightMagenta => self.ansi[13],
                NamedColor::BrightCyan => self.ansi[14],
                NamedColor::BrightWhite => self.ansi[15],
                NamedColor::Foreground | NamedColor::BrightForeground => self.term_fg,
                NamedColor::DimForeground => self.dim_color(self.term_fg),
                NamedColor::Background => self.term_bg,
                NamedColor::Cursor => self.term_cursor,
                NamedColor::DimBlack => self.dim_color(self.ansi[0]),
                NamedColor::DimRed => self.dim_color(self.ansi[1]),
                NamedColor::DimGreen => self.dim_color(self.ansi[2]),
                NamedColor::DimYellow => self.dim_color(self.ansi[3]),
                NamedColor::DimBlue => self.dim_color(self.ansi[4]),
                NamedColor::DimMagenta => self.dim_color(self.ansi[5]),
                NamedColor::DimCyan => self.dim_color(self.ansi[6]),
                NamedColor::DimWhite => self.dim_color(self.ansi[7]),
            },
        };

        if dim && is_fg {
            resolved = self.dim_color(resolved);
        }

        resolved
    }

    pub fn indexed_color(&self, idx: u8) -> Hsla {
        match idx {
            0..=15 => self.ansi[idx as usize],
            16..=231 => {
                let v = idx - 16;
                let r = v / 36;
                let g = (v % 36) / 6;
                let b = v % 6;
                let to_u8 = |c: u8| if c == 0 { 0 } else { 55 + c * 40 };
                rgb_u8(to_u8(r), to_u8(g), to_u8(b))
            }
            232..=255 => {
                let gray = 8 + (idx - 232) * 10;
                rgb_u8(gray, gray, gray)
            }
        }
    }

    fn dim_color(&self, c: Hsla) -> Hsla {
        hsla(c.h, c.s * 0.85, (c.l * 0.72).max(0.15), c.a)
    }

    pub fn term_bg_rgb(&self) -> (u8, u8, u8) {
        (0x0e, 0x10, 0x17)
    }

    pub fn term_fg_rgb(&self) -> (u8, u8, u8) {
        (0xe2, 0xe8, 0xf0)
    }
}
