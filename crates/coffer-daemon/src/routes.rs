//! Daemon HTTP handlers for telemetry (`/v1/usage`, `/v1/audit`), knowledge listing
//! and remote sessions (`/v1/sessions`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::RequestState;
use coffer_infra::reconciler;
use coffer_ipc::{
    AgentErrorEnvelope, AuditLogResponse, KnowledgeListResponse, RemoteSessionListResponse,
};
use serde::Deserialize;

use crate::DaemonState;

#[derive(Deserialize)]
pub struct LimitQuery {
    pub limit: Option<i64>,
    pub trace: Option<String>,
    pub trace_id: Option<String>,
    pub since: Option<String>,
}

pub async fn handle_audit(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LimitQuery>,
) -> Response {
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let trace = q
        .trace
        .or(q.trace_id)
        .map(|raw| coffer_domain::trace::sanitize_trace_id(Some(&raw), 0))
        .filter(|v| v != "0000000000000000");
    let since = match q.since.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            match coffer_infra::logging::parse_since(raw, crate::notifications::now_epoch()) {
                Ok(v) => Some(v),
                Err(err) => {
                    return err_resp("invalid_since", err);
                }
            }
        }
        _ => None,
    };
    match state.db.list_audit_filtered(limit, trace, since).await {
        Ok(entries) => Json(AuditLogResponse { entries }).into_response(),
        Err(err) => err_resp("audit_query_failed", err.to_string()),
    }
}

pub async fn handle_sessions(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LimitQuery>,
) -> Response {
    let limit = q.limit.unwrap_or(10).clamp(1, 50);
    match state.db.list_sessions(limit).await {
        Ok(mut sessions) => {
            for session in &mut sessions {
                if session.place.is_none() {
                    session.place = state.channels.place_for_conversation(&session.id).await;
                }
            }
            Json(RemoteSessionListResponse { sessions }).into_response()
        }
        Err(err) => err_resp("sessions_query_failed", err.to_string()),
    }
}

pub async fn handle_knowledge(State(state): State<Arc<DaemonState>>) -> Response {
    match reconciler::list_knowledge_docs(&state.paths.knowledge_dir()) {
        Ok(docs) => Json(KnowledgeListResponse { docs }).into_response(),
        Err(err) => err_resp("knowledge_list_failed", err.to_string()),
    }
}

fn err_resp(code: &str, message: String) -> Response {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        Json(AgentErrorEnvelope {
            error_code: code.to_owned(),
            message,
            request_state: RequestState::NotSent,
            next_action: "Run `coffer doctor --json` for diagnostics".to_owned(),
        }),
    )
        .into_response()
}
