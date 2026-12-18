//! Restricted read-only knowledge image asset endpoint (G10).

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use coffer_infra::kb_asset::{AssetError, read_knowledge_asset};
use serde::Deserialize;

use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct AssetQuery {
    pub path: String,
}

fn error_response(err: AssetError) -> Response {
    let status = match err.code {
        "invalid_knowledge_path" => StatusCode::BAD_REQUEST,
        "knowledge_asset_forbidden" => StatusCode::FORBIDDEN,
        "knowledge_asset_not_found" => StatusCode::NOT_FOUND,
        "knowledge_asset_too_large" => StatusCode::PAYLOAD_TOO_LARGE,
        "knowledge_asset_unsupported_type" => StatusCode::UNSUPPORTED_MEDIA_TYPE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    let next_action = match err.code {
        "invalid_knowledge_path" => "Use a relative image path inside vault/knowledge",
        "knowledge_asset_forbidden" => {
            "Only regular non-executable images inside vault/knowledge are served"
        }
        "knowledge_asset_not_found" => "Refresh the knowledge list",
        "knowledge_asset_too_large" => "Open the image directly from the vault",
        "knowledge_asset_unsupported_type" => {
            "Only png, jpg, jpeg, gif, webp and svg assets are supported"
        }
        _ => "Check vault/knowledge permissions",
    };
    api_error(status, err.code, err.message, next_action)
}

pub async fn handle_knowledge_asset(
    State(state): State<Arc<DaemonState>>,
    Query(query): Query<AssetQuery>,
) -> Response {
    let root = state.paths.knowledge_dir();
    let raw_path = query.path;
    let result = tokio::task::spawn_blocking(move || read_knowledge_asset(&root, &raw_path)).await;
    match result {
        Ok(Ok(asset)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, asset.mime)
            .header(header::CONTENT_LENGTH, asset.size.to_string())
            .header("x-content-type-options", "nosniff")
            .header("cache-control", "no-store")
            .header(
                "content-security-policy",
                "default-src 'none'; style-src 'unsafe-inline'; sandbox",
            )
            .body(axum::body::Body::from(asset.bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        Ok(Err(err)) => error_response(err),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_asset_read_failed",
            err.to_string(),
            "Retry opening the asset",
        ),
    }
}
