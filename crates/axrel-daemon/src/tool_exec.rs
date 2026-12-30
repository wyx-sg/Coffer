//! Unified tool call execution pipeline for HTTP and MCP tools.

use std::sync::Arc;

use axrel_app::http_tool_policy::LoadedHttpTool;
use axrel_domain::{PolicyDecision, RequestState, RiskLevel, evaluate_risk};
use axrel_infra::http_tools::{
    HttpExecError, ToolOutputGuard, build_dry_run_preview, execute_http_tool_guarded,
    resolve_catalog,
};
use axrel_infra::sqlite::AuditRecord;
use axrel_infra::tool_catalog::{ToolSource, UnifiedTool, resolve_tool, validate_required_args};
use axrel_infra::tool_output::configured_max_output_bytes;
use axrel_ipc::{ToolCallRequest, ToolCallResponse};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::DaemonState;
use crate::tool_catalog_handlers::{build_catalog, mcp_dry_run_preview, mcp_server_config};
use crate::tool_errors::approval_required_response;
use crate::tools::tool_error;

pub async fn handle_call_tool(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Json(req): Json<ToolCallRequest>,
) -> Response {
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.read().await;
    let group_socket = group_ctx.is_some_and(|ctx| ctx.0.group_turn);
    handle_call_tool_inner(state, headers, group_socket, req).await
}

async fn handle_call_tool_inner(
    state: Arc<DaemonState>,
    headers: HeaderMap,
    group_socket: bool,
    req: ToolCallRequest,
) -> Response {
    let policy = match state.policy.load() {
        Ok(policy) => policy,
        Err(err) => {
            return tool_error(
                StatusCode::FORBIDDEN,
                "policy_tampered",
                format!("risk policy store is tampered or unreadable: {err}"),
                RequestState::NotSent,
                "Restore ~/.axrel/local/policy/tools.sealed.json from backup before calling tools",
            );
        }
    };
    let agent = crate::tool_reach::caller_agent(&headers);
    if req.name.starts_with("axrel__") {
        if let Some(resp) =
            crate::tool_reach::policy_block_response(&policy, &req.name, agent.as_deref())
        {
            return resp;
        }
        return crate::tools_builtins::handle_builtin_call(&state, &req, &headers, group_socket)
            .await;
    }
    let catalog = match build_catalog(&state).await {
        Ok(c) => c,
        Err(err) => {
            return tool_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "tool_catalog_failed",
                err,
                RequestState::NotSent,
                "Fix invalid TOML under ~/.axrel/vault/http-tools/",
            );
        }
    };
    let Some(tool) = resolve_tool(&catalog, &req.name).cloned() else {
        return tool_error(
            StatusCode::NOT_FOUND,
            "tool_not_found",
            format!("tool not found: {}", req.name),
            RequestState::NotSent,
            "Run `axrel tool search <query>` to find available tools",
        );
    };
    if let Some(resp) =
        crate::tool_reach::policy_block_response(&policy, &tool.uid, agent.as_deref())
    {
        return resp;
    }
    if !matches!(tool.source, ToolSource::Http)
        && let Err(message) = validate_required_args(&tool, &req.args)
    {
        return tool_error(
            StatusCode::BAD_REQUEST,
            "invalid_tool_args",
            message,
            RequestState::NotSent,
            "Check required fields in `axrel tool search` schema",
        );
    }
    let mut declared_risk = tool.declared_risk;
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
                            "Fix invalid TOML under ~/.axrel/vault/http-tools/",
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
            let (env_name, preview, risk) =
                match http_preview_and_risk(&loaded, req.env.as_deref(), &req.args) {
                    Ok(values) => values,
                    Err(err) => {
                        return tool_error(
                            StatusCode::BAD_REQUEST,
                            "invalid_tool_args",
                            err.to_string(),
                            RequestState::NotSent,
                            "Check required path/body parameters in `axrel tool search` schema",
                        );
                    }
                };
            declared_risk = risk;
            let target = preview.url.clone();
            (env_name, preview, target, Some(loaded))
        }
        ToolSource::McpStdio | ToolSource::McpHttp => {
            let (env_name, preview) = mcp_dry_run_preview(&state, &tool, &req.args);
            let target = tool.mcp_target();
            (env_name, preview, target, None)
        }
    };

    let decision = evaluate_risk(
        Some(&policy),
        &tool.uid,
        declared_risk,
        &canonical_target,
        &req.args,
    );
    let effective_risk_preview = match &decision {
        PolicyDecision::Allow { effective_risk } => *effective_risk,
        PolicyDecision::RequireApproval { .. } => RiskLevel::Destructive,
    };
    let read_only_turn = headers
        .get("x-axrel-channel-turn-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .and_then(|t| state.turn_registry.is_read_only(t))
        .unwrap_or(false);
    if (group_socket || read_only_turn) && !req.dry_run && effective_risk_preview != RiskLevel::Read
    {
        return tool_error(
            StatusCode::FORBIDDEN,
            "group_turn_read_only",
            format!(
                "tool '{}' ({}) is blocked in read-only or group-chat turns",
                tool.uid,
                effective_risk_preview.as_str()
            ),
            RequestState::NotSent,
            "Run write or destructive tools from a direct owner session",
        );
    }
    if req.dry_run {
        return Json(ToolCallResponse {
            ok: true,
            name: tool.uid.clone(),
            env: env_name,
            risk: effective_risk_preview,
            request_state: RequestState::NotSent,
            status_code: None,
            output: None,
            dry_run_preview: Some(preview),
            truncated: false,
            full_output_path: None,
            next_action: None,
        })
        .into_response();
    }

    let mut approval_digest = None;
    let effective_risk = match decision {
        PolicyDecision::Allow { effective_risk } => effective_risk,
        PolicyDecision::RequireApproval { call_digest_hex } => {
            if req.approval_id.is_none() {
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
            approval_digest = Some(call_digest_hex);
            RiskLevel::Destructive
        }
    };

    if let Some(resp) =
        binding_block_response(&state, http_tool.as_ref(), &tool, req.env.as_deref()).await
    {
        return resp;
    }

    if let (Some(approval_id), Some(digest)) =
        (req.approval_id.as_deref(), approval_digest.as_deref())
        && let Err(message) = state
            .approvals
            .check_and_consume_for_call(approval_id, digest)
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

    if let Some(http) = http_tool {
        let trace_id = headers
            .get("x-axrel-trace")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let outputs_dir = state.paths.tool_outputs_dir();
        return match execute_http_tool_guarded(
            &http,
            req.env.as_deref(),
            &req.args,
            &state.secrets,
            &state.bindings,
            ToolOutputGuard {
                outputs_dir: &outputs_dir,
                trace_id,
                max_bytes: configured_max_output_bytes(),
                proxy_listen_addr: Some(state.proxy_listen_addr.as_str()),
            },
        )
        .await
        {
            Ok(outcome) => {
                let _ = state.db.record_audit(AuditRecord {
                    actor: "uds".to_owned(),
                    action: "tool.call".to_owned(),
                    target: tool.uid.clone(),
                    outcome: format!("http_{}", outcome.status_code),
                    detail: outcome.env.clone(),
                });
                Json(ToolCallResponse {
                    ok: (200..300).contains(&outcome.status_code),
                    name: tool.uid.clone(),
                    env: outcome.env,
                    risk: effective_risk,
                    request_state: RequestState::Completed,
                    status_code: Some(outcome.status_code),
                    output: Some(outcome.output),
                    dry_run_preview: None,
                    truncated: outcome.truncated,
                    full_output_path: outcome.full_output_path,
                    next_action: outcome.next_action,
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
            Err(HttpExecError::BindingRequired { secret, target }) => tool_error(
                StatusCode::FORBIDDEN,
                "approval_required",
                format!("secret://{secret} is not bound to {target}"),
                RequestState::NotSent,
                "Approve the SecretDestinationBinding request in Axrel, then retry",
            ),
            Err(HttpExecError::BlockedUrl(msg)) => tool_error(
                StatusCode::FORBIDDEN,
                "outbound_url_blocked",
                msg,
                RequestState::NotSent,
                "Use an https:// endpoint (or explicitly opt in with allow_insecure_http = true for trusted intranet HTTP)",
            ),
            Err(HttpExecError::Tool(err)) => tool_error(
                StatusCode::BAD_REQUEST,
                "invalid_tool_args",
                err.to_string(),
                RequestState::NotSent,
                "Check `axrel tool search` schema and the group TOML template",
            ),
            Err(err) => tool_error(
                StatusCode::BAD_REQUEST,
                "tool_exec_failed",
                err.to_string(),
                RequestState::NotSent,
                "Verify bound secret references and tool parameters",
            ),
        };
    }

    crate::tool_exec_mcp::execute_mcp_tool(&state, &tool, &headers, req.args, effective_risk).await
}

fn http_preview_and_risk(
    tool: &LoadedHttpTool,
    override_env: Option<&str>,
    args: &serde_json::Value,
) -> Result<(String, axrel_ipc::DryRunPreview, RiskLevel), HttpExecError> {
    let (env_name, preview) = build_dry_run_preview(tool, override_env, args)?;
    let (_, env_cfg) = tool.group.resolve_env(Some(env_name.as_str()))?;
    let risk = axrel_domain::http_tool::effective_tool_risk(&tool.def, &env_cfg);
    Ok((env_name, preview, risk))
}

async fn binding_block_response(
    state: &Arc<DaemonState>,
    http_tool: Option<&LoadedHttpTool>,
    tool: &UnifiedTool,
    requested_env: Option<&str>,
) -> Option<Response> {
    let (label, requests) = if let Some(http) = http_tool {
        let Ok((env_name, env_cfg)) = http
            .group
            .resolve_env(requested_env.or(Some(http.active_env.as_str())))
        else {
            return None;
        };
        (
            format!("HTTP tool '{}'", http.uid),
            axrel_app::secret_policy::http_binding_requests(http, &env_name, &env_cfg),
        )
    } else if matches!(tool.source, ToolSource::McpStdio | ToolSource::McpHttp) {
        let server = tool.server_name.clone().unwrap_or_default();
        let cfg = mcp_server_config(state, &server)?;
        (
            format!("MCP server '{server}'"),
            axrel_app::secret_policy::mcp_binding_requests(&cfg),
        )
    } else {
        return None;
    };
    let ids = crate::secret_bindings::ensure_bindings(state, &requests).await;
    if ids.is_empty() {
        return None;
    }
    Some(tool_error(
        StatusCode::FORBIDDEN,
        "approval_required",
        format!(
            "secrets for {label} need destination approval (approval ids: {})",
            ids.join(", ")
        ),
        RequestState::NotSent,
        "Approve the SecretDestinationBinding request in Axrel, then retry",
    ))
}

#[cfg(test)]
#[path = "tool_exec_tests.rs"]
mod tests;
