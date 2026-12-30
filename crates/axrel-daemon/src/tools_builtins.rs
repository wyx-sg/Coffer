//! Built-in Axrel tools exposed through the daemon tool gateway
//! (`axrel__channel_notify`, `axrel__channel_read_thread`, `axrel__kb_search`).

use std::sync::Arc;

use axrel_domain::{RequestState, RiskLevel};
use axrel_ipc::channel::{ChannelNotifyRequest, ChannelReadThreadRequest};
use axrel_ipc::{ToolCallRequest, ToolCallResponse, ToolSummary};
use axum::Json;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::DaemonState;
use crate::tools::tool_error;

pub(crate) fn builtin_summaries() -> Vec<ToolSummary> {
    vec![
        ToolSummary {
            name: "axrel__channel_notify".to_owned(),
            group: "axrel".to_owned(),
            active_env: "builtin".to_owned(),
            available_envs: vec!["builtin".to_owned()],
            risk: RiskLevel::Read,
            description: "Send the paired owner a direct message (optional local files)."
                .to_owned(),
            input_schema: Some(serde_json::json!({
                "type": "object",
                "properties": {
                    "text": {"type": "string"},
                    "title": {"type": "string"},
                    "channel": {"type": "string"},
                    "files": {"type": "array", "items": {"type": "string"}}
                },
                "required": ["text"]
            })),
        },
        ToolSummary {
            name: "axrel__channel_read_thread".to_owned(),
            group: "axrel".to_owned(),
            active_env: "builtin".to_owned(),
            available_envs: vec!["builtin".to_owned()],
            risk: RiskLevel::Read,
            description: "Read earlier messages of the current channel thread (turn-scoped)."
                .to_owned(),
            input_schema: Some(serde_json::json!({
                "type": "object",
                "properties": {
                    "channel": {"type": "string"},
                    "chat_id": {"type": "string"},
                    "chat_kind": {"type": "string"},
                    "thread_id": {"type": "string"},
                    "before": {"type": "string"},
                    "limit": {"type": "integer"}
                }
            })),
        },
        ToolSummary {
            name: "axrel__kb_search".to_owned(),
            group: "axrel".to_owned(),
            active_env: "builtin".to_owned(),
            available_envs: vec!["builtin".to_owned()],
            risk: RiskLevel::Read,
            description:
                "Search local knowledge documents; group turns exclude private collections."
                    .to_owned(),
            input_schema: Some(serde_json::json!({
                "type": "object",
                "properties": {
                    "query": {"type": "string"},
                    "collections": {"type": "array", "items": {"type": "string"}},
                    "exclude_collections": {"type": "array", "items": {"type": "string"}},
                    "limit": {"type": "integer"},
                    "include_sources": {"type": "boolean"}
                },
                "required": ["query"]
            })),
        },
    ]
}

pub(super) async fn handle_builtin_call(
    state: &Arc<DaemonState>,
    req: &ToolCallRequest,
    headers: &HeaderMap,
    group_socket: bool,
) -> Response {
    let has_files = req.name == "axrel__channel_notify"
        && req
            .args
            .get("files")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|items| !items.is_empty());
    if req.dry_run {
        return Json(ToolCallResponse {
            ok: true,
            name: req.name.clone(),
            env: "builtin".to_owned(),
            risk: if has_files {
                RiskLevel::Destructive
            } else {
                RiskLevel::Read
            },
            request_state: RequestState::NotSent,
            status_code: None,
            output: None,
            dry_run_preview: None,
            truncated: false,
            full_output_path: None,
            next_action: None,
        })
        .into_response();
    }
    let token = headers
        .get("x-axrel-channel-turn-token")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let args = &req.args;
    match req.name.as_str() {
        "axrel__channel_notify" => {
            if group_socket
                || token.is_some_and(|value| state.turn_registry.is_read_only(value) == Some(true))
            {
                return tool_error(
                    StatusCode::FORBIDDEN,
                    "channel_notify_read_only",
                    "Read-only turns cannot send channel notifications.".to_owned(),
                    RequestState::NotSent,
                    "Ask the bot's owner to send the notification",
                );
            }
            let files: Vec<String> = args
                .get("files")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            if !files.is_empty() {
                let digest = axrel_domain::canonical_call_digest(
                    "axrel__channel_notify",
                    "builtin",
                    &req.args,
                );
                let Some(approval_id) = req.approval_id.as_deref() else {
                    let summary = format!("Send {} local file(s) via channel notify", files.len());
                    let queued = state
                        .approvals
                        .enqueue(crate::approvals::NewApproval {
                            kind: axrel_domain::ApprovalKind::DestructiveToolCall,
                            business_key: Some(format!("builtin:notify:{digest}")),
                            actor: "agent".to_owned(),
                            tool: req.name.clone(),
                            env: "builtin".to_owned(),
                            summary,
                            target_digest: digest,
                            nonce: None,
                            ttl_secs: 600,
                        })
                        .await;
                    let id = queued
                        .map(|(row, _)| row.id)
                        .unwrap_or_else(|_| "apr-pending".to_owned());
                    return tool_error(
                        StatusCode::FORBIDDEN,
                        "approval_required",
                        format!(
                            "Sending local files via axrel__channel_notify requires Touch ID approval (id={id})"
                        ),
                        RequestState::NotSent,
                        "Approve the request in Axrel and retry with --approval-id",
                    );
                };
                if let Err(message) = state
                    .approvals
                    .check_and_consume_for_call(approval_id, &digest)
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
            }
            let request = ChannelNotifyRequest {
                text: args
                    .get("text")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
                title: args
                    .get("title")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                key: None,
                approval_id: req.approval_id.clone(),
                channel: args
                    .get("channel")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                files,
            };
            match state.channels.notify(request).await {
                Ok(response) => builtin_ok(
                    &req.name,
                    serde_json::to_value(response).unwrap_or_default(),
                ),
                Err(message) => tool_error(
                    StatusCode::BAD_REQUEST,
                    "channel_notify_failed",
                    message,
                    RequestState::NotSent,
                    "Pair a channel first and check the message and files",
                ),
            }
        }
        "axrel__channel_read_thread" => {
            let Some(token) = token else {
                return tool_error(
                    StatusCode::FORBIDDEN,
                    "turn_token_required",
                    "axrel__channel_read_thread requires AXREL_CHANNEL_TURN_TOKEN".to_owned(),
                    RequestState::NotSent,
                    "Call this tool from inside a running channel turn",
                );
            };
            let request = ChannelReadThreadRequest {
                channel: args
                    .get("channel")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                chat_id: args
                    .get("chat_id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                chat_kind: args
                    .get("chat_kind")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                thread_id: args
                    .get("thread_id")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                before: args
                    .get("before")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                limit: args
                    .get("limit")
                    .and_then(serde_json::Value::as_u64)
                    .map(|v| v as usize),
                token: None,
            };
            match state.channels.read_thread(request, Some(token)).await {
                Ok(response) => builtin_ok(
                    &req.name,
                    serde_json::to_value(response).unwrap_or_default(),
                ),
                Err(message) => tool_error(
                    StatusCode::FORBIDDEN,
                    "channel_read_thread_failed",
                    message,
                    RequestState::NotSent,
                    "Call this from inside a running channel turn with a valid turn token",
                ),
            }
        }
        "axrel__kb_search" => {
            let query = args
                .get("query")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_owned();
            let collections = args
                .get("collections")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                });
            let exclude_collections = args
                .get("exclude_collections")
                .and_then(serde_json::Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                });
            let limit = args
                .get("limit")
                .and_then(serde_json::Value::as_u64)
                .map(|v| v as usize);
            let include_sources = args
                .get("include_sources")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            let group_turn = group_socket
                || token
                    .map(|value| state.turn_registry.is_group_turn(value).unwrap_or(false))
                    .unwrap_or(false);
            let request = axrel_ipc::KbSearchRequest {
                query,
                collections,
                exclude_collections,
                limit: Some(limit.unwrap_or(8).clamp(1, 20)),
                include_sources,
                simulate_group_turn: false,
            };
            let index = Arc::clone(&state.kb_index);
            let paths = state.paths.clone();
            let searched =
                tokio::task::spawn_blocking(move || index.search(&paths, &request, group_turn))
                    .await;
            match searched {
                Ok(Ok(mut response)) => {
                    if group_socket {
                        response.excluded_collections.clear();
                    }
                    builtin_ok(
                        &req.name,
                        serde_json::to_value(response).unwrap_or(serde_json::Value::Null),
                    )
                }
                Ok(Err(message)) => tool_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "kb_search_failed",
                    message,
                    RequestState::NotSent,
                    "Check knowledge files and local/kb-index.db permissions",
                ),
                Err(err) => tool_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "kb_search_failed",
                    err.to_string(),
                    RequestState::NotSent,
                    "Retry the knowledge search",
                ),
            }
        }
        other => tool_error(
            StatusCode::NOT_FOUND,
            "tool_not_found",
            format!("unknown builtin tool: {other}"),
            RequestState::NotSent,
            "Run `axrel tool search <query>`",
        ),
    }
}

fn builtin_ok(name: &str, output: serde_json::Value) -> Response {
    Json(ToolCallResponse {
        ok: true,
        name: name.to_owned(),
        env: "builtin".to_owned(),
        risk: RiskLevel::Read,
        request_state: RequestState::Completed,
        status_code: Some(200),
        output: Some(output),
        dry_run_preview: None,
        truncated: false,
        full_output_path: None,
        next_action: None,
    })
    .into_response()
}
