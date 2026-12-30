//! Sync HTTP handlers: status, run, holds, conflicts, excluded, scan and doctor checks.

use std::sync::Arc;

use axrel_infra::secret_store::SecretStore;
use axrel_infra::sqlite::AuditRecord;
use axrel_infra::sqlite_sync_rounds::{SyncRoundFileRecord, SyncRoundRecord};
use axrel_infra::sync::{
    SyncError, holds as sync_holds, records as sync_records, remote as sync_remote, round,
    scan as sync_scan, status as sync_status,
};
use axrel_ipc::{
    SyncExcludedResponse, SyncHoldActionResponse, SyncHoldsResponse, SyncLastRound,
    SyncMoveSecretRequest, SyncOkResponse, SyncPauseRequest, SyncRoundFile, SyncRunRequest,
    SyncRunResponse, SyncScanRequest, SyncScanResponse, SyncStatusResponse,
};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::{DaemonState, api_error};

pub(crate) fn key_fingerprint(state: &DaemonState) -> String {
    axrel_domain::master_key_fingerprint(state.master_key_copy().as_slice())
}

pub(crate) fn sync_error_response(err: SyncError) -> Response {
    let status = match err.code {
        "conflict_not_found"
        | "conflict_undo_unavailable"
        | "hold_not_found"
        | "machine_not_found"
        | "commit_not_found"
        | "pair_request_not_found" => StatusCode::NOT_FOUND,
        "sync_head_changed" | "remote_not_empty" | "remote_moved" | "vault_id_mismatch"
        | "unverified_changes" => StatusCode::CONFLICT,
        "sync_auth_failed" => StatusCode::UNAUTHORIZED,
        "sync_remote_unreachable" | "sync_offline" => StatusCode::BAD_GATEWAY,
        "sync_not_configured" | "join_plan_expired" | "join_plan_mismatch" => {
            StatusCode::PRECONDITION_FAILED
        }
        "sync_git_failed"
        | "sync_apply_failed"
        | "sync_merge_failed"
        | "sync_io_failed"
        | "sync_state_failed"
        | "sync_vault_meta_failed"
        | "sync_machine_failed"
        | "sync_hold_failed"
        | "sync_scan_failed"
        | "sync_check_failed"
        | "sync_history_failed" => StatusCode::INTERNAL_SERVER_ERROR,
        _ => StatusCode::BAD_REQUEST,
    };
    api_error(status, err.code, err.message, &err.next_action)
}

pub(crate) async fn blocking<T, F>(state: &DaemonState, f: F) -> Result<T, Response>
where
    T: Send + 'static,
    F: FnOnce(axrel_infra::AxrelPaths, Arc<SecretStore>, String) -> Result<T, SyncError>
        + Send
        + 'static,
{
    let paths = state.paths.clone();
    let secrets = Arc::clone(&state.secrets);
    let fp = key_fingerprint(state);
    match tokio::task::spawn_blocking(move || f(paths, secrets, fp)).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(err)) => Err(sync_error_response(err)),
        Err(err) => Err(api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "sync_task_failed",
            err.to_string(),
            "Retry sync",
        )),
    }
}

pub(crate) fn record_sync_audit(
    state: &DaemonState,
    action: &str,
    target: &str,
    outcome: &str,
    detail: String,
) {
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: format!("sync.{action}"),
        target: target.to_owned(),
        outcome: outcome.to_owned(),
        detail,
    });
}

pub(crate) async fn record_sync_round_db(
    state: &DaemonState,
    round: &SyncLastRound,
    files: &[SyncRoundFile],
) {
    let record = SyncRoundRecord {
        id: round.id.clone(),
        started_at: round.started_at,
        ended_at: round.ended_at,
        trigger: round.trigger.clone(),
        actor: round.actor.clone(),
        status: round.status.clone(),
        local_before: round.local_before.clone(),
        remote_before: round.remote_before.clone().unwrap_or_default(),
        result_commit: round.result_commit.clone().unwrap_or_default(),
        pushed: round.pushed,
        files_in: i64::try_from(round.files_in).unwrap_or(i64::MAX),
        files_out: i64::try_from(round.files_out).unwrap_or(i64::MAX),
        conflicts_new: i64::try_from(round.conflicts_new).unwrap_or(i64::MAX),
        holds: i64::try_from(round.holds_created).unwrap_or(i64::MAX),
        error_code: round.error_code.clone().unwrap_or_default(),
        detail: round.detail.clone(),
        files: files
            .iter()
            .map(|file| SyncRoundFileRecord {
                path: file.path.clone(),
                direction: file.direction.clone(),
                change: file.change.clone(),
            })
            .collect(),
    };
    let _ = state.db.record_sync_round(record).await;
}

pub async fn handle_status(State(state): State<Arc<DaemonState>>) -> Response {
    match blocking(&state, |paths, _secrets, fp| {
        sync_status::compute_status(&paths, &fp)
    })
    .await
    {
        Ok(status) => Json::<SyncStatusResponse>(status).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_run(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncRunRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let dry_run = req.dry_run;
    let result = blocking(&state, move |paths, secrets, fp| {
        round::run_round(&paths, &secrets, &fp, &req)
    })
    .await;
    match result {
        Ok(mut response) => {
            let target = response.round.id.clone();
            record_sync_audit(
                &state,
                "run",
                &target,
                &response.round.status,
                response.round.detail.clone(),
            );
            record_sync_round_db(&state, &response.round, &response.files).await;
            if !dry_run && response.round.files_in > 0 {
                crate::proxy_runtime::refresh_proxy_config(&state);
                state.mcp_cache.invalidate_all();
            }
            if !dry_run && response.round.status != "error" {
                match crate::sync_pair_handlers::auto_consume_keyshare(&state).await {
                    Ok(Some(followup)) => response.status = followup.status,
                    Ok(None) => {}
                    Err(_) => {}
                }
            }
            Json::<SyncRunResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_pause(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncPauseRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    match blocking(&state, move |paths, _secrets, fp| {
        sync_remote::pause(&paths, &req, &fp)
    })
    .await
    {
        Ok(response) => {
            record_sync_audit(&state, "pause", "auto", "ok", String::new());
            Json::<SyncOkResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_resume(State(state): State<Arc<DaemonState>>) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    match blocking(&state, |paths, _secrets, fp| {
        sync_remote::resume(&paths, &fp)
    })
    .await
    {
        Ok(response) => {
            record_sync_audit(&state, "resume", "auto", "ok", String::new());
            Json::<SyncOkResponse>(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_holds(State(state): State<Arc<DaemonState>>) -> Response {
    let paths = state.paths.clone();
    let holds = tokio::task::spawn_blocking(move || sync_records::list_holds(&paths))
        .await
        .unwrap_or_default();
    Json(SyncHoldsResponse { holds }).into_response()
}

pub async fn handle_hold_action(
    State(state): State<Arc<DaemonState>>,
    Path((id, action)): Path<(String, String)>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let action_for_audit = action.clone();
    let result = blocking(&state, move |paths, secrets, fp| {
        let mut response = sync_holds::action(&paths, &id, &action, &fp)?;
        let local_state = axrel_infra::sync::state::load_state(&paths);
        if local_state
            .remote
            .as_deref()
            .is_some_and(|r| !r.trim().is_empty())
        {
            let req = SyncRunRequest {
                dry_run: false,
                actor: Some("ui".to_owned()),
                trigger: Some("hold".to_owned()),
            };
            if let Ok(run) = round::run_round(&paths, &secrets, &fp, &req) {
                response.status = run.status;
            }
        }
        Ok::<SyncHoldActionResponse, SyncError>(response)
    })
    .await;
    match result {
        Ok(response) => {
            record_sync_audit(
                &state,
                "hold",
                &response.hold_id,
                "ok",
                format!("action={action_for_audit}"),
            );
            Json(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_move_secret(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
    Json(req): Json<SyncMoveSecretRequest>,
) -> Response {
    if crate::sync_doctor::vault_key_differs(&state) {
        return api_error(
            StatusCode::CONFLICT,
            "key_differs",
            "Local master key differs from this vault's key; import the matching key before moving a secret"
                .to_owned(),
            "Import the matching key backup (.cfk), then retry Move to secret",
        );
    }
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let name_for_audit = req.name.clone();
    let result = blocking(&state, move |paths, secrets, fp| {
        let mut status = sync_holds::move_to_secret(&paths, &secrets, &id, &req.name, &fp)?;
        let local_state = axrel_infra::sync::state::load_state(&paths);
        if local_state
            .remote
            .as_deref()
            .is_some_and(|r| !r.trim().is_empty())
        {
            let run_req = SyncRunRequest {
                dry_run: false,
                actor: Some("ui".to_owned()),
                trigger: Some("hold".to_owned()),
            };
            if let Ok(run) = round::run_round(&paths, &secrets, &fp, &run_req) {
                status = run.status;
            }
        }
        Ok::<SyncHoldActionResponse, SyncError>(SyncHoldActionResponse {
            ok: true,
            hold_id: id.clone(),
            action: "move_to_secret".to_owned(),
            status,
        })
    })
    .await;
    match result {
        Ok(response) => {
            record_sync_audit(
                &state,
                "move_secret",
                &response.hold_id,
                "ok",
                format!("secret={}", name_for_audit),
            );
            Json(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_excluded(State(state): State<Arc<DaemonState>>) -> Response {
    match blocking(&state, |paths, _secrets, _fp| {
        let vault = paths.vault_dir();
        let config = axrel_infra::sync::state::read_sync_config(&vault);
        let limit = config.max_file_size_bytes();
        let files = sync_scan::list_large_files(&vault, limit, &config.allow_large)?;
        Ok::<SyncExcludedResponse, SyncError>(SyncExcludedResponse {
            files,
            limit_bytes: limit,
        })
    })
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_scan(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncScanRequest>,
) -> Response {
    match blocking(&state, move |paths, secrets, _fp| {
        let (worktree_findings, mut scanned) = sync_scan::scan_working_tree(&paths, &secrets)?;
        let mut mapped: Vec<axrel_ipc::SyncScanFinding> = worktree_findings
            .into_iter()
            .map(|finding| axrel_ipc::SyncScanFinding {
                path: finding.path,
                line: Some(finding.line),
                kind: finding.kind,
                source: "worktree".to_owned(),
            })
            .collect();
        if req.history {
            let (history_findings, history_files) = sync_scan::scan_history(&paths, &secrets)?;
            scanned += history_files;
            mapped.extend(
                history_findings
                    .into_iter()
                    .map(|finding| axrel_ipc::SyncScanFinding {
                        path: finding.path,
                        line: Some(finding.line),
                        kind: finding.kind,
                        source: "history".to_owned(),
                    }),
            );
        }
        Ok::<SyncScanResponse, SyncError>(SyncScanResponse {
            findings: mapped,
            scanned_files: scanned,
            history: req.history,
        })
    })
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(response) => response,
    }
}
