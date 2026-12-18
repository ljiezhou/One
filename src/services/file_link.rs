use std::path::{Path, PathBuf};

use crate::services::ai_conversations::file_uri_to_path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileLinkTarget {
    pub path: PathBuf,
    pub line_start: Option<usize>,
    pub line_end: Option<usize>,
}

/// Parse a `file://` URI (with optional `#L10-L20`, `#L10`, `:10-20`, `:10`)
/// OR a local path (`~/...`, `/...`, or relative path resolved against `base_dir`).
pub fn parse_file_link(raw: &str, base_dir: Option<&Path>) -> Option<FileLinkTarget> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
    {
        return None;
    }

    // 1. Handle `file://...` URI (splitting off `#L...` fragment first!)
    if trimmed.starts_with("file://") {
        let (uri_part, fragment) = match trimmed.split_once('#') {
            Some((u, frag)) => (u, Some(frag)),
            None => (trimmed, None),
        };
        let decoded_path = file_uri_to_path(uri_part)?;
        let decoded_str = decoded_path.to_string_lossy();
        let (clean_path_str, colon_start, colon_end) = split_trailing_line_range(&decoded_str);
        let (frag_start, frag_end) = fragment
            .and_then(parse_fragment_line_range)
            .unwrap_or((None, None));
        let line_start = frag_start.or(colon_start);
        let line_end = frag_end.or(colon_end);

        let path = PathBuf::from(clean_path_str);
        return Some(FileLinkTarget {
            path,
            line_start,
            line_end,
        });
    }

    // 2. Plain path (`~/...`, `/...`, or relative path with `:line` / `:start-end`)
    let (without_frag, fragment) = match trimmed.split_once('#') {
        Some((p, frag)) => (p, Some(frag)),
        None => (trimmed, None),
    };
    let (clean_str, colon_start, colon_end) = split_trailing_line_range(without_frag);
    let (frag_start, frag_end) = fragment
        .and_then(parse_fragment_line_range)
        .unwrap_or((None, None));
    let line_start = frag_start.or(colon_start);
    let line_end = frag_end.or(colon_end);

    let expanded = expand_tilde(clean_str)?;
    let candidate = if expanded.is_absolute() {
        expanded
    } else if let Some(base) = base_dir {
        resolve_relative_with_ancestors(base, &expanded)?
    } else {
        return None;
    };

    if candidate.exists() {
        Some(FileLinkTarget {
            path: candidate,
            line_start,
            line_end,
        })
    } else {
        None
    }
}

/// Resolve a relative path against `base`, or up to 2 ancestor directories
/// (handles terminals currently `cd`'d into a sub-module like `01_camera/com.whale.camera`
/// while referencing a workspace-root doc like `相机反馈归档/工单台账.md`).
fn resolve_relative_with_ancestors(base: &Path, rel: &Path) -> Option<PathBuf> {
    let mut cur = Some(base);
    for _ in 0..3 {
        if let Some(dir) = cur {
            let cand = dir.join(rel);
            if cand.exists() {
                return Some(cand);
            }
            cur = dir.parent();
        } else {
            break;
        }
    }
    None
}

/// Detect a clickable local file path token (e.g. `~/.codex/AGENTS.md:48-52`, `/tmp/a.txt:10`,
/// `src/main.rs:5`) spanning `target_col` on a terminal row.
pub fn find_file_path_at_col(
    row_chars: &[(usize, char)],
    target_col: usize,
    base_dir: Option<&Path>,
) -> Option<(String, usize, usize)> {
    let mut line = String::with_capacity(row_chars.len());
    let mut byte_to_col: Vec<(usize, usize)> = Vec::with_capacity(row_chars.len());
    for &(col, ch) in row_chars {
        let b = line.len();
        line.push(ch);
        byte_to_col.push((b, col));
    }

    // Find the byte index corresponding to `target_col` (supporting 2-column CJK wide chars!)
    let hit_idx = byte_to_col
        .iter()
        .rposition(|(_, c)| *c <= target_col)?;
    let hit_col = byte_to_col[hit_idx].1;
    let hit_byte = byte_to_col[hit_idx].0;
    let hit_char = line[hit_byte..].chars().next()?;
    let hit_char_w = unicode_width::UnicodeWidthChar::width(hit_char).unwrap_or(1).max(1);
    if target_col >= hit_col + hit_char_w {
        return None;
    }
    if is_path_delimiter(hit_char) {
        return None;
    }

    // Expand left and right to token boundaries
    let mut start_b = hit_byte;
    while start_b > 0 {
        let prev = line[..start_b].chars().next_back()?;
        if is_path_delimiter(prev) {
            break;
        }
        start_b -= prev.len_utf8();
    }
    let mut end_b = hit_byte + hit_char.len_utf8();
    while end_b < line.len() {
        let next = line[end_b..].chars().next()?;
        if is_path_delimiter(next) {
            break;
        }
        end_b += next.len_utf8();
    }

    // Trim surrounding punctuation (e.g. `(~/.codex/AGENTS.md:48-52).`)
    let mut token = &line[start_b..end_b];
    while let Some(first) = token.chars().next() {
        if matches!(first, '(' | '[' | '{' | '<' | '\'' | '"' | '`' | '•') {
            start_b += first.len_utf8();
            token = &line[start_b..end_b];
        } else {
            break;
        }
    }
    while let Some(last) = token.chars().next_back() {
        if matches!(
            last,
            ')' | ']' | '}' | '>' | '\'' | '"' | '`' | ',' | ';' | '。' | '，' | '；' | '）' | '】'
        ) {
            end_b -= last.len_utf8();
            token = &line[start_b..end_b];
        } else {
            break;
        }
    }

    // Quick heuristic: must look like a path (contains '/') or a filename with an extension (contains '.')
    if (!token.contains('/') && !token.contains('.'))
        || token.starts_with("http://")
        || token.starts_with("https://")
        || token.len() < 3
    {
        return None;
    }

    // Validate that the referenced path actually exists on disk.
    // If two paths were glued together without a space (e.g. `反馈归档/工单台账.md相机反馈归档/工单台账.md`),
    // also try splitting on known file extension boundaries around `hit_byte`.
    let (resolved_token, tok_start_b, tok_end_b) =
        if parse_file_link(token, base_dir).is_some_and(|p| p.path.exists()) {
            (token, start_b, end_b)
        } else if let Some((sub, sb, eb)) =
            split_glued_path_token(&line, start_b, end_b, hit_byte, base_dir)
        {
            (sub, sb, eb)
        } else {
            return None;
        };

    let col_start = byte_to_col
        .iter()
        .find(|(b, _)| *b == tok_start_b)
        .map(|(_, c)| *c)?;
    let (last_b, last_col) = byte_to_col
        .iter()
        .rev()
        .find(|(b, _)| *b < tok_end_b)
        .copied()?;
    let last_ch_w = line[last_b..]
        .chars()
        .next()
        .and_then(unicode_width::UnicodeWidthChar::width)
        .unwrap_or(1)
        .max(1);
    let col_end = last_col + last_ch_w - 1;

    if target_col >= col_start && target_col <= col_end {
        Some((resolved_token.to_string(), col_start, col_end))
    } else {
        None
    }
}

fn split_glued_path_token<'a>(
    line: &'a str,
    start_b: usize,
    end_b: usize,
    hit_byte: usize,
    base_dir: Option<&Path>,
) -> Option<(&'a str, usize, usize)> {
    const EXTS: &[&str] = &[
        ".md", ".txt", ".rs", ".kt", ".kts", ".java", ".xml", ".json", ".yaml", ".yml", ".toml",
        ".py", ".sh", ".ts", ".tsx", ".js", ".jsx", ".swift", ".gradle", ".png", ".jpg", ".jpeg",
        ".webp", ".gif", ".html", ".css",
    ];
    let token = &line[start_b..end_b];
    let mut split_points = vec![start_b];
    for ext in EXTS {
        let mut from = 0;
        while let Some(pos) = token[from..].find(ext) {
            let cut = start_b + from + pos + ext.len();
            if cut < end_b && !split_points.contains(&cut) {
                split_points.push(cut);
            }
            from += pos + ext.len();
        }
    }
    split_points.push(end_b);
    split_points.sort_unstable();

    for w in split_points.windows(2) {
        let (sb, eb) = (w[0], w[1]);
        if hit_byte >= sb && hit_byte < eb {
            let sub = &line[sb..eb];
            if sub.contains('/') && parse_file_link(sub, base_dir).is_some_and(|p| p.path.exists()) {
                return Some((sub, sb, eb));
            }
        }
    }
    None
}

pub fn is_image_path(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico"
    )
}

pub fn is_external_only_binary(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "apk"
            | "ipa"
            | "aab"
            | "zip"
            | "tar"
            | "gz"
            | "7z"
            | "rar"
            | "dmg"
            | "pkg"
            | "jar"
            | "aar"
            | "so"
            | "dylib"
            | "exe"
            | "pdf"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "pages"
            | "numbers"
            | "key"
            | "mp4"
            | "mov"
            | "mp3"
    )
}

/// True when `raw` points to a local directory or an unpreviewable binary/Office file
/// that should open/reveal directly in Finder even when the terminal app enables mouse mode.
#[allow(dead_code)]
pub fn is_finder_only_link(raw: &str, base_dir: Option<&Path>) -> bool {
    parse_file_link(raw, base_dir)
        .is_some_and(|t| t.path.is_dir() || is_external_only_binary(&t.path))
}

fn is_path_delimiter(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '\u{3000}' | '|' | '`' | '"' | '\'' | '<' | '>')
}

fn expand_tilde(path_str: &str) -> Option<PathBuf> {
    if let Some(rest) = path_str.strip_prefix("~/") {
        let home = dirs::home_dir()?;
        Some(home.join(rest))
    } else if path_str == "~" {
        dirs::home_dir()
    } else {
        Some(PathBuf::from(path_str))
    }
}

fn parse_fragment_line_range(frag: &str) -> Option<(Option<usize>, Option<usize>)> {
    // Supports `L48-L52`, `L48-52`, `L48`, `48-52`, `48`
    let f = frag.trim();
    if let Some((a, b)) = f.split_once('-') {
        let s = a.trim_start_matches(['L', 'l']).parse::<usize>().ok()?;
        let e = b.trim_start_matches(['L', 'l']).parse::<usize>().ok()?;
        return Some((Some(s), Some(e.max(s))));
    }
    let s = f.trim_start_matches(['L', 'l']).parse::<usize>().ok()?;
    Some((Some(s), Some(s)))
}

fn split_trailing_line_range(s: &str) -> (&str, Option<usize>, Option<usize>) {
    // Handles `path:48-52`, `path:36`, `path:36:12` (line:col)
    if let Some((prefix, tail)) = s.rsplit_once(':') {
        if !prefix.is_empty() && !tail.is_empty() {
            if let Some((a, b)) = tail.split_once('-') {
                if let (Ok(start), Ok(end)) = (a.parse::<usize>(), b.parse::<usize>()) {
                    return (prefix, Some(start), Some(end.max(start)));
                }
            }
            if let Ok(num) = tail.parse::<usize>() {
                // Check for `path:line:col`
                if let Some((prefix2, line_str)) = prefix.rsplit_once(':') {
                    if let Ok(line) = line_str.parse::<usize>() {
                        return (prefix2, Some(line), Some(line));
                    }
                }
                return (prefix, Some(num), Some(num));
            }
        }
    }
    (s, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_file_uri_with_line_ranges() {
        let t = parse_file_link(
            "file:///Users/zhoulijie/.codex/AGENTS.md#L48-L52",
            None,
        )
        .unwrap();
        assert_eq!(t.path, PathBuf::from("/Users/zhoulijie/.codex/AGENTS.md"));
        assert_eq!(t.line_start, Some(48));
        assert_eq!(t.line_end, Some(52));

        let t2 = parse_file_link("file:///tmp/demo.rs#L12", None).unwrap();
        assert_eq!(t2.path, PathBuf::from("/tmp/demo.rs"));
        assert_eq!(t2.line_start, Some(12));
        assert_eq!(t2.line_end, Some(12));
    }

    #[test]
    fn parses_relative_and_colon_line_range_against_cwd() {
        let cwd = std::env::current_dir().unwrap();
        let t = parse_file_link("src/main.rs:5-10", Some(&cwd)).unwrap();
        assert_eq!(t.path, cwd.join("src/main.rs"));
        assert_eq!(t.line_start, Some(5));
        assert_eq!(t.line_end, Some(10));
    }

    #[test]
    fn detects_plain_text_path_on_row() {
        let cwd = std::env::current_dir().unwrap();
        let line = "  • Rust: src/main.rs:1-5 ";
        let chars: Vec<(usize, char)> = line.chars().enumerate().collect();
        let (tok, start, end) = find_file_path_at_col(&chars, 14, Some(&cwd)).unwrap();
        assert_eq!(tok, "src/main.rs:1-5");
        assert!(start <= 14 && 14 <= end);
    }
}
