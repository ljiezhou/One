pub mod persistence;

#[derive(Clone, Debug)]
pub struct AppConfig {
    pub font_family: String,
    pub font_size: f32,
    pub line_height_multiplier: f32,
    pub scrollback_lines: usize,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            font_family: default_mono_font().to_string(),
            font_size: 13.5,
            line_height_multiplier: 1.32,
            scrollback_lines: 10_000,
        }
    }
}

fn default_mono_font() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Menlo"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "monospace"
    }
}
