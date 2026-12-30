//! HTTP tool execution and error-envelope mapping for `tool_exec`.

use axrel_app::http_tool_policy::LoadedHttpTool;
use axrel_domain::{RequestState, RiskLevel};
use axrel_infra::http_tools::{HttpExecError, ToolOutputGuard, execute_http_tool_guarded};
use axrel_infra::sqlite::AuditRecord;
use axrel_infra::tool_catalog::UnifiedTool;
use axrel_infra::tool_output::configured_max_output_bytes;
use axrel_ipc::ToolCallResponse;
use axum::Json;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::DaemonState;
use crate::tools::tool_error;

pub(crate) async fn execute_http_tool_response(
    state: &DaemonState,
    http: &LoadedHttpTool,
    tool: &UnifiedTool,
    headers: &HeaderMap,
    requested_env: Option<&str>,
    args: &serde_json::Value,
    effective_risk: RiskLevel,
) -> Response {
    let trace_id = headers
        .get("x-axrel-trace")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let outputs_dir = state.paths.tool_outputs_dir();
    match execute_http_tool_guarded(
        http,
        requested_env,
        args,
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
    }
}
