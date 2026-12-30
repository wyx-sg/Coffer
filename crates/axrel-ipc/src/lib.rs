//! Wire contract types shared across daemon, CLI, and desktop shell.

use std::fmt;

use axrel_domain::{RequestState, RiskLevel, SecurityTier};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use zeroize::Zeroizing;

pub mod zeroizing_serde {
    use serde::{Deserialize, Deserializer, Serializer};
    use zeroize::Zeroizing;

    pub fn serialize<S>(val: &Zeroizing<String>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(val.as_str())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Zeroizing<String>, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer).map(Zeroizing::new)
    }
}

pub mod channel;
pub mod kb_types;
pub mod ops_types;
pub mod preferences_types;
pub mod skill_kb_types;
pub mod sync_pair_types;
pub mod sync_types;
pub mod sync_types_ops;
pub use channel::{
    ChannelActionResponse, ChannelConfig, ChannelListResponse, ChannelNotifyRequest,
    ChannelNotifyResponse, ChannelPeerView, ChannelPlaceView, ChannelReadThreadRequest,
    ChannelReadThreadResponse, ChannelStatusResponse, ChannelSummary, ChannelThreadMessage,
    ChannelsConfigFile, PairingClaimRequest, PairingIssueResponse,
};
pub use kb_types::*;
pub use ops_types::*;
pub use preferences_types::*;
pub use skill_kb_types::*;
pub use sync_pair_types::*;
pub use sync_types::*;
pub use sync_types_ops::*;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusSnapshot {
    pub version: String,
    pub home_dir: String,
    pub security_tier: SecurityTier,
    pub daemon_running: bool,
    pub secret_count: usize,
    #[serde(default)]
    pub channel_attention: Vec<axrel_domain::channel::ChannelAttentionItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<ProxyStatusView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyStatusView {
    pub pid: u32,
    pub bound_addr: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub degraded_reason: Option<String>,
}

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

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretSetRequest {
    pub name: String,
    #[serde(with = "zeroizing_serde")]
    pub value: Zeroizing<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
}

impl fmt::Debug for SecretSetRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretSetRequest")
            .field("name", &self.name)
            .field("value", &"[REDACTED]")
            .field("label", &self.label)
            .field("description", &self.description)
            .finish()
    }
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
    #[serde(default)]
    pub approval_id: Option<String>,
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_output_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_action: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageSummary {
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub cache_hit_ratio_pct: f64,
    pub avg_latency_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: i64,
    pub ts: i64,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub outcome: String,
    pub detail: String,
    #[serde(default)]
    pub trace_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditLogResponse {
    pub entries: Vec<AuditLogEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSessionItem {
    pub id: String,
    pub source: String,
    pub agent: String,
    pub native_session_id: String,
    pub cwd: String,
    pub title: String,
    pub updated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<channel::ChannelPlaceView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSessionListResponse {
    pub sessions: Vec<RemoteSessionItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatusItem {
    pub id: String,
    pub display_name: String,
    pub skills_dir: String,
    pub installed: bool,
    pub synced_skills: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSyncResponse {
    pub agents: Vec<AgentStatusItem>,
    pub knowledge_docs: usize,
    pub guide_updated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillListResponse {
    pub skills: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeDocItem {
    pub path: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProxyUsageRecord {
    pub provider: String,
    pub model: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub ttft_ms: Option<i64>,
    pub latency_ms: i64,
    pub status_code: i64,
    #[serde(default)]
    pub connect_error: bool,
    #[serde(default)]
    pub task_id: Option<String>,
    #[serde(default)]
    pub trace_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_snapshot_roundtrips_json() {
        let snap = StatusSnapshot {
            version: "1.0.0-alpha.1".to_owned(),
            home_dir: "/Users/test/.axrel-v2".to_owned(),
            security_tier: SecurityTier::MacosHardened,
            daemon_running: true,
            secret_count: 3,
            channel_attention: Vec::new(),
            proxy: None,
        };
        let encoded = serde_json::to_string(&snap).unwrap();
        let decoded: StatusSnapshot = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, snap);
    }
}
