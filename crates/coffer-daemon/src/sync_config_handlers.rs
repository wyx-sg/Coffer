//! Not-synced large-file actions: allow in `sync.toml` or keep on this Mac only.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use coffer_infra::sync::{SyncError, config as sync_config, round, state as sync_state};
use coffer_ipc::{
    SyncExcludedActionRequest, SyncExcludedActionResponse, SyncRunRequest, SyncRunResponse,
};

use crate::DaemonState;
use crate::sync_handlers::{blocking, record_sync_audit, record_sync_round_db};

fn followup_if_configured(
    paths: &coffer_infra::CofferPaths,
    secrets: &Arc<coffer_infra::secret_store::SecretStore>,
    fp: &str,
) -> Result<Option<SyncRunResponse>, SyncError> {
    let local_state = sync_state::load_state(paths);
    if local_state
        .remote
        .as_deref()
        .is_none_or(|remote| remote.trim().is_empty())
    {
        return Ok(None);
    }
    let req = SyncRunRequest {
        dry_run: false,
        actor: Some("ui".to_owned()),
        trigger: Some("excluded".to_owned()),
    };
    round::run_round(paths, secrets, fp, &req).map(Some)
}

pub async fn handle_allow_large(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncExcludedActionRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let path_for_audit = req.path.clone();
    let result = blocking(&state, move |paths, secrets, fp| {
        let rel = sync_config::allow_large(&paths.vault_dir(), &req.path)?;
        let mut response = SyncExcludedActionResponse {
            ok: true,
            path: rel,
            action: "allow_large".to_owned(),
            status: coffer_infra::sync::status::compute_status(&paths, &fp)?,
        };
        let followup = followup_if_configured(&paths, &secrets, &fp)?;
        if let Some(run) = &followup {
            response.status = run.status.clone();
        }
        Ok::<(SyncExcludedActionResponse, Option<SyncRunResponse>), SyncError>((response, followup))
    })
    .await;
    match result {
        Ok((response, followup)) => {
            if let Some(run) = followup.as_ref() {
                record_sync_round_db(&state, &run.round, &run.files).await;
            }
            record_sync_audit(
                &state,
                "excluded.allow_large",
                &path_for_audit,
                "ok",
                String::new(),
            );
            Json(response).into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_keep_local(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SyncExcludedActionRequest>,
) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let path_for_audit = req.path.clone();
    let result = blocking(&state, move |paths, _secrets, fp| {
        let rel = sync_config::keep_local_only(&paths.vault_dir(), &req.path)?;
        let response = SyncExcludedActionResponse {
            ok: true,
            path: rel,
            action: "keep_local".to_owned(),
            status: coffer_infra::sync::status::compute_status(&paths, &fp)?,
        };
        Ok::<(SyncExcludedActionResponse, Option<SyncRunResponse>), SyncError>((response, None))
    })
    .await;
    match result {
        Ok((response, _)) => {
            record_sync_audit(
                &state,
                "excluded.keep_local",
                &path_for_audit,
                "ok",
                String::new(),
            );
            Json(response).into_response()
        }
        Err(response) => response,
    }
}
