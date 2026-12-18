//! Daemon HTTP handlers for knowledge document listing, detail, create, trash and restore.

use std::fs;
use std::path::{Component, Path as StdPath, PathBuf};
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
    match tokio::task::spawn_blocking(move || {
        list_docs(&index, &paths, collection.as_deref(), kind.as_deref())
    })
    .await
    {
        Ok(Ok(response)) => Json::<KbDocsResponse>(response).into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_list_failed",
            err,
            "Check ~/.coffer/vault/knowledge and local/kb-index.db permissions",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_list_failed",
            err.to_string(),
            "Retry listing knowledge documents",
        ),
    }
}

pub async fn handle_get_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DocPathQuery>,
) -> Response {
    let Some((rel, _)) = safe_knowledge_path(&state.paths.knowledge_dir(), &q.path) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_knowledge_path",
            "Invalid markdown path".to_owned(),
            "Use a relative `.md` path like `runbooks/deploy.md`",
        );
    };
    match doc_detail(&state.kb_index, &state.paths, &rel) {
        Ok(response) => Json::<KbDocDetailResponse>(response).into_response(),
        Err(err) if err.starts_with("knowledge_not_found") => api_error(
            StatusCode::NOT_FOUND,
            "knowledge_not_found",
            format!("Markdown file not found: {rel}"),
            "Refresh the knowledge list",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_detail_failed",
            err,
            "Check ~/.coffer/vault/knowledge permissions",
        ),
    }
}

pub async fn handle_save_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SaveKnowledgeRequest>,
) -> Response {
    let Some((rel, full)) = safe_knowledge_path(&state.paths.knowledge_dir(), &req.path) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_knowledge_path",
            "Path must be a safe relative Markdown filename".to_owned(),
            "Use a filename like `architecture.md`",
        );
    };
    if !req.if_absent && req.expected_mtime.is_none() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "conflict_guard_required",
            "Writing an existing document requires `if_absent` or `expected_mtime`".to_owned(),
            "Create new documents with POST /v1/knowledge/new or pass expected_mtime",
        );
    }
    let existing_mtime = fs::metadata(&full)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    if let Some(current) = existing_mtime {
        if req.if_absent {
            return api_error(
                StatusCode::CONFLICT,
                "knowledge_exists",
                format!("{rel} already exists"),
                "Open the existing document instead",
            );
        }
        if req
            .expected_mtime
            .is_some_and(|expected| expected != current)
        {
            return api_error(
                StatusCode::CONFLICT,
                "knowledge_conflict",
                format!("{rel} changed on disk"),
                "Reload the document and re-apply your edit",
            );
        }
    } else if !req.if_absent {
        return api_error(
            StatusCode::CONFLICT,
            "knowledge_conflict",
            format!("{rel} no longer exists"),
            "Refresh the knowledge list",
        );
    }
    if let Some(parent) = full.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "io_error",
                err.to_string(),
                "Check vault/knowledge permissions",
            );
        }
    }
    if let Err(err) = fs::write(&full, &req.content) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "io_error",
            err.to_string(),
            "Check vault/knowledge permissions",
        );
    }
    let _ = state.kb_index.sync(&state.paths.knowledge_dir());
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "knowledge.save".to_owned(),
        target: rel,
        outcome: "ok".to_owned(),
        detail: String::new(),
    });
    match doc_detail(
        &state.kb_index,
        &state.paths,
        &safe_knowledge_path(&state.paths.knowledge_dir(), &req.path)
            .map(|(rel, _)| rel)
            .unwrap_or_default(),
    ) {
        Ok(detail) => Json(detail).into_response(),
        Err(_) => Json(KbDocDetailResponse {
            path: req.path.clone(),
            content: req.content.clone(),
            properties: Vec::new(),
            mtime: 0,
            etag: String::new(),
            links: Default::default(),
            findings: Vec::new(),
            attachments: Vec::new(),
        })
        .into_response(),
    }
}

pub async fn handle_delete_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DocPathQuery>,
) -> Response {
    match coffer_infra::kb_trash::delete_document(&state.paths, &q.path) {
        Ok(trash_id) => {
            let _ = state.kb_index.sync(&state.paths.knowledge_dir());
            let _ = state.db.record_audit(AuditRecord {
                actor: "ui".to_owned(),
                action: "knowledge.delete".to_owned(),
                target: q.path,
                outcome: "ok".to_owned(),
                detail: format!("trash_id={trash_id}"),
            });
            Json(KbDeleteResponse { ok: true, trash_id }).into_response()
        }
        Err(err) => op_error(err),
    }
}

pub async fn handle_new_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<KbNewDocRequest>,
) -> Response {
    match create_document(&state.paths, &req) {
        Ok(rel) => {
            let _ = state.kb_index.sync(&state.paths.knowledge_dir());
            let _ = state.db.record_audit(AuditRecord {
                actor: "ui".to_owned(),
                action: "knowledge.new".to_owned(),
                target: rel.clone(),
                outcome: "ok".to_owned(),
                detail: String::new(),
            });
            Json(serde_json::json!({ "ok": true, "path": rel })).into_response()
        }
        Err(err) => op_error(err),
    }
}

pub async fn handle_new_collection(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<KbNewCollectionRequest>,
) -> Response {
    match create_collection(&state.paths, &req) {
        Ok(name) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "ui".to_owned(),
                action: "knowledge.collection.new".to_owned(),
                target: name.clone(),
                outcome: "ok".to_owned(),
                detail: format!("allow_group_chat={}", req.allow_group_chat),
            });
            Json(serde_json::json!({ "ok": true, "name": name })).into_response()
        }
        Err(err) => op_error(err),
    }
}

pub async fn handle_restore_knowledge_doc(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<KbRestoreRequest>,
) -> Response {
    match coffer_infra::kb_trash::restore_document(&state.paths, &req.trash_id) {
        Ok(path) => {
            let _ = state.kb_index.sync(&state.paths.knowledge_dir());
            let _ = state.db.record_audit(AuditRecord {
                actor: "ui".to_owned(),
                action: "knowledge.restore".to_owned(),
                target: path.clone(),
                outcome: "ok".to_owned(),
                detail: format!("trash_id={}", req.trash_id),
            });
            Json(KbRestoreResponse { ok: true, path }).into_response()
        }
        Err(err) => op_error(err),
    }
}

pub async fn handle_migrate_legacy(State(state): State<Arc<DaemonState>>) -> Response {
    match coffer_infra::kb_migrate::rewrite_legacy_verified_dir(&state.paths.knowledge_dir()) {
        Ok(changed) => {
            let _ = state.kb_index.sync(&state.paths.knowledge_dir());
            Json(serde_json::json!({ "ok": true, "changed": changed, "today": today_epoch_days() }))
                .into_response()
        }
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "knowledge_migrate_failed",
            err,
            "Check ~/.coffer/vault/knowledge permissions",
        ),
    }
}

fn safe_knowledge_path(root: &StdPath, raw: &str) -> Option<(String, PathBuf)> {
    let mut trimmed = raw.trim().trim_start_matches('/').to_owned();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.ends_with(".md") {
        trimmed.push_str(".md");
    }
    let rel_path = StdPath::new(&trimmed);
    let mut normalized = PathBuf::new();
    for comp in rel_path.components() {
        match comp {
            Component::Normal(part) => normalized.push(part),
            _ => return None,
        }
    }
    if normalized.as_os_str().is_empty() {
        return None;
    }
    let rel_str = normalized.to_string_lossy().into_owned();
    Some((rel_str, root.join(normalized)))
}
