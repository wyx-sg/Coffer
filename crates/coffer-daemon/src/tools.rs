//! Daemon HTTP handlers for HTTP tool group administration and shared error envelope.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::RequestState;
use coffer_infra::http_tools::{load_http_groups, save_active_env};
use coffer_infra::sqlite::AuditRecord;
use coffer_ipc::{AgentErrorEnvelope, EnvSwitchRequest, EnvSwitchResponse, ToolSummary};
use serde::{Deserialize, Serialize};

use crate::DaemonState;
use crate::tools_builtins::builtin_summaries;

#[derive(Debug, Deserialize)]
pub struct CreateToolGroupRequest {
    pub filename: String,
    pub toml_content: String,
}

#[derive(Debug, Serialize)]
pub struct CreateToolGroupResponse {
    pub path: String,
    pub group: String,
    pub tool_count: usize,
}

pub(super) fn builtin_search(query: &str, brief: bool) -> Vec<ToolSummary> {
    let lower = query.to_lowercase();
    let mut hits = Vec::new();
    for mut builtin in builtin_summaries() {
        let haystack = format!("{} {}", builtin.name, builtin.description).to_lowercase();
        let matches = lower
            .split_whitespace()
            .any(|token| !token.is_empty() && haystack.contains(token));
        if matches || lower.trim().is_empty() {
            if brief {
                builtin.input_schema = None;
            }
            hits.push(builtin);
        }
    }
    hits
}

pub async fn handle_create_tool_group(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<CreateToolGroupRequest>,
) -> Response {
    let parsed = match coffer_domain::HttpToolGroup::parse_toml(&req.toml_content) {
        Ok(g) => g,
        Err(err) => {
            return tool_error(
                StatusCode::BAD_REQUEST,
                "invalid_toml",
                err.to_string(),
                RequestState::NotSent,
                "Fix TOML syntax and retry",
            );
        }
    };
    let clean_name: String = req
        .filename
        .trim()
        .trim_end_matches(".toml")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if clean_name.is_empty() {
        return tool_error(
            StatusCode::BAD_REQUEST,
            "invalid_filename",
            "filename must contain ASCII letters or digits".to_owned(),
            RequestState::NotSent,
            "Use a simple filename like `jira` or `linear`",
        );
    }
    let dir = state.paths.http_tools_dir();
    if let Err(err) = std::fs::create_dir_all(&dir) {
        return tool_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            RequestState::NotSent,
            "Check vault permissions",
        );
    }
    let path = dir.join(format!("{clean_name}.toml"));
    if let Err(err) = std::fs::write(&path, &req.toml_content) {
        return tool_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            RequestState::NotSent,
            "Check vault permissions",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "tools.save_toml".to_owned(),
        target: parsed.group.name.clone(),
        outcome: "ok".to_owned(),
        detail: format!("{} tools", parsed.tool.len()),
    });
    Json(CreateToolGroupResponse {
        path: path.display().to_string(),
        group: parsed.group.name,
        tool_count: parsed.tool.len(),
    })
    .into_response()
}

pub async fn handle_switch_env(
    State(state): State<Arc<DaemonState>>,
    Path(group): Path<String>,
    Json(req): Json<EnvSwitchRequest>,
) -> Response {
    let groups = match load_http_groups(&state.paths.http_tools_dir()) {
        Ok(g) => g,
        Err(err) => {
            return tool_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "tool_catalog_failed",
                err.to_string(),
                RequestState::NotSent,
                "Check TOML files under ~/.coffer/vault/http-tools/",
            );
        }
    };
    let Some(found) = groups.iter().find(|g| g.group.name == group) else {
        return tool_error(
            StatusCode::NOT_FOUND,
            "tool_group_not_found",
            format!("tool group not found: {group}"),
            RequestState::NotSent,
            "Run `coffer tools list --json` to see configured groups",
        );
    };
    if let Err(err) = found.resolve_env(Some(&req.env)) {
        return tool_error(
            StatusCode::BAD_REQUEST,
            "unknown_env",
            err.to_string(),
            RequestState::NotSent,
            "Choose an environment defined in the group TOML file",
        );
    }
    if let Err(err) = save_active_env(&state.paths.local_dir(), &group, &req.env) {
        return tool_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "env_save_failed",
            err.to_string(),
            RequestState::NotSent,
            "Check write permissions on ~/.coffer/local",
        );
    }
    Json(EnvSwitchResponse {
        group,
        active_env: req.env,
    })
    .into_response()
}

pub(super) fn tool_error(
    status: StatusCode,
    code: &str,
    message: String,
    request_state: RequestState,
    next_action: &str,
) -> Response {
    (
        status,
        Json(AgentErrorEnvelope {
            error_code: code.to_owned(),
            message,
            request_state,
            next_action: next_action.to_owned(),
        }),
    )
        .into_response()
}
