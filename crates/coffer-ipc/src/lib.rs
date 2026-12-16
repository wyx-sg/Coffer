//! Wire contract types shared across daemon, CLI, and desktop shell.

use coffer_domain::{RequestState, SecurityTier};
use serde::{Deserialize, Serialize};

/// Structured status snapshot returned by `coffer status` and `GET /v1/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusSnapshot {
    pub version: String,
    pub home_dir: String,
    pub security_tier: SecurityTier,
    pub daemon_running: bool,
    pub secret_count: usize,
}

/// Machine-readable error envelope designed for AI agent decision trees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentErrorEnvelope {
    pub error_code: String,
    pub message: String,
    pub request_state: RequestState,
    pub next_action: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretListResponse {
    pub secrets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretSetRequest {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretMutateResponse {
    pub uri: String,
    pub ok: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VaultSyncResponse {
    pub action: String,
    pub changed: bool,
    pub detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_snapshot_roundtrips_json() {
        let snap = StatusSnapshot {
            version: "1.0.0-alpha.1".to_owned(),
            home_dir: "/Users/test/.coffer-v2".to_owned(),
            security_tier: SecurityTier::MacosHardened,
            daemon_running: true,
            secret_count: 3,
        };
        let encoded = serde_json::to_string(&snap).unwrap();
        let decoded: StatusSnapshot = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, snap);
    }
}
