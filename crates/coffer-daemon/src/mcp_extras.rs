//! MCP Prompts and Resources discovery/invocation over stdio and Streamable HTTP.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use coffer_domain::RequestState;
use coffer_infra::mcp_client::McpTransportError;
use coffer_infra::mcp_config::McpTransportConfig;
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

fn map_transport_error(err: McpTransportError) -> Response {
    match err {
        McpTransportError::BindingRequired { secret, target } => tool_error(
            StatusCode::FORBIDDEN,
            "approval_required",
            format!("secret://{secret} is not bound to {target}"),
            RequestState::NotSent,
            "Approve the SecretDestinationBinding request in Coffer, then retry",
        ),
        McpTransportError::RpcError(message) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_rpc_error",
            message,
            RequestState::Completed,
            "Check the upstream MCP server logs",
        ),
        McpTransportError::AuthRejected(message) => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_auth_rejected",
            message,
            RequestState::NotSent,
            "Check the MCP server authentication headers",
        ),
        other => tool_error(
            StatusCode::BAD_GATEWAY,
            "mcp_transport_error",
            other.to_string(),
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
) -> Result<Value, Response> {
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
        &coffer_app::secret_policy::mcp_binding_requests(&cfg),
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
            "Approve the SecretDestinationBinding request in Coffer, then retry",
        ));
    }
    let session_id = headers
        .get("x-coffer-tool-session")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or("__catalog__");
    match &cfg.transport {
        McpTransportConfig::Stdio { .. } => {
            let proc = state
                .mcp_stdio_pool
                .get_or_spawn(session_id, &cfg, &state.secrets, &state.bindings)
                .await
                .map_err(map_transport_error)?;
            let mut guard = proc.lock().await;
            let result = guard.json_rpc(method, params).await;
            drop(guard);
            if matches!(&result, Err(McpTransportError::Transport { .. })) {
                state.mcp_stdio_pool.evict(session_id, server).await;
            }
            result.map_err(map_transport_error)
        }
        McpTransportConfig::Http { .. } => {
            let session = state
                .mcp_http_pool
                .get_or_connect(session_id, &cfg, &state.secrets, &state.bindings)
                .await
                .map_err(map_transport_error)?;
            let mut guard = session.lock().await;
            guard
                .json_rpc(method, params, &state.secrets)
                .await
                .map_err(map_transport_error)
        }
    }
}

pub async fn handle_list_prompts(
    State(state): State<Arc<DaemonState>>,
    Path(server): Path<String>,
    headers: HeaderMap,
) -> Response {
    match rpc_with_server(&state, &server, "prompts/list", json!({}), &headers).await {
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
    Json(req): Json<PromptGetRequest>,
) -> Response {
    let arguments = if req.arguments.is_null() {
        json!({})
    } else {
        req.arguments
    };
    let params = json!({"name": req.name, "arguments": arguments});
    match rpc_with_server(&state, &server, "prompts/get", params, &headers).await {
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
) -> Response {
    match rpc_with_server(&state, &server, "resources/list", json!({}), &headers).await {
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
    Json(req): Json<ResourceReadRequest>,
) -> Response {
    let params = json!({"uri": req.uri});
    match rpc_with_server(&state, &server, "resources/read", params, &headers).await {
        Ok(result) => {
            Json(json!({"server": server, "uri": req.uri, "result": result})).into_response()
        }
        Err(resp) => resp,
    }
}
