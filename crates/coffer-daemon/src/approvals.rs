//! Persistent approval service and `/v1/approvals/*` HTTP handlers.
//! The daemon is the sole holder of `K_grant_v2` and signs `PresenceGrant`s.

use std::sync::atomic::AtomicU64;

use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use coffer_domain::{ApprovalKind, KeySet, PresenceGrant};
use coffer_infra::bindings_store::BindingsStore;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ApprovalError {
    #[error("approval not found: {0}")]
    NotFound(String),
    #[error("approval queue is full")]
    QueueFull,
    #[error("approval already resolved")]
    AlreadyResolved,
    #[error("approval expired")]
    Expired,
    #[error("storage error: {0}")]
    Storage(String),
}

#[derive(Debug, Clone)]
pub struct NewApproval {
    pub kind: ApprovalKind,
    pub business_key: Option<String>,
    pub actor: String,
    pub tool: String,
    pub env: String,
    pub summary: String,
    pub target_digest: String,
    pub nonce: Option<String>,
    pub ttl_secs: i64,
}

pub struct ApprovalService {
    pub(super) db: coffer_infra::sqlite::RunsDb,
    pub(super) keys: Arc<RwLock<KeySet>>,
    pub(super) bindings: Option<Arc<BindingsStore>>,
    pub(super) seq: AtomicU64,
}

/// Daemon-side notifier port implemented by channel runtimes and desktop UI.
#[allow(dead_code)]
pub trait ApprovalNotifier: Send + Sync {
    fn notify_pending(&self, approval: &PendingApprovalView);
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingApprovalView {
    pub id: String,
    pub kind: String,
    pub tool: String,
    pub env: String,
    pub summary: String,
    pub target_digest: String,
    pub business_key: Option<String>,
    pub created_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalDetailView {
    pub id: String,
    pub kind: String,
    pub business_key: Option<String>,
    pub actor: String,
    pub tool: String,
    pub env: String,
    pub summary: String,
    pub target_digest: String,
    pub nonce: Option<String>,
    pub status: String,
    pub created_at: i64,
    pub expires_at: i64,
    pub resolved_at: Option<i64>,
    pub resolved_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grant: Option<PresenceGrant>,
    pub consumed_at: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct VerifyApprovalResponse {
    pub valid: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub business_key: Option<String>,
    pub status: String,
    pub expires_at: i64,
    pub consumed: bool,
}

pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
