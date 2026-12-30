//! Daemon HTTP routes for knowledge collections, lint and four-signal search.

use std::sync::Arc;

use axrel_infra::kb_docs::{doc_detail, list_docs};
use axrel_infra::kb_lint::lint_knowledge_filtered;
use axrel_infra::kb_summary::list_collection_summaries;
use axrel_ipc::{
    KbCollectionsResponse, KbDocDetailResponse, KbDocsResponse, KbLintResponse, KbSearchRequest,
    KbSearchResponse,
};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::knowledge_asset::safe_knowledge_path;
use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct DocsQuery {
    pub collection: Option<String>,
    pub kind: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct DocPathQuery {
    pub path: String,
}

#[derive(Debug, Deserialize)]
pub struct LintRequest {
    #[serde(default)]
    pub collection: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default, rename = "strict")]
    pub _strict: bool,
}

fn today_epoch_days() -> i64 {
    axrel_infra::kb_summary::today_epoch_days()
}

pub async fn handle_collections(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
) -> Response {
    let group_turn = is_group_turn_request(&state, &headers, group_ctx.as_ref());
    let paths = state.paths.clone();
    match tokio::task::spawn_blocking(move || {
        let mut collections = list_collection_summaries(&paths);
        if group_turn {
            let kb_dir = paths.knowledge_dir();
            collections.retain(|c| !collection_private_in_group(&kb_dir, &c.name));
        }
        collections
    })
    .await
    {
        Ok(collections) => Json(KbCollectionsResponse { collections }).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_collections_failed",
            err.to_string(),
            "Retry the operation",
        ),
    }
}

pub async fn handle_lint(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Json(req): Json<LintRequest>,
) -> Response {
    let group_turn = is_group_turn_request(&state, &headers, group_ctx.as_ref());
    let paths = state.paths.clone();
    match tokio::task::spawn_blocking(move || {
        let kb_dir = paths.knowledge_dir();
        if group_turn
            && let Some(coll) = req.collection.as_deref().filter(|v| !v.trim().is_empty())
            && collection_private_in_group(&kb_dir, coll)
        {
            return Err((
                StatusCode::FORBIDDEN,
                "knowledge_private_collection",
                format!("Collection '{coll}' is private and not accessible in group turns"),
                "Access private knowledge only from a direct session",
            ));
        }
        let mut result: KbLintResponse = lint_knowledge_filtered(
            &paths,
            req.collection.as_deref(),
            req.path.as_deref().filter(|v| !v.trim().is_empty()),
            today_epoch_days(),
        );
        if group_turn {
            result.findings.retain(|finding| {
                finding
                    .path
                    .as_deref()
                    .and_then(|p| p.split('/').next())
                    .is_none_or(|c| !collection_private_in_group(&kb_dir, c))
            });
            for group in &mut result.groups {
                group.count = result
                    .findings
                    .iter()
                    .filter(|f| f.kind == group.kind)
                    .count();
            }
            result.groups.retain(|g| g.count > 0);
            result.error_count = result
                .findings
                .iter()
                .filter(|f| f.severity == "error")
                .count();
            result.warning_count = result
                .findings
                .iter()
                .filter(|f| f.severity == "warning")
                .count();
        }
        Ok(result)
    })
    .await
    {
        Ok(Ok(result)) => Json(result).into_response(),
        Ok(Err((status, code, msg, next))) => api_error(status, code, msg, next),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_lint_failed",
            err.to_string(),
            "Retry the operation",
        ),
    }
}

pub(crate) fn is_group_turn_request(
    state: &DaemonState,
    headers: &HeaderMap,
    group_ctx: Option<&axum::Extension<crate::router_guard::GroupSocketContext>>,
) -> bool {
    group_ctx.is_some_and(|ctx| ctx.0.group_turn)
        || headers
            .get("x-axrel-channel-turn-token")
            .and_then(|v| v.to_str().ok())
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .and_then(|token| state.turn_registry.is_group_turn(token))
            .unwrap_or(false)
}

pub(crate) fn collection_private_in_group(
    knowledge_dir: &std::path::Path,
    collection: &str,
) -> bool {
    let readme = knowledge_dir.join(collection).join("README.md");
    let cfg = std::fs::read_to_string(readme)
        .map(|content| axrel_domain::kb_frontmatter::parse_collection_config(&content))
        .unwrap_or_default();
    cfg.allow_group_chat == Some(false)
        || cfg
            .visibility
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("private"))
}

pub async fn handle_list_docs(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Query(q): Query<DocsQuery>,
) -> Response {
    let group_turn = is_group_turn_request(&state, &headers, group_ctx.as_ref());
    let index = Arc::clone(&state.kb_index);
    let paths = state.paths.clone();
    let collection = q.collection.filter(|v| !v.trim().is_empty());
    let kind = q.kind.filter(|v| !v.trim().is_empty());
    match tokio::task::spawn_blocking(move || {
        let mut resp = list_docs(&index, &paths, collection.as_deref(), kind.as_deref())?;
        if group_turn {
            let kb_dir = paths.knowledge_dir();
            resp.docs
                .retain(|doc| !collection_private_in_group(&kb_dir, &doc.collection));
        }
        Ok::<KbDocsResponse, String>(resp)
    })
    .await
    {
        Ok(Ok(response)) => Json::<KbDocsResponse>(response).into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_list_failed",
            err,
            "Check ~/.axrel/vault/knowledge and local/kb-index.db permissions",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_list_failed",
            err.to_string(),
            "Retry the operation",
        ),
    }
}

pub async fn handle_get_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Query(q): Query<DocPathQuery>,
) -> Response {
    let group_turn = is_group_turn_request(&state, &headers, group_ctx.as_ref());
    let index = Arc::clone(&state.kb_index);
    let paths = state.paths.clone();
    match tokio::task::spawn_blocking(move || {
        let Some((rel, _)) = safe_knowledge_path(&paths.knowledge_dir(), &q.path) else {
            return Err((
                StatusCode::BAD_REQUEST,
                "invalid_knowledge_path",
                "Invalid markdown path".to_owned(),
                "Use a relative `.md` path like `runbooks/deploy.md`",
            ));
        };
        if group_turn
            && let Some(collection) = rel.split('/').next()
            && collection_private_in_group(&paths.knowledge_dir(), collection)
        {
            return Err((
                StatusCode::FORBIDDEN,
                "knowledge_private_collection",
                format!("Collection '{collection}' is private and not accessible in group turns"),
                "Access private knowledge only from a direct session",
            ));
        }
        match doc_detail(&index, &paths, &rel) {
            Ok(response) => Ok(response),
            Err(err) if err.starts_with("knowledge_not_found") => Err((
                StatusCode::NOT_FOUND,
                "knowledge_not_found",
                format!("Markdown file not found: {rel}"),
                "Refresh the knowledge list",
            )),
            Err(err) => Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "knowledge_detail_failed",
                err,
                "Check vault/knowledge permissions",
            )),
        }
    })
    .await
    {
        Ok(Ok(response)) => Json::<KbDocDetailResponse>(response).into_response(),
        Ok(Err((status, code, msg, next))) => api_error(status, code, msg, next),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_detail_failed",
            err.to_string(),
            "Retry the operation",
        ),
    }
}

pub async fn handle_search(
    State(state): State<Arc<DaemonState>>,
    headers: HeaderMap,
    group_ctx: Option<axum::Extension<crate::router_guard::GroupSocketContext>>,
    Json(request): Json<KbSearchRequest>,
) -> Response {
    let via_group_socket = group_ctx.as_ref().is_some_and(|ctx| ctx.0.group_turn);
    let group_turn = is_group_turn_request(&state, &headers, group_ctx.as_ref());
    let index = Arc::clone(&state.kb_index);
    let paths = state.paths.clone();
    match tokio::task::spawn_blocking(move || index.search(&paths, &request, group_turn)).await {
        Ok(Ok(mut response)) => {
            // Never disclose private collection names over an untrusted `group.sock` turn
            // (simulated admin/CLI group searches still return `excluded_collections` per spec).
            if via_group_socket {
                response.excluded_collections.clear();
            }
            Json::<KbSearchResponse>(response).into_response()
        }
        Ok(Err(err)) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "kb_search_failed",
            err,
            "Check ~/.axrel/vault/knowledge and local/kb-index.db permissions",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "kb_search_failed",
            err.to_string(),
            "Retry the knowledge search",
        ),
    }
}
