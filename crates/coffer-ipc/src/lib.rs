//! Wire contract types shared across daemon, CLI, and desktop shell.

use coffer_domain::{RequestState, SecurityTier};

/// Structured status snapshot returned by `coffer status` and `coffer doctor`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub version: &'static str,
    pub home_dir: String,
    pub security_tier: SecurityTier,
    pub daemon_running: bool,
}

/// Machine-readable error envelope designed for AI agent decision trees.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentErrorEnvelope {
    pub error_code: &'static str,
    pub message: String,
    pub request_state: RequestState,
    pub next_action: &'static str,
}

impl StatusSnapshot {
    #[must_use]
    pub fn to_json(&self) -> String {
        format!(
            "{{\"version\":\"{}\",\"home_dir\":\"{}\",\"security_tier\":\"{}\",\"daemon_running\":{}}}",
            escape_json(self.version),
            escape_json(&self.home_dir),
            self.security_tier.as_str(),
            self.daemon_running,
        )
    }
}

impl AgentErrorEnvelope {
    #[must_use]
    pub fn to_json(&self) -> String {
        format!(
            "{{\"error_code\":\"{}\",\"message\":\"{}\",\"request_state\":\"{}\",\"next_action\":\"{}\"}}",
            escape_json(self.error_code),
            escape_json(&self.message),
            self.request_state.as_str(),
            escape_json(self.next_action),
        )
    }
}

fn escape_json(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_snapshot_renders_valid_json() {
        let snap = StatusSnapshot {
            version: "1.0.0-alpha.1",
            home_dir: "/Users/test/.coffer-v2".to_owned(),
            security_tier: SecurityTier::MacosHardened,
            daemon_running: false,
        };
        let json = snap.to_json();
        assert!(json.contains("\"security_tier\":\"macos-hardened\""));
        assert!(json.contains("\"daemon_running\":false"));
    }
}
