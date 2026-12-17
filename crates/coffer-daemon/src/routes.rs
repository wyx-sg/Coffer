//! Daemon HTTP handlers for telemetry (`/v1/usage`, `/v1/audit`), shared context
//! (`/v1/skills`, `/v1/knowledge`, `/v1/agents/sync`), and remote sessions (`/v1/sessions`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::RequestState;
use coffer_infra::reconciler;
use coffer_ipc::{
    AgentErrorEnvelope, AuditLogResponse, KnowledgeListResponse, RemoteSessionListResponse,
    SkillListResponse,
};
use serde::Deserialize;

use crate::DaemonState;

#[derive(Deserialize)]
pub struct LimitQuery {
    pub limit: Option<i64>,
}

pub async fn handle_usage(State(state): State<Arc<DaemonState>>) -> Response {
    match state.db.usage_summary() {
        Ok(summary) => Json(summary).into_response(),
        Err(err) => err_resp("usage_query_failed", err.to_string()),
    }
}

pub async fn handle_audit(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LimitQuery>,
) -> Response {
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    match state.db.list_audit(limit) {
        Ok(entries) => Json(AuditLogResponse { entries }).into_response(),
        Err(err) => err_resp("audit_query_failed", err.to_string()),
    }
}

pub async fn handle_sessions(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LimitQuery>,
) -> Response {
    let limit = q.limit.unwrap_or(10).clamp(1, 50);
    match state.db.list_sessions(limit) {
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

pub async fn handle_skills(State(state): State<Arc<DaemonState>>) -> Response {
    match reconciler::list_skills(&state.paths.skills_dir()) {
        Ok(skills) => Json(SkillListResponse { skills }).into_response(),
        Err(err) => err_resp("skills_list_failed", err.to_string()),
    }
}

pub async fn handle_knowledge(State(state): State<Arc<DaemonState>>) -> Response {
    match reconciler::list_knowledge_docs(&state.paths.knowledge_dir()) {
        Ok(docs) => Json(KnowledgeListResponse { docs }).into_response(),
        Err(err) => err_resp("knowledge_list_failed", err.to_string()),
    }
}

pub async fn handle_agents_sync(State(state): State<Arc<DaemonState>>) -> Response {
    let user_home = reconciler::user_home_dir();
    match reconciler::reconcile_agents(
        &user_home,
        &state.paths.skills_dir(),
        &state.paths.knowledge_dir(),
    ) {
        Ok(res) => Json(res).into_response(),
        Err(err) => err_resp("reconcile_failed", err.to_string()),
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
