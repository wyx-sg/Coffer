//! Daemon HTTP handlers for Channels (`/v1/channels/*`) and knowledge search
//! with turn-scoped group privacy filtering.

use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use coffer_ipc::channel::{
    ChannelActionResponse, ChannelConfig, ChannelListResponse, ChannelNotifyRequest,
    ChannelReadThreadRequest, ChannelSummary, ChannelUnpairRequest, PairingIssueResponse,
};
use serde::{Deserialize, Serialize};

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
    Json(request): Json<ChannelNotifyRequest>,
) -> Response {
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

// -- knowledge search (minimal c1 search + group privacy filter) --------------

#[derive(Debug, Deserialize)]
pub struct KbSearchRequest {
    pub query: String,
}

#[derive(Debug, Serialize)]
pub(crate) struct KbSearchHit {
    pub path: String,
    pub title: String,
    pub collection: String,
    pub snippet: String,
    pub verified_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct KbSearchResponse {
    pub docs: Vec<KbSearchHit>,
}

pub async fn handle_knowledge_search(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    Json(request): Json<KbSearchRequest>,
) -> Response {
    let group_turn = turn_token_header(&headers)
        .map(|token| state.turn_registry.is_group_turn(token).unwrap_or(false))
        .unwrap_or(false);
    let root = state.paths.knowledge_dir();
    let docs = search_knowledge_docs(&root, &request.query, group_turn);
    Json(KbSearchResponse { docs }).into_response()
}

pub(crate) fn search_knowledge_docs(
    root: &Path,
    query: &str,
    group_turn: bool,
) -> Vec<KbSearchHit> {
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    collect_markdown(root, &mut files);
    let tokens: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(str::to_owned)
        .filter(|t| !t.is_empty())
        .collect();
    let mut hits: Vec<(usize, KbSearchHit)> = Vec::new();
    for file in files {
        let Ok(relative) = file.strip_prefix(root) else {
            continue;
        };
        let collection = relative
            .components()
            .next()
            .and_then(|c| c.as_os_str().to_str())
            .unwrap_or("")
            .to_owned();
        if group_turn && collection_is_private(root, &collection) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let lower = text.to_lowercase();
        let title = extract_title(&text).unwrap_or_else(|| relative.display().to_string());
        let rel_str = relative.display().to_string();
        let haystack = format!(
            "{} {} {}",
            rel_str.to_lowercase(),
            collection.to_lowercase(),
            lower
        );
        let score = if tokens.is_empty() {
            1
        } else {
            tokens
                .iter()
                .filter(|token| haystack.contains(token.as_str()))
                .count()
        };
        if !tokens.is_empty() && score == 0 {
            continue;
        }
        let snippet: String = text
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty() && !line.starts_with('#'))
            .unwrap_or("")
            .chars()
            .take(160)
            .collect();
        hits.push((
            score,
            KbSearchHit {
                path: rel_str,
                title,
                collection,
                snippet,
                verified_at: extract_verified(&text),
            },
        ));
    }
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    hits.into_iter().take(30).map(|(_, hit)| hit).collect()
}

fn collection_is_private(root: &Path, collection: &str) -> bool {
    if collection.is_empty() {
        return false;
    }
    let readme = root.join(collection).join("README.md");
    let Ok(text) = std::fs::read_to_string(readme) else {
        return false;
    };
    let mut private = false;
    for line in text.lines() {
        let normalized: String = line.trim().trim_start_matches('-').trim().to_lowercase();
        if let Some(value) = normalized.strip_prefix("visibility:") {
            if value.trim() == "private" {
                private = true;
            }
        }
        if let Some(value) = normalized.strip_prefix("allow_group_chat:") {
            if value.trim() == "false" {
                private = true;
            }
        }
    }
    private
}

fn collect_markdown(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            collect_markdown(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

fn extract_title(text: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(heading) = trimmed.strip_prefix("# ") {
            let clean = heading.trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}

fn extract_verified(text: &str) -> Option<String> {
    let mut fallback: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim().trim_start_matches('-').trim();
        if let Some(value) = trimmed.strip_prefix("verified_at:") {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
        if let Some(value) = trimmed.strip_prefix("verified:") {
            let value = value.trim().trim_matches('"').trim_matches('\'');
            if !value.is_empty() && fallback.is_none() {
                fallback = Some(value.to_owned());
            }
        }
    }
    fallback
}

#[allow(dead_code)]
fn _keep_types(_: &ChannelSummary, _: &ChannelActionResponse, _: &PairingIssueResponse) {}
