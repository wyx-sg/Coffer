//! Daemon HTTP handlers for knowledge document listing, detail, create, trash and restore.

use std::fs;
use std::path::Path as StdPath;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::kb_docs::{doc_detail, list_docs};
use coffer_infra::kb_mutations::{KbOpError, create_collection, create_document};
use coffer_infra::kb_summary::today_epoch_days;
use coffer_infra::sqlite::AuditRecord;
use coffer_ipc::{
    KbDeleteResponse, KbDocDetailResponse, KbDocsResponse, KbNewCollectionRequest, KbNewDocRequest,
    KbRestoreRequest, KbRestoreResponse,
};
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
pub struct SaveKnowledgeRequest {
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub if_absent: bool,
    #[serde(default)]
    pub expected_mtime: Option<i64>,
}

struct ApiFail {
    status: StatusCode,
    code: &'static str,
    message: String,
    next: &'static str,
}

impl ApiFail {
    fn response(self) -> Response {
        api_error(self.status, self.code, self.message, self.next)
    }
}
fn fail(
    status: StatusCode,
    code: &'static str,
    message: impl Into<String>,
    next: &'static str,
) -> ApiFail {
    ApiFail {
        status,
        code,
        message: message.into(),
        next,
    }
}

fn bad(code: &'static str, message: impl Into<String>, next: &'static str) -> ApiFail {
    fail(StatusCode::BAD_REQUEST, code, message, next)
}

fn conflict(code: &'static str, message: impl Into<String>, next: &'static str) -> ApiFail {
    fail(StatusCode::CONFLICT, code, message, next)
}

fn internal(code: &'static str, message: impl Into<String>, next: &'static str) -> ApiFail {
    fail(StatusCode::INTERNAL_SERVER_ERROR, code, message, next)
}

fn io_fail(err: impl std::fmt::Display, next: &'static str) -> ApiFail {
    internal("io_error", err.to_string(), next)
}

async fn run_blocking<T, F>(code: &'static str, f: F) -> Result<T, Response>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| internal(code, "background task failed", "Retry the operation").response())
}

fn sync_index(index: &coffer_infra::kb_index::KbIndex, knowledge_dir: &StdPath) {
    if let Err(err) = index.sync(knowledge_dir) {
        eprintln!("knowledge index sync failed: {err}");
    }
}

fn audit(state: &DaemonState, action: &str, target: String, detail: String) {
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: action.to_owned(),
        target,
        outcome: "ok".to_owned(),
        detail,
    });
}

fn op_error(err: KbOpError) -> Response {
    let status = match err.code {
        "knowledge_exists" | "knowledge_collection_exists" | "knowledge_conflict" => {
            StatusCode::CONFLICT
        }
        "knowledge_not_found" | "knowledge_collection_not_found" | "knowledge_trash_not_found" => {
            StatusCode::NOT_FOUND
        }
        "io_error" => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    };
    api_error(status, err.code, err.message, &err.next_action)
}

pub async fn handle_list_docs(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DocsQuery>,
) -> Response {
    let index = Arc::clone(&state.kb_index);
    let paths = state.paths.clone();
    let collection = q.collection.filter(|v| !v.trim().is_empty());
    let kind = q.kind.filter(|v| !v.trim().is_empty());
    let result = run_blocking("knowledge_list_failed", move || {
        list_docs(&index, &paths, collection.as_deref(), kind.as_deref())
    })
    .await;
    match result {
        Ok(Ok(response)) => Json::<KbDocsResponse>(response).into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_list_failed",
            err,
            "Check ~/.coffer/vault/knowledge and local/kb-index.db permissions",
        ),
        Err(resp) => resp,
    }
}

pub async fn handle_get_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DocPathQuery>,
) -> Response {
    let index = Arc::clone(&state.kb_index);
    let paths = state.paths.clone();
    let result = run_blocking("knowledge_detail_failed", move || {
        let Some((rel, _)) = safe_knowledge_path(&paths.knowledge_dir(), &q.path) else {
            return Err(bad(
                "invalid_knowledge_path",
                "Invalid markdown path",
                "Use a relative `.md` path like `runbooks/deploy.md`",
            ));
        };
        match doc_detail(&index, &paths, &rel) {
            Ok(response) => Ok(response),
            Err(err) if err.starts_with("knowledge_not_found") => Err(fail(
                StatusCode::NOT_FOUND,
                "knowledge_not_found",
                format!("Markdown file not found: {rel}"),
                "Refresh the knowledge list",
            )),
            Err(err) => Err(internal(
                "knowledge_detail_failed",
                err,
                "Check vault/knowledge permissions",
            )),
        }
    })
    .await;
    match result {
        Ok(Ok(response)) => Json::<KbDocDetailResponse>(response).into_response(),
        Ok(Err(fail)) => fail.response(),
        Err(resp) => resp,
    }
}

pub async fn handle_save_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SaveKnowledgeRequest>,
) -> Response {
    let index = Arc::clone(&state.kb_index);
    let paths = state.paths.clone();
    let req_path = req.path.clone();
    let content = req.content.clone();
    let result = run_blocking("knowledge_save_failed", move || {
        let Some((rel, full)) = safe_knowledge_path(&paths.knowledge_dir(), &req_path) else {
            return Err(bad(
                "invalid_knowledge_path",
                "Path must be a safe relative Markdown filename",
                "Use a filename like `architecture.md`",
            ));
        };
        if !req.if_absent && req.expected_mtime.is_none() {
            return Err(bad(
                "conflict_guard_required",
                "Writing an existing document requires `if_absent` or `expected_mtime`",
                "Create new documents with POST /v1/knowledge/new or pass expected_mtime",
            ));
        }
        let existing_mtime = fs::metadata(&full)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        if let Some(current) = existing_mtime {
            if req.if_absent {
                return Err(conflict(
                    "knowledge_exists",
                    format!("{rel} already exists"),
                    "Open the existing document instead",
                ));
            }
            if req
                .expected_mtime
                .is_some_and(|expected| expected != current)
            {
                return Err(conflict(
                    "knowledge_conflict",
                    format!("{rel} changed on disk"),
                    "Reload the document and re-apply your edit",
                ));
            }
        } else if !req.if_absent {
            return Err(conflict(
                "knowledge_conflict",
                format!("{rel} no longer exists"),
                "Refresh the knowledge list",
            ));
        }
        if let Some(parent) = full.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                return Err(io_fail(err, "Check vault/knowledge permissions"));
            }
        }
        if let Err(err) = fs::write(&full, &content) {
            return Err(io_fail(err, "Check vault/knowledge permissions"));
        }
        sync_index(&index, &paths.knowledge_dir());
        Ok(
            doc_detail(&index, &paths, &rel).unwrap_or_else(|_| KbDocDetailResponse {
                path: req_path.clone(),
                content: content.clone(),
                properties: Vec::new(),
                mtime: 0,
                etag: String::new(),
                links: Default::default(),
                findings: Vec::new(),
                attachments: Vec::new(),
            }),
        )
    })
    .await;
    match result {
        Ok(Ok(detail)) => {
            audit(&state, "knowledge.save", req.path.clone(), String::new());
            Json(detail).into_response()
        }
        Ok(Err(fail)) => fail.response(),
        Err(resp) => resp,
    }
}

pub async fn handle_delete_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DocPathQuery>,
) -> Response {
    let paths = state.paths.clone();
    let index = Arc::clone(&state.kb_index);
    let raw_path = q.path.clone();
    let result = run_blocking("knowledge_delete_failed", move || {
        let outcome = coffer_infra::kb_trash::delete_document(&paths, &raw_path);
        if outcome.is_ok() {
            sync_index(&index, &paths.knowledge_dir());
        }
        outcome
    })
    .await;
    match result {
        Ok(Ok(trash_id)) => {
            audit(
                &state,
                "knowledge.delete",
                q.path,
                format!("trash_id={trash_id}"),
            );
            Json(KbDeleteResponse { ok: true, trash_id }).into_response()
        }
        Ok(Err(err)) => op_error(err),
        Err(resp) => resp,
    }
}

pub async fn handle_new_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<KbNewDocRequest>,
) -> Response {
    let paths = state.paths.clone();
    let index = Arc::clone(&state.kb_index);
    let result = run_blocking("knowledge_new_failed", move || {
        let outcome = create_document(&paths, &req);
        if outcome.is_ok() {
            sync_index(&index, &paths.knowledge_dir());
        }
        outcome
    })
    .await;
    match result {
        Ok(Ok(rel)) => {
            audit(&state, "knowledge.new", rel.clone(), String::new());
            Json(serde_json::json!({ "ok": true, "path": rel })).into_response()
        }
        Ok(Err(err)) => op_error(err),
        Err(resp) => resp,
    }
}

pub async fn handle_new_collection(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<KbNewCollectionRequest>,
) -> Response {
    let paths = state.paths.clone();
    let allow_group_chat = req.allow_group_chat;
    let result = run_blocking("knowledge_collection_failed", move || {
        create_collection(&paths, &req)
    })
    .await;
    match result {
        Ok(Ok(name)) => {
            let detail = format!("allow_group_chat={allow_group_chat}");
            audit(&state, "knowledge.collection.new", name.clone(), detail);
            Json(serde_json::json!({ "ok": true, "name": name })).into_response()
        }
        Ok(Err(err)) => op_error(err),
        Err(resp) => resp,
    }
}

pub async fn handle_restore_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<KbRestoreRequest>,
) -> Response {
    let paths = state.paths.clone();
    let index = Arc::clone(&state.kb_index);
    let trash_id = req.trash_id.clone();
    let result = run_blocking("knowledge_restore_failed", move || {
        let outcome = coffer_infra::kb_trash::restore_document(&paths, &trash_id);
        if outcome.is_ok() {
            sync_index(&index, &paths.knowledge_dir());
        }
        outcome
    })
    .await;
    match result {
        Ok(Ok(path)) => {
            let detail = format!("trash_id={}", req.trash_id);
            audit(&state, "knowledge.restore", path.clone(), detail);
            Json(KbRestoreResponse { ok: true, path }).into_response()
        }
        Ok(Err(err)) => op_error(err),
        Err(resp) => resp,
    }
}

pub async fn handle_migrate_legacy(State(state): State<Arc<DaemonState>>) -> Response {
    let paths = state.paths.clone();
    let index = Arc::clone(&state.kb_index);
    let result = run_blocking("knowledge_migrate_failed", move || {
        let outcome = coffer_infra::kb_migrate::rewrite_legacy_verified_dir(&paths.knowledge_dir());
        if outcome.is_ok() {
            sync_index(&index, &paths.knowledge_dir());
        }
        outcome
    })
    .await;
    match result {
        Ok(Ok(changed)) => {
            let body =
                serde_json::json!({ "ok": true, "changed": changed, "today": today_epoch_days() });
            Json(body).into_response()
        }
        Ok(Err(err)) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_migrate_failed",
            err,
            "Check ~/.coffer/vault/knowledge permissions",
        ),
        Err(resp) => resp,
    }
}
