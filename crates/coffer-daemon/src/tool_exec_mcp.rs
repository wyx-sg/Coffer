//! MCP tool execution pipeline (stdio + Streamable HTTP).

use std::sync::Arc;

use axum::Json;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use coffer_domain::{RequestState, RiskLevel};
use coffer_infra::mcp_client::McpTransportError;
use coffer_infra::sqlite::AuditRecord;
use coffer_infra::tool_catalog::{ToolSource, UnifiedTool};
use coffer_ipc::ToolCallResponse;
use serde_json::Value;

use crate::DaemonState;
use crate::mcp_invocation::record_mcp;
use crate::tool_catalog_handlers::mcp_server_config;
use crate::tool_errors::mcp_error_response;
use crate::tools::tool_error;

pub(crate) async fn execute_mcp_tool(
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
    let binding_ids = crate::secret_bindings::ensure_bindings(
        state,
        &coffer_app::secret_policy::mcp_binding_requests(&cfg),
    )
    .await;
    if !binding_ids.is_empty() {
        return tool_error(
            StatusCode::FORBIDDEN,
            "approval_required",
            format!(
                "secrets for MCP server '{server_name}' need destination approval (approval ids: {})",
                binding_ids.join(", ")
            ),
            RequestState::NotSent,
            "Approve the SecretDestinationBinding request in Coffer, then retry",
        );
    }
    let mut result = None;
    for attempt in 0..2 {
        let outcome = match tool.source {
            ToolSource::McpStdio => {
                match state
                    .mcp_stdio_pool
                    .get_or_spawn(&session_id, &cfg, &state.secrets, &state.bindings)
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
                    .get_or_connect(&session_id, &cfg, &state.secrets, &state.bindings)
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
                if tool.source == ToolSource::McpStdio
                    && matches!(&err, McpTransportError::Transport { .. })
                {
                    state.mcp_stdio_pool.evict(&session_id, &server_name).await;
                }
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
                    McpTransportError::BindingRequired { .. } => {
                        ("not_sent".to_owned(), "approval_required".to_owned())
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
