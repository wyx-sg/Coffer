//! Wire DTOs for sync conflicts, history, remote setup/join and scanning.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::sync_types::{SyncExcludedFile, SyncLastRound, SyncRemoteInfo, SyncStatusResponse};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflictSide {
    pub machine: String,
    pub commit: String,
    pub blob: String,
    pub at: i64,
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflictView {
    pub id: String,
    pub path: String,
    pub kind: String,
    pub kept: SyncConflictSide,
    pub other: SyncConflictSide,
    #[serde(default)]
    pub base_blob: Option<String>,
    #[serde(default)]
    pub created_by_round: String,
    #[serde(default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflictListResponse {
    pub conflicts: Vec<SyncConflictView>,
    pub head: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflictDetailResponse {
    pub conflict: SyncConflictView,
    #[serde(default)]
    pub current_text: Option<String>,
    #[serde(default)]
    pub other_text: Option<String>,
    #[serde(default)]
    pub base_text: Option<String>,
    pub binary: bool,
    pub size_current: u64,
    pub size_other: u64,
    pub resolved: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResolveRequest {
    /// keep | other | edited | delete
    pub choice: String,
    #[serde(default)]
    pub expected_head: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncResolveResponse {
    pub ok: bool,
    pub id: String,
    pub path: String,
    pub choice: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConflictExportResponse {
    pub path: String,
    pub target_path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHoldView {
    pub id: String,
    pub kind: String,
    pub paths: Vec<String>,
    pub message: String,
    #[serde(default)]
    pub detail: String,
    pub created_at: i64,
    #[serde(default)]
    pub line: Option<u32>,
    #[serde(default)]
    pub blob: Option<String>,
    #[serde(default)]
    pub area: Option<String>,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHoldsResponse {
    pub holds: Vec<SyncHoldView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHoldActionResponse {
    pub ok: bool,
    pub hold_id: String,
    pub action: String,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncMoveSecretRequest {
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHistoryEntry {
    pub sha: String,
    pub short_sha: String,
    pub timestamp: i64,
    pub author: String,
    pub subject: String,
    #[serde(default)]
    pub machine: Option<String>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub round: Option<String>,
    pub files_changed: usize,
    #[serde(default)]
    pub sample_paths: Vec<String>,
    pub exec_surface: bool,
    #[serde(default)]
    pub conflict_ids: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHistoryResponse {
    pub entries: Vec<SyncHistoryEntry>,
    pub head: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHistoryFile {
    pub path: String,
    pub status: String,
    #[serde(default)]
    pub binary: bool,
    #[serde(default)]
    pub exec_flags: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncHistoryDetailResponse {
    pub entry: SyncHistoryEntry,
    pub parent: Option<String>,
    pub files: Vec<SyncHistoryFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncDiffResponse {
    pub sha: String,
    pub path: String,
    pub binary: bool,
    pub size_bytes: u64,
    #[serde(default)]
    pub diff: Option<String>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRestoreRequest {
    pub sha: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRestoreResponse {
    pub dry_run: bool,
    pub sha: String,
    pub modified: usize,
    pub added: usize,
    pub deleted: usize,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub round: Option<SyncLastRound>,
    #[serde(default)]
    pub status: Option<SyncStatusResponse>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncRemoteCheckRequest {
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRemoteCheckResponse {
    pub ok: bool,
    pub remote: SyncRemoteInfo,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncSetRemoteRequest {
    pub url: String,
    #[serde(default)]
    pub expected_head: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncSetRemoteResponse {
    pub ok: bool,
    pub round: Option<SyncLastRound>,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncJoinPreviewRequest {
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncJoinPreviewResponse {
    pub plan_id: String,
    pub url: String,
    pub display_url: String,
    pub branch: String,
    pub remote_tip: String,
    pub vault_id: String,
    pub will_download: usize,
    pub will_upload: usize,
    pub differ: usize,
    #[serde(default)]
    pub not_synced: Vec<SyncExcludedFile>,
    pub key_state: String,
    pub machine_count: usize,
    #[serde(default)]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncJoinRequest {
    pub url: String,
    pub plan_id: String,
    #[serde(default)]
    pub default_choice: String,
    #[serde(default)]
    pub overrides: BTreeMap<String, String>,
    #[serde(default)]
    pub expected_head: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncJoinResponse {
    pub ok: bool,
    pub backup_path: String,
    pub downloaded: usize,
    pub uploaded: usize,
    pub differed_kept_local: usize,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncExcludedResponse {
    pub files: Vec<SyncExcludedFile>,
    pub limit_bytes: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SyncExcludedActionRequest {
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncExcludedActionResponse {
    pub ok: bool,
    pub path: String,
    pub action: String,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncScanRequest {
    #[serde(default)]
    pub history: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncScanFinding {
    pub path: String,
    pub line: Option<u32>,
    pub kind: String,
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncScanResponse {
    pub findings: Vec<SyncScanFinding>,
    pub scanned_files: usize,
    pub history: bool,
}
