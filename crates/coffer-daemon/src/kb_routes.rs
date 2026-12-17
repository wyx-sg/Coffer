//! Daemon HTTP routes for knowledge collections, lint and four-signal search.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use coffer_infra::kb_store::{lint_knowledge, list_collection_summaries};
use coffer_ipc::{KbCollectionsResponse, KbLintResponse, KbSearchRequest, KbSearchResponse};
use serde::Deserialize;

use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct LintRequest {
    #[serde(default)]
    pub collection: Option<String>,
    #[serde(default, rename = "strict")]
    pub _strict: bool,
}

fn today_epoch_days() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs() / 86_400).unwrap_or(0))
        .unwrap_or(0)
}

pub async fn handle_collections(State(state): State<Arc<DaemonState>>) -> Response {
    Json(KbCollectionsResponse {
        collections: list_collection_summaries(&state.paths),
    })
    .into_response()
}

pub async fn handle_lint(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<LintRequest>,
) -> Response {
    let result: KbLintResponse =
        lint_knowledge(&state.paths, req.collection.as_deref(), today_epoch_days());
    Json(result).into_response()
}

pub async fn handle_search(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    Json(request): Json<KbSearchRequest>,
) -> Response {
    let group_turn = headers
        .get("x-coffer-channel-turn-token")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .and_then(|token| state.turn_registry.is_group_turn(token))
        .unwrap_or(false);
    match state.kb_index.search(&state.paths, &request, group_turn) {
        Ok(response) => Json::<KbSearchResponse>(response).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "kb_search_failed",
            err,
            "Check ~/.coffer/vault/knowledge and local/kb-index.db permissions",
        ),
    }
}
