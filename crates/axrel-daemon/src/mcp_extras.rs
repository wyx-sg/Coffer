//! MCP Prompts and Resources discovery/invocation over stdio and Streamable HTTP.

use std::sync::Arc;

use axrel_domain::{RequestState, StreamMasker};
use axrel_infra::mcp_client::McpTransportError;
use axrel_infra::mcp_config::{McpServerConfig, McpTransportConfig};
use axrel_infra::tool_output::{configured_max_output_bytes, guard_tool_output};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::DaemonState;
use crate::tool_catalog_handlers::mcp_server_config;
use crate::tools::tool_error;

#[derive(Debug, Deserialize)]
pub struct PromptGetRequest {
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
}

#[derive(Debug, Deserialize)]
pub struct ResourceReadRequest {
    pub uri: String,
}

fn collect_mcp_secrets(state: &DaemonState, cfg: &McpServerConfig) -> Vec<Vec<u8>> {
    let mut values = Vec::new();
    for (secret_name, _, _) in axrel_app::secret_policy::mcp_binding_requests(cfg) {
        if let Ok(bytes) = state.secrets.get(&secret_name) {
            values.push(bytes.to_vec());
        }
    }
    values
}

fn map_transport_error(err: McpTransportError, masker: &StreamMasker) -> Response {
    match err {
        McpTransportError::BindingRequired { secret, target } => tool_error(
            StatusCode::FORBIDDEN,
            "approval_required",
            format!("secret://{secret} is not bound to {target}"),
            RequestState::NotSent,
            "Approve the SecretDestinationBinding request in Axrel, then retry",
        ),
        McpTransportError::RpcError(message) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_rpc_error",
            masker.mask_str(&message),
            RequestState::Completed,
            "Check the upstream MCP server logs",
        ),
        McpTransportError::AuthRejected(message) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_auth_rejected",
            masker.mask_str(&message),
            RequestState::NotSent,
            "Check the MCP server authentication headers",
        ),
        other => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_transport_error",
            masker.mask_str(&other.to_string()),
            RequestState::SentUnknown,
            "Refresh the MCP server connection",
        ),
    }
}

async fn rpc_with_server(
    state: &Arc<DaemonState>,
    server: &str,
    method: &str,
    params: Value,
    headers: &HeaderMap,
    group_ctx: Option<&axum::Extension<crate::router_guard::GroupSocketContext>>,
) -> Result<Value, Response> {
    let group_turn = crate::kb_routes::is_group_turn_request(state, headers, group_ctx);
    let read_only_turn = headers
        .get("x-axrel-channel-turn-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .and_then(|t| state.turn_registry.is_read_only(t))
        .unwrap_or(false);
    if group_turn || read_only_turn {
        return Err(tool_error(
            StatusCode::FORBIDDEN,
            "group_turn_read_only",
            format!("MCP {method} is disabled in read-only or group-chat turns"),
            RequestState::NotSent,
            "Access MCP prompts and resources from a direct owner session",
        ));
    }
    let policy = match state.policy.load() {
        Ok(policy) => policy,
        Err(err) => {
            return Err(tool_error(
                StatusCode::FORBIDDEN,
                "policy_tampered",
                format!("risk policy store is tampered or unreadable: {err}"),
                RequestState::NotSent,
                "Restore ~/.axrel/local/policy/tools.sealed.json from backup before accessing MCP",
            ));
        }
    };
    let agent = crate::tool_reach::caller_agent(headers);
    if let Some(resp) = crate::tool_reach::policy_block_response(
        &policy,
        &format!("{server}:{method}"),
        agent.as_deref(),
    ) {
        return Err(resp);
    }
    let Some(cfg) = mcp_server_config(state, server) else {
        return Err(tool_error(
            StatusCode::NOT_FOUND,
            "mcp_server_not_found",
            format!("MCP server not found: {server}"),
            RequestState::NotSent,
            "Refresh the MCP server list",
        ));
    };
    let ids = crate::secret_bindings::ensure_bindings(
        state,
        &axrel_app::secret_policy::mcp_binding_requests(&cfg),
    )
    .await;
    if !ids.is_empty() {
        return Err(tool_error(
            StatusCode::FORBIDDEN,
            "approval_required",
            format!(
                "secrets for MCP server '{server}' need destination approval (approval ids: {})",
                ids.join(", ")
            ),
            RequestState::NotSent,
            "Approve the SecretDestinationBinding request in Axrel, then retry",
        ));
    }
    let masker = StreamMasker::new(&collect_mcp_secrets(state, &cfg));
    let session_id = headers
        .get("x-axrel-tool-session")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("__catalog__");
    let raw_result = match &cfg.transport {
        McpTransportConfig::Stdio { .. } => {
            let proc = state
                .mcp_stdio_pool
                .get_or_spawn(session_id, &cfg, &state.secrets, &state.bindings)
                .await
                .map_err(|e| map_transport_error(e, &masker))?;
            let mut guard = proc.lock().await;
            let result = guard.json_rpc(method, params).await;
            drop(guard);
            if matches!(&result, Err(McpTransportError::Transport { .. })) {
                state.mcp_stdio_pool.evict(session_id, server).await;
            }
            result.map_err(|e| map_transport_error(e, &masker))?
        }
        McpTransportConfig::Http { .. } => {
            let session = state
                .mcp_http_pool
                .get_or_connect(session_id, &cfg, &state.secrets, &state.bindings)
                .await
                .map_err(|e| map_transport_error(e, &masker))?;
            let mut guard = session.lock().await;
            guard
                .json_rpc(method, params, &state.secrets)
                .await
                .map_err(|e| map_transport_error(e, &masker))?
        }
    };
    let mut masked = raw_result;
    masker.mask_json_value(&mut masked);
    let trace_id = headers
        .get("x-axrel-trace")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let guarded = guard_tool_output(
        masked,
        &state.paths.tool_outputs_dir(),
        trace_id,
        configured_max_output_bytes(),
    );
    Ok(guarded.output)
}

pub async fn handle_list_prompts(
    State(state): State<Arc<DaemonState>>,
    Path(server): Path<String>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
) -> Response {
    match rpc_with_server(
        &state,
        &server,
        "prompts/list",
        json!({}),
        &headers,
        group_ctx.as_ref(),
    )
    .await
    {
        Ok(result) => Json(json!({
            "server": server,
            "prompts": result.get("prompts").cloned().unwrap_or_else(|| json!([])),
            "next_cursor": result.get("nextCursor").cloned(),
        }))
        .into_response(),
        Err(resp) => resp,
    }
}

pub async fn handle_get_prompt(
    State(state): State<Arc<DaemonState>>,
    Path(server): Path<String>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Json(req): Json<PromptGetRequest>,
) -> Response {
    let arguments = if req.arguments.is_null() {
        json!({})
    } else {
        req.arguments
    };
    let params = json!({"name": req.name, "arguments": arguments});
    match rpc_with_server(
        &state,
        &server,
        "prompts/get",
        params,
        &headers,
        group_ctx.as_ref(),
    )
    .await
    {
        Ok(result) => {
            Json(json!({"server": server, "prompt": req.name, "result": result})).into_response()
        }
        Err(resp) => resp,
    }
}

pub async fn handle_list_resources(
    State(state): State<Arc<DaemonState>>,
    Path(server): Path<String>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
) -> Response {
    match rpc_with_server(
        &state,
        &server,
        "resources/list",
        json!({}),
        &headers,
        group_ctx.as_ref(),
    )
    .await
    {
        Ok(result) => Json(json!({
            "server": server,
            "resources": result.get("resources").cloned().unwrap_or_else(|| json!([])),
            "resource_templates": result
                .get("resourceTemplates")
                .cloned()
                .unwrap_or_else(|| json!([])),
        }))
        .into_response(),
        Err(resp) => resp,
    }
}

pub async fn handle_read_resource(
    State(state): State<Arc<DaemonState>>,
    Path(server): Path<String>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Json(req): Json<ResourceReadRequest>,
) -> Response {
    let params = json!({"uri": req.uri});
    match rpc_with_server(
        &state,
        &server,
        "resources/read",
        params,
        &headers,
        group_ctx.as_ref(),
    )
    .await
    {
        Ok(result) => {
            Json(json!({"server": server, "uri": req.uri, "result": result})).into_response()
        }
        Err(resp) => resp,
    }
}
