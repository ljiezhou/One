use std::process::Command;

fn escape_applescript(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', " ")
        .replace('\r', " ")
}

fn build_osascript(title: &str, subtitle: &str, body: &str) -> String {
    format!(
        "display notification \"{}\" with title \"{}\" subtitle \"{}\" sound name \"Glass\"",
        escape_applescript(body),
        escape_applescript(title),
        escape_applescript(subtitle),
    )
}

/// Fire-and-forget native macOS notification banner + subtle Glass sound.
/// Runs on a detached thread so it never blocks the UI thread.
pub fn send_notification(title: impl Into<String>, subtitle: impl Into<String>, body: impl Into<String>) {
    let script = build_osascript(&title.into(), &subtitle.into(), &body.into());
    std::thread::spawn(move || {
        let _ = Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .output();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_quotes_and_newlines_for_applescript() {
        let s = build_osascript("One · \"demo\"", "会话\n1", "已完成 \\ ok");
        assert!(s.contains("with title \"One · \\\"demo\\\"\""));
        assert!(s.contains("subtitle \"会话 1\""));
        assert!(s.contains("display notification \"已完成 \\\\ ok\""));
    }
}
