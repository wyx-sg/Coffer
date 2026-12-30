//! Daemon HTTP handlers for Channels (`/v1/channels/*`).

use std::sync::Arc;

use axrel_ipc::channel::{
    ChannelConfig, ChannelListResponse, ChannelNotifyRequest, ChannelReadThreadRequest,
    ChannelUnpairRequest,
};
use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

use crate::{DaemonState, api_error};

fn turn_token_header(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-axrel-channel-turn-token")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

fn channel_error(status: StatusCode, code: &str, message: String, next: &str) -> Response {
    api_error(status, code, message, next)
}

pub async fn handle_list_channels(State(state): State<Arc<DaemonState>>) -> Response {
    let response: ChannelListResponse = state.channels.list_channels().await;
    Json(response).into_response()
}

pub async fn handle_upsert_channel(
    State(state): State<Arc<DaemonState>>,
    Json(config): Json<ChannelConfig>,
) -> Response {
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.read().await;
    match state.channels.upsert_channel(config).await {
        Ok(summary) => Json(summary).into_response(),
        Err(message) => channel_error(
            StatusCode::BAD_REQUEST,
            "channel_invalid",
            message,
            "Check the channel configuration fields",
        ),
    }
}

pub async fn handle_remove_channel(
    State(state): State<Arc<DaemonState>>,
    AxumPath(target): AxumPath<String>,
) -> Response {
    match state.channels.remove_channel(&target).await {
        Ok(response) => Json(response).into_response(),
        Err(message) => channel_error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            message,
            "Run `axrel channel list --json`",
        ),
    }
}

pub async fn handle_toggle_channel(
    State(state): State<Arc<DaemonState>>,
    AxumPath(target): AxumPath<String>,
) -> Response {
    let local = state.paths.local_dir();
    let mut channels = match axrel_infra::channel_store::load_channels(&local) {
        Ok(list) => list,
        Err(err) => {
            return channel_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "channel_load_failed",
                err.to_string(),
                "Check local/channels.toml",
            );
        }
    };
    let Some(cfg) = channels
        .iter_mut()
        .find(|c| c.uid == target || c.name == target)
    else {
        return channel_error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            format!("channel not found: {target}"),
            "Run `axrel channel list --json`",
        );
    };
    cfg.enabled = !cfg.enabled;
    let updated = cfg.clone();
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.read().await;
    match state.channels.upsert_channel(updated).await {
        Ok(summary) => Json(summary).into_response(),
        Err(message) => channel_error(
            StatusCode::BAD_REQUEST,
            "channel_invalid",
            message,
            "Check the channel configuration fields",
        ),
    }
}

pub async fn handle_channel_status(
    State(state): State<Arc<DaemonState>>,
    AxumPath(target): AxumPath<String>,
) -> Response {
    match state.channels.channel_status(&target).await {
        Ok(status) => Json(status).into_response(),
        Err(message) => channel_error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            message,
            "Run `axrel channel list --json`",
        ),
    }
}

pub async fn handle_issue_pairing(
    State(state): State<Arc<DaemonState>>,
    AxumPath(target): AxumPath<String>,
) -> Response {
    match state.channels.issue_pairing(&target).await {
        Ok(response) => Json(response).into_response(),
        Err(message) => channel_error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            message,
            "Run `axrel channel list --json`",
        ),
    }
}

pub async fn handle_unpair(
    State(state): State<Arc<DaemonState>>,
    AxumPath(target): AxumPath<String>,
    Json(request): Json<ChannelUnpairRequest>,
) -> Response {
    match state
        .channels
        .unpair_sender(&target, request.sender_id.trim())
        .await
    {
        Ok(response) => Json(response).into_response(),
        Err(message) => channel_error(
            StatusCode::BAD_REQUEST,
            "channel_unpair_failed",
            message,
            "Check the channel and sender_id",
        ),
    }
}

pub async fn handle_restart_channel(
    State(state): State<Arc<DaemonState>>,
    AxumPath(target): AxumPath<String>,
) -> Response {
    match state.channels.restart_channel(&target).await {
        Ok(response) => Json(response).into_response(),
        Err(message) => channel_error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            message,
            "Run `axrel channel list --json`",
        ),
    }
}

pub async fn handle_channel_notify(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Json(request): Json<ChannelNotifyRequest>,
) -> Response {
    let group_socket = group_ctx.is_some_and(|ctx| ctx.0.group_turn);
    if group_socket
        || turn_token_header(&headers)
            .is_some_and(|token| state.turn_registry.is_read_only(token) == Some(true))
    {
        return channel_error(
            StatusCode::FORBIDDEN,
            "channel_notify_read_only",
            "Read-only turns cannot send channel notifications.".to_owned(),
            "Ask the bot's owner to send the notification",
        );
    }
    if !request.files.is_empty() {
        let rot_lock = Arc::clone(&state.rotation_lock);
        let _rot_guard = rot_lock.read().await;
        let digest = axrel_domain::canonical_call_digest(
            "axrel__channel_notify",
            "builtin",
            &serde_json::json!({
                "text": request.text,
                "title": request.title,
                "channel": request.channel,
                "files": request.files,
            }),
        );
        let Some(approval_id) = request.approval_id.as_deref() else {
            let summary = format!(
                "Send {} local file(s) via channel notify",
                request.files.len()
            );
            let queued = state
                .approvals
                .enqueue(crate::approvals::NewApproval {
                    kind: axrel_domain::ApprovalKind::DestructiveToolCall,
                    business_key: Some(format!("channel:notify:{digest}")),
                    actor: "agent".to_owned(),
                    tool: "axrel__channel_notify".to_owned(),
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
            return channel_error(
                StatusCode::FORBIDDEN,
                "approval_required",
                format!(
                    "Sending local files via channel notify requires Touch ID approval (id={id})"
                ),
                "Approve the request in Axrel and retry with approval_id",
            );
        };
        if let Err(message) = state
            .approvals
            .check_and_consume_for_call(approval_id, &digest)
            .await
        {
            return channel_error(
                StatusCode::FORBIDDEN,
                "approval_invalid",
                message,
                "Approve a fresh request and retry with its approval_id",
            );
        }
    }
    match state.channels.notify(request).await {
        Ok(response) => Json(response).into_response(),
        Err(message) => channel_error(
            StatusCode::BAD_REQUEST,
            "channel_notify_failed",
            message,
            "Pair a channel and check the text/files",
        ),
    }
}

pub async fn handle_channel_read_thread(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    Json(request): Json<ChannelReadThreadRequest>,
) -> Response {
    let token = turn_token_header(&headers).map(str::to_owned);
    match state.channels.read_thread(request, token.as_deref()).await {
        Ok(response) => Json(response).into_response(),
        Err(message) => {
            let code = if token.is_none() {
                "turn_token_required"
            } else {
                "channel_read_thread_failed"
            };
            channel_error(
                StatusCode::FORBIDDEN,
                code,
                message,
                "Call this from inside a running channel turn with AXREL_CHANNEL_TURN_TOKEN",
            )
        }
    }
}
