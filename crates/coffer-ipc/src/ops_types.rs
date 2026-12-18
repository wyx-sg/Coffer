//! Wire DTOs for C4 observability, experiments, notifications and ops lifecycle.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TaskUsageSummary {
    pub task_id: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_read_tokens: i64,
    pub cache_write_tokens: i64,
    pub cache_hit_ratio_pct: f64,
    pub avg_latency_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageByTaskResponse {
    pub tasks: Vec<TaskUsageSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpInvocationEntry {
    pub id: i64,
    pub ts: i64,
    pub trace_id: String,
    pub server: String,
    pub tool: String,
    pub env: String,
    pub risk: String,
    pub request_state: String,
    pub outcome: String,
    pub latency_ms: i64,
    pub error_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpInvocationListResponse {
    pub entries: Vec<McpInvocationEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonLogLine {
    pub ts: String,
    pub level: String,
    pub trace_id: String,
    pub target: String,
    pub msg: String,
    #[serde(default)]
    pub fields: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonLogResponse {
    pub lines: Vec<DaemonLogLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemNotificationRequest {
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub resolved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemNotificationResponse {
    pub accepted: bool,
    pub deduped: bool,
    pub delivered_to_gui: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperimentItem {
    pub key: String,
    pub summary: String,
    pub default_enabled: bool,
    pub requires_restart: bool,
    pub enabled: bool,
    pub overridden: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperimentListResponse {
    pub experiments: Vec<ExperimentItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExperimentUpdateRequest {
    #[serde(default)]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceStatusResponse {
    pub label: String,
    pub plist_path: String,
    pub installed: bool,
    pub loaded: bool,
    pub program_args: Vec<String>,
    pub log_path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsOpenRequest {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub vault_rel: Option<String>,
    #[serde(default)]
    pub editor: Option<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub reveal: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OkResponse {
    pub ok: bool,
}
