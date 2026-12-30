//! Persistent approval service and `/v1/approvals/*` HTTP handlers.
//! The daemon is the sole holder of `K_grant_v2` and signs `PresenceGrant`s.

use std::sync::atomic::AtomicU64;

use std::sync::{Arc, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use axrel_domain::{ApprovalKind, KeySet, PresenceGrant};
use axrel_infra::bindings_store::BindingsStore;
use axrel_infra::sqlite_approvals::ApprovalRow;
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
    #[error("pending approval changed while awaiting approval")]
    PendingChanged,
    #[error("storage error: {0}")]
    Storage(String),
}

/// Immutable snapshot of the pending row shown to the human before Touch ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingApprovalSnapshot {
    pub kind: String,
    pub tool: String,
    pub env: String,
    pub summary: String,
    pub target_digest: String,
    pub nonce: Option<String>,
    pub expires_at: i64,
}

impl PendingApprovalSnapshot {
    #[must_use]
    pub fn from_row(row: &ApprovalRow) -> Self {
        Self {
            kind: row.kind.clone(),
            tool: row.tool.clone(),
            env: row.env.clone(),
            summary: row.summary.clone(),
            target_digest: row.target_digest.clone(),
            nonce: row.nonce.clone(),
            expires_at: row.expires_at,
        }
    }

    #[must_use]
    pub fn matches(&self, row: &ApprovalRow) -> bool {
        self.kind == row.kind
            && self.tool == row.tool
            && self.env == row.env
            && self.summary == row.summary
            && self.target_digest == row.target_digest
            && self.nonce == row.nonce
            && self.expires_at == row.expires_at
    }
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
    pub(super) db: axrel_infra::sqlite::RunsDb,
    pub(super) keys: Arc<RwLock<KeySet>>,
    pub(super) bindings: Option<Arc<BindingsStore>>,
    pub(super) seal: crate::approval_seal::ApprovalSealStore,
    pub(super) seq: AtomicU64,
    pub(super) notify: tokio::sync::Notify,
}

impl ApprovalService {
    fn next_id(&self) -> String {
        let _ = self.seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let bytes = axrel_infra::sync::rotate::generate_key();
        let mut buf = [0u8; 8];
        for (dst, src) in buf.iter_mut().zip(bytes.iter()) {
            *dst = *src;
        }
        let rand_num = (u64::from_le_bytes(buf) % 9_000_000_000_000_000) + 1_000_000_000_000_000;
        format!("apr-{rand_num}")
    }

    #[must_use]
    pub fn to_detail(row: &ApprovalRow) -> ApprovalDetailView {
        let grant = row
            .grant_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<PresenceGrant>(raw).ok());
        ApprovalDetailView {
            id: row.id.clone(),
            kind: row.kind.clone(),
            business_key: row.business_key.clone(),
            actor: row.actor.clone(),
            tool: row.tool.clone(),
            env: row.env.clone(),
            summary: row.summary.clone(),
            target_digest: row.target_digest.clone(),
            nonce: row.nonce.clone(),
            status: row.status.clone(),
            created_at: row.created_at,
            expires_at: row.expires_at,
            resolved_at: row.resolved_at,
            resolved_by: row.resolved_by.clone(),
            grant,
            consumed_at: row.consumed_at,
        }
    }

    pub async fn enqueue(&self, input: NewApproval) -> Result<(ApprovalRow, bool), ApprovalError> {
        let now = now_unix();
        let ttl = input.ttl_secs.clamp(1, 1800);
        let mut business_key = input.business_key;
        if input.kind == ApprovalKind::DestructiveToolCall
            && business_key.is_none()
            && let Ok(Some(existing)) = self
                .db
                .find_pending_approval_by_digest(&input.target_digest, now)
                .await
        {
            if !self.seal.verify_pending(&existing) {
                return Err(ApprovalError::PendingChanged);
            }
            return Ok((existing, false));
        }
        let mut id = self.next_id();
        for _ in 0..32 {
            if self.db.get_approval(&id).await.ok().flatten().is_none() {
                break;
            }
            id = self.next_id();
        }
        if input.kind != ApprovalKind::DestructiveToolCall && business_key.is_none() {
            business_key = Some(format!("auto:{id}"));
        }
        let expected_kind = input.kind.as_str().to_owned();
        let expected_tool = input.tool.clone();
        let expected_env = input.env.clone();
        let expected_digest = input.target_digest.clone();
        let row = ApprovalRow {
            id,
            kind: expected_kind.clone(),
            business_key,
            actor: input.actor,
            tool: input.tool,
            env: input.env,
            summary: input.summary,
            target_digest: input.target_digest,
            nonce: input.nonce,
            status: "pending".to_owned(),
            created_at: now,
            expires_at: now.saturating_add(ttl),
            ..Default::default()
        };
        let (saved, created) = self
            .db
            .enqueue_approval(row)
            .await
            .map_err(|err| match err {
                axrel_infra::sqlite::DbError::ApprovalQueueFull => ApprovalError::QueueFull,
                other => ApprovalError::Storage(other.to_string()),
            })?;
        if created {
            self.seal
                .record_pending(&saved, now)
                .map_err(ApprovalError::Storage)?;
        } else if !self.seal.verify_pending(&saved)
            || saved.kind != expected_kind
            || saved.tool != expected_tool
            || saved.env != expected_env
            || saved.target_digest != expected_digest
        {
            return Err(ApprovalError::PendingChanged);
        }
        Ok((saved, created))
    }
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

#[cfg(test)]
#[path = "approval_security_tests.rs"]
mod tests;
