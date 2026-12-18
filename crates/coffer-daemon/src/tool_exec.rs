//! Unified tool call execution pipeline for HTTP and MCP tools.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use coffer_domain::{PolicyDecision, RequestState, RiskLevel, evaluate_risk};
use coffer_infra::http_tools::{
    HttpExecError, build_dry_run_preview, execute_http_tool, resolve_catalog,
};
use coffer_infra::mcp_client::McpTransportError;
use coffer_infra::sqlite::AuditRecord;
use coffer_infra::tool_catalog::{ToolSource, UnifiedTool, resolve_tool, validate_required_args};
use coffer_ipc::{ToolCallRequest, ToolCallResponse};
use serde_json::Value;

use crate::DaemonState;
use crate::mcp_invocation::record_mcp;
use crate::tool_catalog_handlers::{build_catalog, mcp_dry_run_preview, mcp_server_config};
use crate::tool_errors::{approval_required_response, mcp_error_response};
use crate::tools::tool_error;

pub async fn handle_call_tool(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    Json(req): Json<ToolCallRequest>,
) -> Response {
    if req.name.starts_with("coffer__") {
        return crate::tools_builtins::handle_builtin_call(&state, &req, &headers).await;
    }
    let catalog = match build_catalog(&state).await {
        Ok(c) => c,
        Err(err) => {
            return tool_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "tool_catalog_failed",
                err,
                RequestState::NotSent,
                "Fix invalid TOML under ~/.coffer/vault/http-tools/",
            );
        }
    };
    let Some(tool) = resolve_tool(&catalog, &req.name).cloned() else {
        return tool_error(
            StatusCode::NOT_FOUND,
            "tool_not_found",
            format!("tool not found: {}", req.name),
            RequestState::NotSent,
            "Run `coffer tool search <query>` to find available tools",
        );
    };
    if let Err(message) = validate_required_args(&tool, &req.args) {
        return tool_error(
            StatusCode::BAD_REQUEST,
            "invalid_tool_args",
            message,
            RequestState::NotSent,
            "Check required fields in `coffer tool search` schema",
        );
    }
    let (env_name, preview, canonical_target, http_tool) = match tool.source {
        ToolSource::Http => {
            let http_catalog =
                match resolve_catalog(&state.paths.http_tools_dir(), &state.paths.local_dir()) {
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
            let Some(loaded) = http_catalog.iter().find(|t| t.uid == tool.uid).cloned() else {
                return tool_error(
                    StatusCode::NOT_FOUND,
                    "tool_not_found",
                    format!("tool not found: {}", tool.uid),
                    RequestState::NotSent,
                    "Refresh the tool list",
                );
            };
            let (env_name, preview) =
                match build_dry_run_preview(&loaded, req.env.as_deref(), &req.args) {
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
            let target = preview.url.clone();
            (env_name, preview, target, Some(loaded))
        }
        ToolSource::McpStdio | ToolSource::McpHttp => {
            let (env_name, preview) = mcp_dry_run_preview(&state, &tool, &req.args);
            let target = tool.mcp_target();
            (env_name, preview, target, None)
        }
    };

    let policy_doc = state.policy.load().ok();
    let decision = evaluate_risk(
        policy_doc.as_ref(),
        &tool.uid,
        tool.declared_risk,
        &canonical_target,
        &req.args,
    );
    if req.dry_run {
        let effective_risk = match decision {
            PolicyDecision::Allow { effective_risk } => effective_risk,
            PolicyDecision::RequireApproval { .. } => RiskLevel::Destructive,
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
            if let Some(approval_id) = req.approval_id.as_deref() {
                if let Err(message) = state
                    .approvals
                    .check_and_consume_for_call(approval_id, &call_digest_hex)
                    .await
                {
                    return tool_error(
                        StatusCode::FORBIDDEN,
                        "approval_invalid",
                        message,
                        RequestState::NotSent,
                        "Approve a fresh request and retry with its --approval-id",
                    );
                }
            } else {
                let summary = format!("{} {}", preview.method, preview.url);
                return approval_required_response(
                    &state,
                    &tool,
                    &env_name,
                    &summary,
                    &call_digest_hex,
                )
                .await;
            }
            RiskLevel::Destructive
        }
    };

    if let Some(http) = http_tool {
        return match execute_http_tool(&http, req.env.as_deref(), &req.args, &state.secrets).await {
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
                let next = if effective_risk.allows_auto_retry(req_state) {
                    "Safe to retry (read-only and request was not sent)"
                } else {
                    "Do NOT auto-retry; verify upstream state before retrying"
                };
                tool_error(
                    StatusCode::BAD_GATEWAY,
                    "tool_transport_error",
                    message,
                    req_state,
                    next,
                )
            }
            Err(err) => tool_error(
                StatusCode::BAD_REQUEST,
                "tool_exec_failed",
                err.to_string(),
                RequestState::NotSent,
                "Verify bound secret references and tool parameters",
            ),
        };
    }

    execute_mcp_tool(&state, &tool, &headers, req.args, effective_risk).await
}

async fn execute_mcp_tool(
    state: &Arc<DaemonState>,
    tool: &UnifiedTool,
    headers: &HeaderMap,
    args: Value,
    effective_risk: RiskLevel,
) -> Response {
    let started = std::time::Instant::now();
    let session_id = headers
        .get("x-coffer-tool-session")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("default")
        .to_owned();
    let server_name = tool.server_name.clone().unwrap_or_default();
    let Some(cfg) = mcp_server_config(state, &server_name) else {
        record_mcp(
            state,
            tool,
            effective_risk,
            "not_sent",
            "error",
            "mcp_server_not_found",
            started,
        );
        return tool_error(
            StatusCode::NOT_FOUND,
            "mcp_server_not_found",
            format!("MCP server not found: {server_name}"),
            RequestState::NotSent,
            "Re-add the MCP server with `coffer mcp`",
        );
    };
    let mut result = None;
    for attempt in 0..2 {
        let outcome = match tool.source {
            ToolSource::McpStdio => {
                match state
                    .mcp_stdio_pool
                    .get_or_spawn(&session_id, &cfg, &state.secrets)
                    .await
                {
                    Ok(proc) => {
                        let mut guard = proc.lock().await;
                        guard.call_tool(&tool.bare_name, args.clone()).await
                    }
                    Err(err) => Err(err),
                }
            }
            ToolSource::McpHttp => {
                match state
                    .mcp_http_pool
                    .get_or_connect(&session_id, &cfg, &state.secrets)
                    .await
                {
                    Ok(sess) => {
                        let mut guard = sess.lock().await;
                        guard
                            .call_tool(&tool.bare_name, args.clone(), &state.secrets)
                            .await
                    }
                    Err(err) => Err(err),
                }
            }
            ToolSource::Http => {
                return tool_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "tool_exec_failed",
                    "HTTP tool dispatched to MCP executor".to_owned(),
                    RequestState::NotSent,
                    "Retry the command",
                );
            }
        };
        match outcome {
            Ok(value) => {
                result = Some(value);
                break;
            }
            Err(McpTransportError::Transport {
                state: RequestState::NotSent,
                ..
            }) if effective_risk == RiskLevel::Read
                && attempt == 0
                && tool.source == ToolSource::McpStdio =>
            {
                continue;
            }
            Err(McpTransportError::SessionExpired(_))
                if effective_risk == RiskLevel::Read
                    && attempt == 0
                    && tool.source == ToolSource::McpHttp =>
            {
                state
                    .mcp_http_pool
                    .invalidate(&session_id, &server_name)
                    .await;
                continue;
            }
            Err(err) => {
                let (req_state, err_code) = match &err {
                    McpTransportError::Transport { state, .. } => {
                        (state.as_str().to_owned(), "mcp_transport_error".to_owned())
                    }
                    McpTransportError::RpcError(_) => {
                        ("completed".to_owned(), "mcp_rpc_error".to_owned())
                    }
                    McpTransportError::AuthRejected(_) => {
                        ("completed".to_owned(), "mcp_auth_rejected".to_owned())
                    }
                    McpTransportError::SessionExpired(_) => {
                        ("completed".to_owned(), "mcp_session_expired".to_owned())
                    }
                };
                record_mcp(
                    state,
                    tool,
                    effective_risk,
                    &req_state,
                    "error",
                    &err_code,
                    started,
                );
                let _ = state.db.record_audit(AuditRecord {
                    actor: "uds".to_owned(),
                    action: "tool.call".to_owned(),
                    target: tool.uid.clone(),
                    outcome: "error".to_owned(),
                    detail: err.to_string(),
                });
                return mcp_error_response(err, effective_risk);
            }
        }
    }
    let Some(output) = result else {
        record_mcp(
            state,
            tool,
            effective_risk,
            "sent_unknown",
            "error",
            "mcp_transport_error",
            started,
        );
        return tool_error(
            StatusCode::BAD_GATEWAY,
            "tool_transport_error",
            "MCP call failed after retry".to_owned(),
            RequestState::SentUnknown,
            "Do NOT auto-retry writes",
        );
    };
    record_mcp(state, tool, effective_risk, "completed", "ok", "", started);
    let _ = state.db.record_audit(AuditRecord {
        actor: "uds".to_owned(),
        action: "tool.call".to_owned(),
        target: tool.uid.clone(),
        outcome: "mcp_ok".to_owned(),
        detail: tool.source.as_str().to_owned(),
    });
    Json(ToolCallResponse {
        ok: true,
        name: tool.uid.clone(),
        env: "default".to_owned(),
        risk: effective_risk,
        request_state: RequestState::Completed,
        status_code: None,
        output: Some(output),
        dry_run_preview: None,
    })
    .into_response()
}
