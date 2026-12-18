//! Wire DTOs for multi-machine vault sync (status, rounds, conflicts, holds, setup).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRemoteInfo {
    pub display_url: String,
    #[serde(default)]
    pub reachable: Option<bool>,
    #[serde(default)]
    pub auth_ok: Option<bool>,
    #[serde(default)]
    pub repo_kind: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub vault_id: Option<String>,
    #[serde(default)]
    pub machines: Option<usize>,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub error_code: Option<String>,
    #[serde(default)]
    pub next_action: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncLastRound {
    pub id: String,
    pub status: String,
    pub started_at: i64,
    pub ended_at: i64,
    pub trigger: String,
    pub actor: String,
    pub local_before: String,
    #[serde(default)]
    pub remote_before: Option<String>,
    #[serde(default)]
    pub result_commit: Option<String>,
    pub pushed: bool,
    pub files_in: usize,
    pub files_out: usize,
    pub conflicts_new: usize,
    pub holds_created: usize,
    #[serde(default)]
    pub error_code: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncNeedsYouItem {
    pub id: String,
    pub kind: String,
    pub severity: String,
    pub title: String,
    pub detail: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub actions: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncExcludedFile {
    pub path: String,
    pub size: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncStatusResponse {
    pub configured: bool,
    pub state: String,
    pub head: Option<String>,
    pub branch: String,
    pub remote: Option<SyncRemoteInfo>,
    pub last_round: Option<SyncLastRound>,
    pub last_synced_at: Option<i64>,
    pub unsynced_changes: usize,
    pub behind: usize,
    pub needs_you: Vec<SyncNeedsYouItem>,
    pub machines_count: usize,
    pub key_state: String,
    pub paused: bool,
    pub paused_until: Option<i64>,
    pub auto_sync: bool,
    pub git_ok: bool,
    pub git_detail: Option<String>,
    pub not_synced: Vec<SyncExcludedFile>,
    pub conflicts_count: usize,
    pub holds_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRunRequest {
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub trigger: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRoundFile {
    pub path: String,
    pub direction: String,
    pub change: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRunResponse {
    pub ok: bool,
    pub round: SyncLastRound,
    pub status: SyncStatusResponse,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<SyncRoundFile>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPauseRequest {
    #[serde(default)]
    pub until: Option<i64>,
    #[serde(default)]
    pub for_seconds: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncOkResponse {
    pub ok: bool,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncMachineView {
    pub machine_id: String,
    pub name: String,
    pub platform: String,
    pub coffer_version: String,
    #[serde(default)]
    pub key_fingerprint: String,
    #[serde(default)]
    pub last_sync_at: Option<i64>,
    pub is_self: bool,
    pub stale: bool,
    pub key_matches: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncMachinesResponse {
    pub self_machine_id: String,
    pub machines: Vec<SyncMachineView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncMachineRenameRequest {
    pub name: String,
    #[serde(default)]
    pub expected_head: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncExpectedHeadRequest {
    #[serde(default)]
    pub expected_head: Option<String>,
}
