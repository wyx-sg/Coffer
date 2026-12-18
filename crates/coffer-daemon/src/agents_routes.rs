//! Daemon HTTP routes for five-host status, sync, unsync and toggles.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::agent_manifest::{default_coffer_bin, manifest_by_id};
use coffer_infra::agent_sync::{agents_status, agents_sync, agents_unsync};
use coffer_infra::global_hosts::{auto_redeliver_inline, global_status_with_hosts, init_global_md};
use coffer_infra::reconciler::user_home_dir;
use coffer_infra::skill_config::set_agent_enabled;
use coffer_infra::sqlite::AuditRecord;
use coffer_ipc::{
    AgentToggleRequest, AgentToggleResponse, AgentsStatusResponse, AgentsSyncRequest,
    AgentsSyncResponse, AgentsUnsyncRequest, AgentsUnsyncResponse, GlobalInitResponse,
    GlobalMdStatus,
};
use serde::Deserialize;

use crate::provider_ext;
use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct AgentQuery {
    pub agent: Option<String>,
}

pub async fn handle_status(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<AgentQuery>,
) -> Response {
    match agents_status(&state.paths, &user_home_dir(), q.agent.as_deref()) {
        Ok(status) => Json(status).into_response(),
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "agent_status_failed",
            err,
            "Use one of claude, codex, antigravity, cursor, opencode",
        ),
    }
}

pub async fn handle_global_status(State(state): State<Arc<DaemonState>>) -> Response {
    let paths = state.paths.clone();
    let user_home = user_home_dir();
    let _ = auto_redeliver_inline(&paths, &user_home);
    Json::<GlobalMdStatus>(global_status_with_hosts(&paths, &user_home)).into_response()
}

pub async fn handle_global_init(State(state): State<Arc<DaemonState>>) -> Response {
    match init_global_md(&state.paths) {
        Ok((created, path)) => {
            if created {
                let _ = state.db.record_audit(AuditRecord {
                    actor: "ui".to_owned(),
                    action: "agents.global.init".to_owned(),
                    target: path.clone(),
                    outcome: "ok".to_owned(),
                    detail: String::new(),
                });
            }
            Json(GlobalInitResponse {
                ok: true,
                created,
                path,
            })
            .into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "global_init_failed",
            err,
            "Check ~/.coffer/vault/instructions permissions",
        ),
    }
}

pub async fn handle_sync(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<AgentsSyncRequest>,
) -> Response {
    let coffer_bin = default_coffer_bin();
    match agents_sync(&state.paths, &user_home_dir(), &req, &coffer_bin) {
        Ok(mut response) => {
            if !req.dry_run
                && let Err(err) = provider_ext::reconcile_bound_agents(&state)
            {
                response
                    .warnings
                    .push(format!("provider projection: {err}"));
            }
            if !req.dry_run {
                let _ = state.db.record_audit(AuditRecord {
                    actor: "uds".to_owned(),
                    action: "agents.sync".to_owned(),
                    target: req.agent.clone().unwrap_or_else(|| "all".to_owned()),
                    outcome: "ok".to_owned(),
                    detail: format!(
                        "synced={} warnings={}",
                        response
                            .agents
                            .iter()
                            .map(|a| a.synced_skills)
                            .sum::<usize>(),
                        response.warnings.len()
                    ),
                });
            }
            Json(response).into_response()
        }
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "agents_sync_failed",
            err,
            "Check host directories and vault permissions",
        ),
    }
}

pub async fn handle_unsync(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<AgentsUnsyncRequest>,
) -> Response {
    let coffer_bin = default_coffer_bin();
    match agents_unsync(&state.paths, &user_home_dir(), &req, &coffer_bin) {
        Ok(mut response) => {
            match provider_ext::deproject_bound_agents(&state, req.agent.as_deref()) {
                Ok(paths) => response.deprojected_providers = paths,
                Err(err) => {
                    let _ = err;
                }
            }
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "agents.unsync".to_owned(),
                target: req.agent.clone().unwrap_or_else(|| "all".to_owned()),
                outcome: "ok".to_owned(),
                detail: format!(
                    "skills={} mcp={} global={}",
                    response.removed_skills.len(),
                    response.removed_mcp.len(),
                    response.removed_global_blocks.len()
                ),
            });
            Json(response).into_response()
        }
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "agents_unsync_failed",
            err,
            "Check host directories and vault permissions",
        ),
    }
}

pub async fn handle_toggle(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Json(req): Json<AgentToggleRequest>,
) -> Response {
    if manifest_by_id(&id).is_none() {
        return api_error(
            StatusCode::NOT_FOUND,
            "agent_not_found",
            format!("unknown agent id: {id}"),
            "Use claude, codex, antigravity, cursor or opencode",
        );
    }
    if let Err(err) = set_agent_enabled(&state.paths.local_dir(), &id, req.enabled) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "agent_toggle_failed",
            err.to_string(),
            "Check ~/.coffer/local/agents.toml permissions",
        );
    }
    if !req.enabled {
        let coffer_bin = default_coffer_bin();
        let _ = agents_unsync(
            &state.paths,
            &user_home_dir(),
            &AgentsUnsyncRequest {
                agent: Some(id.clone()),
            },
            &coffer_bin,
        );
        let _ = provider_ext::deproject_bound_agents(&state, Some(&id));
    }
    Json(AgentToggleResponse {
        id,
        enabled: req.enabled,
    })
    .into_response()
}

#[allow(dead_code)]
fn _keep_responses(_: AgentsStatusResponse, _: AgentsSyncResponse, _: AgentsUnsyncResponse) {}
