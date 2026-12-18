//! Sync remote setup, join, machines, history, diff and restore handlers.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Response};
use coffer_domain::sync_layout::display_remote_url;
use coffer_infra::sync::{
    history as sync_history, join as sync_join, machines as sync_machines, remote as sync_remote,
    restore as sync_restore,
};
use coffer_ipc::{
    SyncDiffResponse, SyncExpectedHeadRequest, SyncHistoryDetailResponse, SyncHistoryResponse,
    SyncJoinPreviewRequest, SyncJoinPreviewResponse, SyncJoinRequest, SyncJoinResponse,
    SyncMachineRenameRequest, SyncMachinesResponse, SyncOkResponse, SyncRemoteCheckRequest,
    SyncRemoteCheckResponse, SyncRestoreRequest, SyncRestoreResponse, SyncSetRemoteRequest,
    SyncSetRemoteResponse,
};
use serde::Deserialize;

use crate::DaemonState;
use crate::sync_handlers::{blocking, record_sync_audit, record_sync_round_db};

#[derive(Debug, Deserialize)]
pub struct HistoryQuery {
    pub path: Option<String>,
    pub limit: Option<usize>,
    pub before: Option<i64>,
}

#[derive(Debug, Deserialize)]
pub struct DiffQuery {
    pub sha: String,
    pub path: String,
}

pub async fn handle_remote_check(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncRemoteCheckRequest>,
) -> Response {
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_remote::check_remote(&paths, &req.url)
    })
    .await
    {
        Ok(response) => Json::<SyncRemoteCheckResponse>(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_set_remote(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncSetRemoteRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let target = display_remote_url(&req.url);
    let result = blocking(&state, move |paths, secrets, fp| {
        sync_remote::set_remote(&paths, &secrets, &fp, &req.url, "ui")
    })
    .await;
    match result {
        Ok(response) => {
            record_sync_audit(
                &state,
                "remote.set",
                &target,
                if response.ok { "ok" } else { "error" },
                response
                    .round
                    .as_ref()
                    .map(|r| r.detail.clone())
                    .unwrap_or_default(),
            );
            Json::<SyncSetRemoteResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_stop_remote(State(state): State<Arc<DaemonState>>) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    match blocking(&state, |paths, _secrets, fp| {
        sync_remote::stop_remote(&paths, &fp)
    })
    .await
    {
        Ok(response) => {
            record_sync_audit(&state, "remote.stop", "origin", "ok", String::new());
            Json::<SyncOkResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_machines(State(state): State<Arc<DaemonState>>) -> Response {
    match blocking(&state, |paths, _secrets, fp| {
        Ok::<SyncMachinesResponse, coffer_infra::sync::SyncError>(sync_machines::list(&paths, &fp))
    })
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_rename_self(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncMachineRenameRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    match blocking(&state, move |paths, _secrets, fp| {
        sync_machines::rename_self(&paths, &fp, &req)
    })
    .await
    {
        Ok(response) => {
            record_sync_audit(&state, "machine.rename", "self", "ok", String::new());
            Json::<SyncMachinesResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_forget_machine(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Json(req): Json<SyncExpectedHeadRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let id_for_audit = id.clone();
    match blocking(&state, move |paths, _secrets, fp| {
        sync_machines::forget(&paths, &fp, &id, req.expected_head.as_deref())
    })
    .await
    {
        Ok(response) => {
            record_sync_audit(&state, "machine.forget", &id_for_audit, "ok", String::new());
            Json::<SyncMachinesResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_history(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<HistoryQuery>,
) -> Response {
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_history::list(&paths, q.path.as_deref(), q.limit.unwrap_or(30), q.before)
    })
    .await
    {
        Ok(response) => Json::<SyncHistoryResponse>(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_history_detail(
    State(state): State<Arc<DaemonState>>,
    Path(sha): Path<String>,
) -> Response {
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_history::detail(&paths, &sha)
    })
    .await
    {
        Ok(response) => Json::<SyncHistoryDetailResponse>(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_diff(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<DiffQuery>,
) -> Response {
    match blocking(&state, move |paths, _secrets, _fp| {
        sync_history::diff(&paths, &q.sha, &q.path)
    })
    .await
    {
        Ok(response) => Json::<SyncDiffResponse>(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_restore(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncRestoreRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let dry_run = req.dry_run;
    let sha = req.sha.clone();
    let result = blocking(&state, move |paths, secrets, fp| {
        sync_restore::restore(&paths, &secrets, &fp, &req, "ui")
    })
    .await;
    match result {
        Ok(response) => {
            if !dry_run {
                record_sync_audit(&state, "restore", &sha, "ok", format!("sha={sha}"));
            }
            Json::<SyncRestoreResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_join_preview(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncJoinPreviewRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    match blocking(&state, move |paths, _secrets, fp| {
        sync_join::preview(&paths, &fp, &req)
    })
    .await
    {
        Ok(response) => Json::<SyncJoinPreviewResponse>(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_join(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncJoinRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let target = display_remote_url(&req.url);
    let result = blocking(&state, move |paths, secrets, fp| {
        sync_join::join(&paths, &secrets, &fp, &req, "ui")
    })
    .await;
    match result {
        Ok(response) => {
            record_sync_audit(&state, "join", &target, "ok", response.backup_path.clone());
            if let Some(round) = response.status.last_round.as_ref() {
                record_sync_round_db(&state, round, &[]).await;
            }
            Json::<SyncJoinResponse>(response).into_response()
        }
        Err(response) => response,
    }
}
