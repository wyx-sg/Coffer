//! Sync conflict HTTP handlers: list, detail, resolve and export.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Response};
use coffer_infra::sync::{SyncError, conflicts as sync_conflicts};
use coffer_ipc::{
    SyncConflictDetailResponse, SyncConflictExportResponse, SyncConflictListResponse,
    SyncResolveRequest, SyncResolveResponse,
};

use crate::DaemonState;
use crate::sync_handlers::{blocking, record_sync_audit};

pub async fn handle_conflicts(State(state): State<Arc<DaemonState>>) -> Response {
    match blocking(&state, |paths, _secrets, _fp| {
        Ok::<SyncConflictListResponse, SyncError>(sync_conflicts::list(&paths))
    })
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_conflict_detail(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
) -> Response {
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_conflicts::detail(&paths, &id)
    })
    .await
    {
        Ok(response) => Json::<SyncConflictDetailResponse>(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_conflict_resolve(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Json(req): Json<SyncResolveRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let id_for_audit = id.clone();
    let choice = req.choice.clone();
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_conflicts::resolve(&paths, &id, &req)
    })
    .await
    {
        Ok(response) => {
            record_sync_audit(
                &state,
                "conflict.resolve",
                &id_for_audit,
                "ok",
                format!("choice={choice}"),
            );
            Json::<SyncResolveResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_conflict_undo(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let id_for_audit = id.clone();
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_conflicts::undo(&paths, &id)
    })
    .await
    {
        Ok(response) => {
            record_sync_audit(&state, "conflict.undo", &id_for_audit, "ok", String::new());
            Json::<SyncResolveResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_conflict_export(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
) -> Response {
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_conflicts::export_other(&paths, &id)
    })
    .await
    {
        Ok(response) => Json::<SyncConflictExportResponse>(response).into_response(),
        Err(response) => response,
    }
}
