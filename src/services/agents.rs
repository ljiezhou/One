/// Extensible registry of CLI AI coding agents recognized by One.
///
/// Currently tuned for `AGY` and `Codex` as primary workflows, with built-in
/// descriptors ready for additional agents (`Claude`, `Gemini`, `Cursor`, `OpenCode`, etc.).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub color_hex: u32,
    pub process_patterns: &'static [&'static str],
}

pub const BUILTIN_AGENTS: &[AgentSpec] = &[
    AgentSpec {
        id: "agy",
        label: "AGY",
        color_hex: 0x60a5fa,
        process_patterns: &["agy", "antigravity"],
    },
    AgentSpec {
        id: "codex",
        label: "Codex",
        color_hex: 0x10b981,
        process_patterns: &["codex"],
    },
    AgentSpec {
        id: "claude",
        label: "Claude",
        color_hex: 0xf59e0b,
        process_patterns: &["claude"],
    },
    AgentSpec {
        id: "gemini",
        label: "Gemini",
        color_hex: 0x818cf8,
        process_patterns: &["gemini"],
    },
    AgentSpec {
        id: "cursor",
        label: "Cursor",
        color_hex: 0x06b6d4,
        process_patterns: &["cursor-agent"],
    },
    AgentSpec {
        id: "opencode",
        label: "OpenCode",
        color_hex: 0xc084fc,
        process_patterns: &["opencode"],
    },
    AgentSpec {
        id: "aider",
        label: "Aider",
        color_hex: 0xf472b6,
        process_patterns: &["aider"],
    },
    AgentSpec {
        id: "qwen",
        label: "Qwen",
        color_hex: 0x14b8a6,
        process_patterns: &["qwen"],
    },
];

/// Detect which known AI agent a foreground process name corresponds to.
pub fn detect_agent_from_process(proc_name: &str) -> Option<&'static AgentSpec> {
    let lower = proc_name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    BUILTIN_AGENTS
        .iter()
        .find(|spec| spec.process_patterns.iter().any(|p| lower.contains(p)))
}

/// Fallback detection from a persisted resume command (e.g. `agy --resume ...` or `codex resume ...`).
pub fn detect_agent_from_resume_cmd(cmd: &str) -> Option<&'static AgentSpec> {
    let first_token = cmd.split_whitespace().next()?;
    let bin = first_token.rsplit('/').next().unwrap_or(first_token);
    detect_agent_from_process(bin)
}

pub fn is_known_agent(proc_name: &str) -> bool {
    detect_agent_from_process(proc_name).is_some()
}

/// Strip redundant leading `<agent> · ` prefix when the UI already renders a dedicated Agent badge.
pub fn strip_leading_agent_prefix<'a>(title: &'a str, spec: &AgentSpec) -> &'a str {
    let trimmed = title.trim();
    for prefix in [
        format!("{} · ", spec.id),
        format!("{} · ", spec.label),
        format!("{} - ", spec.id),
        format!("{} - ", spec.label),
    ] {
        if let Some(rest) = trimmed.strip_prefix(&prefix) {
            let r = rest.trim();
            if !r.is_empty() {
                return r;
            }
        }
    }
    trimmed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_agy_codex_and_future_agents() {
        assert_eq!(detect_agent_from_process("agy").unwrap().label, "AGY");
        assert_eq!(detect_agent_from_process("codex").unwrap().label, "Codex");
        assert_eq!(detect_agent_from_process("claude").unwrap().label, "Claude");
        assert_eq!(
            detect_agent_from_resume_cmd("codex resume 019d9444").unwrap().label,
            "Codex"
        );
        assert_eq!(
            detect_agent_from_resume_cmd("/usr/local/bin/agy --resume abc")
                .unwrap()
                .label,
            "AGY"
        );
        assert!(detect_agent_from_process("zsh").is_none());
    }

    #[test]
    fn strips_redundant_agent_prefix_from_tab_title() {
        let agy = detect_agent_from_process("agy").unwrap();
        assert_eq!(strip_leading_agent_prefix("agy · 打卡", agy), "打卡");
        assert_eq!(strip_leading_agent_prefix("AGY · 定时查询", agy), "定时查询");
        assert_eq!(strip_leading_agent_prefix("agy", agy), "agy");
    }
}
