//! Daemon HTTP handlers for Channels (`/v1/channels/*`).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use coffer_ipc::channel::{
    ChannelConfig, ChannelListResponse, ChannelNotifyRequest, ChannelReadThreadRequest,
    ChannelUnpairRequest,
};

use crate::{DaemonState, api_error};

fn turn_token_header(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-coffer-channel-turn-token")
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
            "Run `coffer channel list --json`",
        ),
    }
}

pub async fn handle_toggle_channel(
    State(state): State<Arc<DaemonState>>,
    AxumPath(target): AxumPath<String>,
) -> Response {
    let local = state.paths.local_dir();
    let mut channels = match coffer_infra::channel_store::load_channels(&local) {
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
            "Run `coffer channel list --json`",
        );
    };
    cfg.enabled = !cfg.enabled;
    let updated = cfg.clone();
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
            "Run `coffer channel list --json`",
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
            "Run `coffer channel list --json`",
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
            "Run `coffer channel list --json`",
        ),
    }
}

pub async fn handle_channel_notify(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    Json(request): Json<ChannelNotifyRequest>,
) -> Response {
    if let Some(token) = turn_token_header(&headers)
        && state.turn_registry.is_read_only(token) == Some(true)
    {
        return channel_error(
            StatusCode::FORBIDDEN,
            "channel_notify_read_only",
            "Read-only turns cannot send channel notifications.".to_owned(),
            "Ask the bot's owner to send the notification",
        );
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
        Err(message) => channel_error(
            StatusCode::FORBIDDEN,
            "channel_read_thread_failed",
            message,
            "Call this from inside a running channel turn with COFFER_CHANNEL_TURN_TOKEN",
        ),
    }
}
