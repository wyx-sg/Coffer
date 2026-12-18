//! HTTP handlers for persistent R3 approvals (`/v1/approvals/*`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::{ApprovalKind, PresenceGrant, RequestState};
use coffer_ipc::AgentErrorEnvelope;
use serde::{Deserialize, Serialize};

use crate::approvals::{
    ApprovalError, ApprovalService, NewApproval, PendingApprovalView, VerifyApprovalResponse,
    now_unix,
};
use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct ApprovalListResponse {
    pub pending: Vec<PendingApprovalView>,
}

#[derive(Debug, Deserialize)]
pub struct CreateApprovalRequest {
    #[serde(default)]
    pub kind: Option<ApprovalKind>,
    #[serde(default)]
    pub actor: Option<String>,
    #[serde(default)]
    pub env: Option<String>,
    pub tool: String,
    #[serde(default)]
    pub business_key: Option<String>,
    pub summary: String,
    pub target_digest: String,
    #[serde(default)]
    pub nonce: Option<String>,
    #[serde(default)]
    pub ttl_secs: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct ResolveApprovalRequest {
    pub approved: bool,
    #[serde(default, rename = "reason")]
    pub _reason: Option<String>,
    #[serde(default)]
    pub resolved_by: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ResolveApprovalResponse {
    pub id: String,
    pub approved: bool,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grant: Option<PresenceGrant>,
}

#[derive(Debug, Deserialize)]
pub struct WaitQuery {
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct VerifyApprovalRequest {
    pub grant: serde_json::Value,
    pub target_digest: String,
    #[serde(default)]
    pub nonce: Option<String>,
    #[serde(default)]
    pub consume: bool,
}

// -- HTTP handlers ------------------------------------------------------------

pub async fn handle_list_approvals(State(state): State<Arc<DaemonState>>) -> Response {
    match state.approvals.list_pending().await {
        Ok(rows) => Json(ApprovalListResponse {
            pending: rows
                .into_iter()
                .map(|row| PendingApprovalView {
                    id: row.id,
                    kind: row.kind,
                    tool: row.tool,
                    env: row.env,
                    summary: row.summary,
                    target_digest: row.target_digest,
                    business_key: row.business_key,
                    created_at: row.created_at,
                    expires_at: row.expires_at,
                })
                .collect(),
        })
        .into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "approvals_query_failed",
            err.to_string(),
            "Retry",
        ),
    }
}

pub async fn handle_create_approval(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<CreateApprovalRequest>,
) -> Response {
    let input = NewApproval {
        kind: req.kind.unwrap_or(ApprovalKind::ExternalR3),
        business_key: req.business_key,
        actor: req.actor.unwrap_or_else(|| "work".to_owned()),
        tool: req.tool,
        env: req.env.unwrap_or_else(|| "default".to_owned()),
        summary: req.summary,
        target_digest: req.target_digest,
        nonce: req.nonce,
        ttl_secs: req.ttl_secs.unwrap_or(300),
    };
    match state.approvals.enqueue(input).await {
        Ok((row, created)) => {
            let view = ApprovalService::to_detail(&row);
            let status = if created {
                StatusCode::CREATED
            } else {
                StatusCode::OK
            };
            (status, Json(view)).into_response()
        }
        Err(ApprovalError::QueueFull) => api_error(
            StatusCode::TOO_MANY_REQUESTS,
            "approval_queue_full",
            "too many pending approvals".to_owned(),
            "Resolve pending approvals first",
        ),
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "approval_create_failed",
            err.to_string(),
            "Check approval fields",
        ),
    }
}

pub async fn handle_get_approval(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
) -> Response {
    match state.approvals.get(&id).await {
        Ok(Some(row)) => Json(ApprovalService::to_detail(&row)).into_response(),
        Ok(None) => api_error(
            StatusCode::NOT_FOUND,
            "approval_not_found",
            format!("approval not found: {id}"),
            "Check the approval id",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "approvals_query_failed",
            err.to_string(),
            "Retry",
        ),
    }
}

pub async fn handle_wait_approval(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Query(query): Query<WaitQuery>,
) -> Response {
    let timeout = query.timeout_secs.unwrap_or(60).clamp(1, 1800);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout);
    loop {
        match state.approvals.get(&id).await {
            Ok(Some(row)) => {
                if row.status != "pending" || std::time::Instant::now() >= deadline {
                    return Json(ApprovalService::to_detail(&row)).into_response();
                }
            }
            Ok(None) => {
                return api_error(
                    StatusCode::NOT_FOUND,
                    "approval_not_found",
                    format!("approval not found: {id}"),
                    "Check the approval id",
                );
            }
            Err(err) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "approvals_query_failed",
                    err.to_string(),
                    "Retry",
                );
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

pub async fn handle_resolve_approval(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Json(req): Json<ResolveApprovalRequest>,
) -> Response {
    if req.approved {
        let pending = match state.approvals.get(&id).await {
            Ok(Some(row)) => row,
            Ok(None) => {
                return api_error(
                    StatusCode::NOT_FOUND,
                    "approval_not_found",
                    format!("pending approval not found: {id}"),
                    "Refresh pending approvals",
                );
            }
            Err(err) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "approvals_query_failed",
                    err.to_string(),
                    "Retry",
                );
            }
        };
        if pending.status != "pending" {
            return api_error(
                StatusCode::CONFLICT,
                "approval_already_resolved",
                format!("approval already resolved: {id}"),
                "Query the approval status",
            );
        }
        if now_unix() > pending.expires_at {
            return api_error(
                StatusCode::GONE,
                "approval_expired",
                format!("approval expired: {id}"),
                "Submit a new approval request",
            );
        }
        let reason = format!(
            "Approve Coffer {}: {} ({}) — {}",
            pending.kind, pending.tool, pending.env, pending.summary
        );
        if let Err(resp) = crate::presence::presence_gate(&reason).await {
            return resp;
        }
    }
    let resolved_by = req.resolved_by.unwrap_or_else(|| "uds".to_owned());
    match state
        .approvals
        .resolve(&id, req.approved, &resolved_by)
        .await
    {
        Ok(row) => {
            let detail = ApprovalService::to_detail(&row);
            Json(ResolveApprovalResponse {
                id: row.id,
                approved: req.approved,
                status: row.status,
                grant: detail.grant,
            })
            .into_response()
        }
        Err(ApprovalError::NotFound(_)) => api_error(
            StatusCode::NOT_FOUND,
            "approval_not_found",
            format!("pending approval not found: {id}"),
            "Refresh pending approvals",
        ),
        Err(ApprovalError::AlreadyResolved) => api_error(
            StatusCode::CONFLICT,
            "approval_already_resolved",
            format!("approval already resolved: {id}"),
            "Query the approval status",
        ),
        Err(ApprovalError::Expired) => api_error(
            StatusCode::GONE,
            "approval_expired",
            format!("approval expired: {id}"),
            "Submit a new approval request",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "approval_resolve_failed",
            err.to_string(),
            "Retry",
        ),
    }
}

pub async fn handle_verify_approval(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Json(req): Json<VerifyApprovalRequest>,
) -> Response {
    let parsed_grant: Result<PresenceGrant, String> = match &req.grant {
        serde_json::Value::String(text) => serde_json::from_str(text).map_err(|e| e.to_string()),
        other => serde_json::from_value(other.clone()).map_err(|e| e.to_string()),
    };
    let Ok(grant) = parsed_grant else {
        return Json(VerifyApprovalResponse {
            valid: false,
            reason: Some("invalid_grant".to_owned()),
            business_key: None,
            status: "unknown".to_owned(),
            expires_at: 0,
            consumed: false,
        })
        .into_response();
    };
    Json(
        state
            .approvals
            .verify(
                &id,
                &grant,
                &req.target_digest,
                req.nonce.as_deref(),
                req.consume,
            )
            .await,
    )
    .into_response()
}

#[allow(dead_code)]
fn _keep_envelope(_: &AgentErrorEnvelope, _: RequestState) {}
