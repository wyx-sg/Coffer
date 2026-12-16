//! Rate-limited Approval Inbox (`GET /v1/approvals`, `POST /v1/approvals/{id}/resolve`)
//! protecting against Prompt Bombing and binding Touch ID grants to canonical call digests.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::{ApprovalKind, RequestState};
use coffer_infra::sqlite::AuditRecord;
use coffer_ipc::AgentErrorEnvelope;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::DaemonState;

const MAX_PENDING_APPROVALS: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingApproval {
    pub id: String,
    pub kind: ApprovalKind,
    pub tool: String,
    pub env: String,
    pub summary: String,
    pub target_digest: String,
}

#[derive(Debug, Serialize)]
pub struct ApprovalListResponse {
    pub pending: Vec<PendingApproval>,
}

#[derive(Debug, Deserialize)]
pub struct ResolveApprovalRequest {
    pub approved: bool,
}

#[derive(Debug, Serialize)]
pub struct ResolveApprovalResponse {
    pub id: String,
    pub approved: bool,
}

pub struct ApprovalInbox {
    queue: Mutex<VecDeque<PendingApproval>>,
    seq: AtomicU64,
}

impl ApprovalInbox {
    #[must_use]
    pub fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            seq: AtomicU64::new(1),
        }
    }

    /// Enqueue a pending approval (bounded to `MAX_PENDING_APPROVALS` against Prompt Bombing).
    pub async fn enqueue(
        &self,
        kind: ApprovalKind,
        tool: String,
        env: String,
        summary: String,
        target_digest: String,
    ) -> PendingApproval {
        let id = format!("apr-{}", self.seq.fetch_add(1, Ordering::Relaxed));
        let item = PendingApproval {
            id,
            kind,
            tool,
            env,
            summary,
            target_digest,
        };
        let mut guard = self.queue.lock().await;
        if guard.len() >= MAX_PENDING_APPROVALS {
            guard.pop_front();
        }
        guard.push_back(item.clone());
        item
    }

    pub async fn list(&self) -> Vec<PendingApproval> {
        self.queue.lock().await.iter().cloned().collect()
    }

    pub async fn take(&self, id: &str) -> Option<PendingApproval> {
        let mut guard = self.queue.lock().await;
        let pos = guard.iter().position(|item| item.id == id)?;
        guard.remove(pos)
    }
}

impl Default for ApprovalInbox {
    fn default() -> Self {
        Self::new()
    }
}

pub async fn handle_list_approvals(State(state): State<Arc<DaemonState>>) -> Response {
    let pending = state.approvals.list().await;
    Json(ApprovalListResponse { pending }).into_response()
}

pub async fn handle_resolve_approval(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Json(req): Json<ResolveApprovalRequest>,
) -> Response {
    let Some(item) = state.approvals.take(&id).await else {
        return (
            StatusCode::NOT_FOUND,
            Json(AgentErrorEnvelope {
                error_code: "approval_not_found".to_owned(),
                message: format!("pending approval not found: {id}"),
                request_state: RequestState::NotSent,
                next_action: "Refresh pending approvals in Coffer.app".to_owned(),
            }),
        )
            .into_response();
    };

    let _ = state.db.record_audit(AuditRecord {
        actor: "app".to_owned(),
        action: if req.approved {
            "approval.approved".to_owned()
        } else {
            "approval.denied".to_owned()
        },
        target: item.tool,
        outcome: item.id.clone(),
        detail: item.target_digest,
    });

    Json(ResolveApprovalResponse {
        id: item.id,
        approved: req.approved,
    })
    .into_response()
}
