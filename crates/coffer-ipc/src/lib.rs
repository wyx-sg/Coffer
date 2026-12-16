//! Wire contract types shared across daemon, CLI, and desktop shell.

use coffer_domain::{RequestState, RiskLevel, SecurityTier};
use serde::{Deserialize, Serialize};
use serde_json::Value;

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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSummary {
    pub name: String,
    pub group: String,
    pub active_env: String,
    pub available_envs: Vec<String>,
    pub risk: RiskLevel,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_schema: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolListResponse {
    pub tools: Vec<ToolSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolSearchRequest {
    pub query: String,
    #[serde(default)]
    pub brief: bool,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolSearchResponse {
    pub hits: Vec<ToolSummary>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallRequest {
    pub name: String,
    #[serde(default)]
    pub args: Value,
    pub env: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DryRunPreview {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallResponse {
    pub ok: bool,
    pub name: String,
    pub env: String,
    pub risk: RiskLevel,
    pub request_state: RequestState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_code: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dry_run_preview: Option<DryRunPreview>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvSwitchRequest {
    pub env: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvSwitchResponse {
    pub group: String,
    pub active_env: String,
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
