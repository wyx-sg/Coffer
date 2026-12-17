//! Daemon HTTP handlers for Tools Gateway (`GET /v1/tools`, `POST /v1/tools/search`,
//! `POST /v1/tools/call`, `POST /v1/tools/{group}/env`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use coffer_domain::{PolicyDecision, RequestState, evaluate_risk};
use coffer_infra::http_tools::{
    HttpExecError, build_dry_run_preview, execute_http_tool, resolve_catalog, save_active_env,
    search_catalog, summarize_tool,
};
use coffer_infra::sqlite::AuditRecord;
use coffer_ipc::{
    AgentErrorEnvelope, EnvSwitchRequest, EnvSwitchResponse, ToolCallRequest, ToolCallResponse,
    ToolListResponse, ToolSearchRequest, ToolSearchResponse,
};
use serde::{Deserialize, Serialize};

use crate::DaemonState;
use crate::tools_builtins::{builtin_summaries, handle_builtin_call};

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

pub async fn handle_list_tools(State(state): State<Arc<DaemonState>>) -> Response {
    match resolve_catalog(&state.paths.http_tools_dir(), &state.paths.local_dir()) {
        Ok(catalog) => {
            let tools = catalog.iter().map(|t| summarize_tool(t, false)).collect();
            Json(ToolListResponse { tools }).into_response()
        }
        Err(err) => tool_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "tool_catalog_failed",
            err.to_string(),
            RequestState::NotSent,
            "Check TOML syntax in ~/.coffer/vault/http-tools/",
        ),
    }
}

pub async fn handle_search_tools(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ToolSearchRequest>,
) -> Response {
    match resolve_catalog(&state.paths.http_tools_dir(), &state.paths.local_dir()) {
        Ok(catalog) => {
            let limit = req.limit.unwrap_or(3).clamp(1, 20);
            let mut hits = search_catalog(&catalog, &req.query, limit, req.brief);
            let lower = req.query.to_lowercase();
            for builtin in builtin_summaries() {
                if hits.len() >= limit {
                    break;
                }
                let haystack = format!("{} {}", builtin.name, builtin.description).to_lowercase();
                let matches = lower
                    .split_whitespace()
                    .any(|token| !token.is_empty() && haystack.contains(token));
                if matches || lower.trim().is_empty() {
                    hits.push(builtin);
                }
            }
            Json(ToolSearchResponse { hits }).into_response()
        }
        Err(err) => tool_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "tool_search_failed",
            err.to_string(),
            RequestState::NotSent,
            "Check TOML syntax in ~/.coffer/vault/http-tools/",
        ),
    }
}

pub async fn handle_call_tool(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    Json(req): Json<ToolCallRequest>,
) -> Response {
    if req.name.starts_with("coffer__") {
        return handle_builtin_call(&state, &req, &headers).await;
    }
    let catalog = match resolve_catalog(&state.paths.http_tools_dir(), &state.paths.local_dir()) {
        Ok(c) => c,
        Err(err) => {
            return tool_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "tool_catalog_failed",
                err.to_string(),
                RequestState::NotSent,
                "Fix invalid TOML under ~/.coffer/vault/http-tools/",
            );
        }
    };

    let Some(tool) = catalog.iter().find(|t| t.uid == req.name) else {
        return tool_error(
            StatusCode::NOT_FOUND,
            "tool_not_found",
            format!("tool not found: {}", req.name),
            RequestState::NotSent,
            "Run `coffer tool search <query>` to find available tools",
        );
    };

    let (env_name, preview) = match build_dry_run_preview(tool, req.env.as_deref(), &req.args) {
        Ok(p) => p,
        Err(err) => {
            return tool_error(
                StatusCode::BAD_REQUEST,
                "invalid_tool_args",
                err.to_string(),
                RequestState::NotSent,
                "Check required path/body parameters in `coffer tool search` schema",
            );
        }
    };

    // Policy verification: tampered policy file fails closed (`None` -> `Destructive`).
    let policy_doc = state.policy.load().ok();
    let decision = evaluate_risk(
        policy_doc.as_ref(),
        &tool.uid,
        tool.risk,
        &preview.url,
        &req.args,
    );

    if req.dry_run {
        let effective_risk = match decision {
            PolicyDecision::Allow { effective_risk } => effective_risk,
            PolicyDecision::RequireApproval { .. } => coffer_domain::RiskLevel::Destructive,
        };
        return Json(ToolCallResponse {
            ok: true,
            name: tool.uid.clone(),
            env: env_name,
            risk: effective_risk,
            request_state: RequestState::NotSent,
            status_code: None,
            output: None,
            dry_run_preview: Some(preview),
        })
        .into_response();
    }

    let effective_risk = match decision {
        PolicyDecision::Allow { effective_risk } => effective_risk,
        PolicyDecision::RequireApproval { call_digest_hex } => {
            let pending = state
                .approvals
                .enqueue(
                    coffer_domain::ApprovalKind::DestructiveToolCall,
                    tool.uid.clone(),
                    env_name.clone(),
                    format!("{} {}", preview.method, preview.url),
                    call_digest_hex.clone(),
                )
                .await;
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "tool.blocked".to_owned(),
                target: tool.uid.clone(),
                outcome: "approval_required".to_owned(),
                detail: format!("{} {}", pending.id, call_digest_hex),
            });
            return tool_error(
                StatusCode::FORBIDDEN,
                "approval_required",
                format!(
                    "destructive tool '{}' ({env_name}) requires human approval (id={}, digest={})",
                    tool.uid,
                    pending.id,
                    &call_digest_hex.chars().take(12).collect::<String>()
                ),
                RequestState::NotSent,
                "Ask the user to approve this call with Touch ID in Coffer.app",
            );
        }
    };

    match execute_http_tool(tool, req.env.as_deref(), &req.args, &state.secrets).await {
        Ok((used_env, status_code, output)) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "tool.call".to_owned(),
                target: tool.uid.clone(),
                outcome: format!("http_{status_code}"),
                detail: used_env.clone(),
            });
            Json(ToolCallResponse {
                ok: (200..300).contains(&status_code),
                name: tool.uid.clone(),
                env: used_env,
                risk: effective_risk,
                request_state: RequestState::Completed,
                status_code: Some(status_code),
                output: Some(output),
                dry_run_preview: None,
            })
            .into_response()
        }
        Err(HttpExecError::Transport {
            state: req_state,
            message,
        }) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "tool.call".to_owned(),
                target: tool.uid.clone(),
                outcome: req_state.as_str().to_owned(),
                detail: message.clone(),
            });
            let next_action = if effective_risk.allows_auto_retry(req_state) {
                "Safe to retry (read-only and request was not sent)"
            } else {
                "Do NOT auto-retry; verify upstream state before retrying"
            };
            tool_error(
                StatusCode::BAD_GATEWAY,
                "tool_transport_error",
                message,
                req_state,
                next_action,
            )
        }
        Err(err) => tool_error(
            StatusCode::BAD_REQUEST,
            "tool_exec_failed",
            err.to_string(),
            RequestState::NotSent,
            "Verify bound secret references and tool parameters",
        ),
    }
}

pub async fn handle_switch_env(
    State(state): State<Arc<DaemonState>>,
    Path(group): Path<String>,
    Json(req): Json<EnvSwitchRequest>,
) -> Response {
    let groups = match coffer_infra::http_tools::load_http_groups(&state.paths.http_tools_dir()) {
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
