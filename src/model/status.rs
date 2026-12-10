use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TerminalStatus {
    Running,
    Attention,
    Idle,
    Exited,
}

impl TerminalStatus {
    pub fn label(&self) -> &'static str {
        match self {
            TerminalStatus::Running => "运行中",
            TerminalStatus::Attention => "待关注",
            TerminalStatus::Idle => "就绪",
            TerminalStatus::Exited => "已退出",
        }
    }

    pub fn priority(&self) -> u8 {
        match self {
            TerminalStatus::Attention => 4,
            TerminalStatus::Running => 3,
            TerminalStatus::Idle => 2,
            TerminalStatus::Exited => 1,
        }
    }

    /// Aggregate statuses across all terminals inside a session.
    pub fn aggregate(statuses: impl IntoIterator<Item = TerminalStatus>) -> TerminalStatus {
        statuses
            .into_iter()
            .max_by_key(|s| s.priority())
            .unwrap_or(TerminalStatus::Idle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aggregate_respects_priority() {
        assert_eq!(
            TerminalStatus::aggregate([TerminalStatus::Idle, TerminalStatus::Running]),
            TerminalStatus::Running
        );
        assert_eq!(
            TerminalStatus::aggregate([
                TerminalStatus::Idle,
                TerminalStatus::Running,
                TerminalStatus::Attention
            ]),
            TerminalStatus::Attention
        );
        assert_eq!(TerminalStatus::aggregate([]), TerminalStatus::Idle);
    }
}
