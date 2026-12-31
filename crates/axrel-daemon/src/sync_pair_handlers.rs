//! Sync pairing, keyshare consumption and master-key rotation handlers.

use std::sync::Arc;

use crate::DaemonState;
use crate::proxy_runtime::refresh_proxy_config;
use crate::sync_handlers::{blocking, key_fingerprint, record_sync_audit, record_sync_round_db};
use axrel_domain::master_key_fingerprint;
use axrel_infra::master_key::store_master_key;
use axrel_infra::secret_store::SecretStore;
use axrel_infra::sync::state as sync_state;
use axrel_infra::sync::{
    SyncError, pair as sync_pair, rotate as sync_rotate, round, status as sync_status,
};
use axrel_ipc::{
    SyncPairApproveResponse, SyncPairConsumeResponse, SyncPairListResponse,
    SyncPairRequestResponse, SyncRotateKeyResponse, SyncRunRequest, SyncRunResponse,
    SyncStatusResponse,
};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

fn followup(
    paths: &axrel_infra::AxrelPaths,
    secrets: &Arc<SecretStore>,
    fp: &str,
    trigger: &str,
) -> Result<Option<SyncRunResponse>, SyncError> {
    let local = sync_state::load_state(paths);
    if local
        .remote
        .as_deref()
        .is_none_or(|remote| remote.trim().is_empty())
    {
        return Ok(None);
    }
    let request = SyncRunRequest {
        dry_run: false,
        actor: Some("ui".to_owned()),
        trigger: Some(trigger.to_owned()),
    };
    round::run_round(paths, secrets, fp, &request).map(Some)
}

fn status_for(paths: &axrel_infra::AxrelPaths, fp: &str) -> Result<SyncStatusResponse, SyncError> {
    sync_status::compute_status(paths, fp)
}

fn master_key_error(err: impl std::fmt::Display) -> SyncError {
    SyncError::new(
        "master_key_store_failed",
        err.to_string(),
        "Check Keychain access or ~/.axrel/local permissions",
    )
}

pub(crate) async fn handle_pair_request(State(state): State<Arc<DaemonState>>) -> Response {
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let result = blocking(&state, move |paths, secrets, fp| {
        let request = sync_pair::request(&paths, &fp)?;
        let run = followup(&paths, &secrets, &fp, "pair")?;
        let status = match &run {
            Some(response) => response.status.clone(),
            None => status_for(&paths, &fp)?,
        };
        Ok::<_, SyncError>((request, run, status))
    })
    .await;
    match result {
        Ok((request, run, status)) => {
            if let Some(response) = run.as_ref() {
                record_sync_round_db(&state, &response.round, &response.files).await;
            }
            record_sync_audit(
                &state,
                "pair.request",
                &request.request_id,
                "ok",
                String::new(),
            );
            Json(SyncPairRequestResponse {
                ok: true,
                request_id: request.request_id,
                machine_id: request.machine_id,
                codes: request.codes,
                status,
            })
            .into_response()
        }
        Err(response) => response,
    }
}

pub async fn handle_pair_list(State(state): State<Arc<DaemonState>>) -> Response {
    match blocking(&state, |paths, _secrets, _fp| {
        let (self_machine_id, requests) = sync_pair::list(&paths)?;
        Ok::<SyncPairListResponse, SyncError>(SyncPairListResponse {
            requests,
            self_machine_id,
        })
    })
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(response) => response,
    }
}

pub async fn handle_pair_approve(
    State(state): State<Arc<DaemonState>>,
    Path(id): Path<String>,
) -> Response {
    if let Err(resp) =
        crate::presence::presence_gate("Approve pairing and share the vault master key").await
    {
        return resp;
    }
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let id_for_audit = id.clone();
    let master_key = state.master_key_copy();
    let result = blocking(&state, move |paths, secrets, fp| {
        let approved = sync_pair::approve(&paths, &id, &master_key)?;
        let request_id = approved.request_id.clone();
        let mut run = followup(&paths, &secrets, &fp, "pair")?;
        if sync_pair::remove_local_request(&paths, &request_id)? {
            run = followup(&paths, &secrets, &fp, "pair")?;
        }
        let status = match &run {
            Some(response) => response.status.clone(),
            None => status_for(&paths, &fp)?,
        };
        Ok::<_, SyncError>((approved, run, status))
    })
    .await;
    match result {
        Ok((approved, run, status)) => {
            if let Some(response) = run.as_ref() {
                record_sync_round_db(&state, &response.round, &response.files).await;
            }
            record_sync_audit(
                &state,
                "pair.approve",
                &id_for_audit,
                "ok",
                format!("code={}", approved.code),
            );
            Json(SyncPairApproveResponse {
                ok: true,
                request_id: approved.request_id,
                code: approved.code,
                keyshare_path: approved.keyshare_path,
                status,
            })
            .into_response()
        }
        Err(response) => response,
    }
}

/// Consume a keyshare addressed to this Mac, reload the key and return the follow-up round.
pub(crate) async fn auto_consume_keyshare(
    state: &Arc<DaemonState>,
) -> Result<Option<SyncRunResponse>, Response> {
    consume_keyshare_inner(state, false, None, None).await
}

async fn consume_keyshare_inner(
    state: &Arc<DaemonState>,
    explicit_trust: bool,
    expected_code: Option<String>,
    from_machine: Option<String>,
) -> Result<Option<SyncRunResponse>, Response> {
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.write().await;
    let old_key = state.master_key_copy();
    let consumed = blocking(state, move |paths, _secrets, fp| {
        let fetched = if explicit_trust {
            sync_pair::consume_own_keyshare_explicit(
                &paths,
                &fp,
                expected_code.as_deref(),
                from_machine.as_deref(),
            )?
        } else {
            sync_pair::consume_own_keyshare(&paths, &fp)?
        };
        let Some((new_key, fingerprint)) = fetched else {
            return Ok::<_, SyncError>(None);
        };
        let old_fp = master_key_fingerprint(&*old_key);
        let marker = sync_rotate::RotationMarker {
            old_fingerprint: old_fp.clone(),
            new_fingerprint: fingerprint.clone(),
            started_at: crate::approvals::now_unix(),
            secrets: Vec::new(),
        };
        sync_rotate::write_rotation_marker(&paths, &marker, &old_key, &new_key)?;
        store_master_key(&paths, &new_key, Some(&old_key)).map_err(|err| {
            sync_rotate::clear_rotation_marker(&paths);
            master_key_error(err)
        })?;
        sync_pair::cleanup_own_files(&paths)?;
        sync_rotate::reseal_local_stores(&paths, &old_key, &new_key)?;
        axrel_infra::sync::trust::record_retired_fingerprint(&paths, &old_fp)?;
        sync_rotate::clear_rotation_marker(&paths);
        axrel_infra::master_key::delete_backup_master_key(&paths, &old_fp);
        Ok(Some((new_key, fingerprint)))
    })
    .await?;
    let Some((new_key, _fingerprint)) = consumed else {
        return Ok(None);
    };
    state.reload_master_key(&new_key).map_err(|err| {
        crate::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "master_key_reload_failed",
            err,
            "Restart Axrel to load the rotated vault key",
        )
    })?;
    refresh_proxy_config(state);
    let follow = blocking(state, move |paths, secrets, fp| {
        let mut run = followup(&paths, &secrets, &fp, "pair")?;
        if sync_pair::cleanup_own_files(&paths)? {
            run = followup(&paths, &secrets, &fp, "pair")?;
        }
        Ok::<_, SyncError>(run)
    })
    .await?;
    if let Some(response) = follow.as_ref() {
        record_sync_round_db(state, &response.round, &response.files).await;
        record_sync_audit(
            state,
            "pair.consume",
            "self",
            "ok",
            response.round.detail.clone(),
        );
    }
    Ok(follow)
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct PairConsumeRequest {
    #[serde(default)]
    pub expected_code: Option<String>,
    #[serde(default)]
    pub from_machine: Option<String>,
}

pub async fn handle_pair_consume(
    State(state): State<Arc<DaemonState>>,
    body: Option<Json<PairConsumeRequest>>,
) -> Response {
    let req = body.map(|Json(r)| r).unwrap_or_default();
    let reason = match (req.from_machine.as_deref(), req.expected_code.as_deref()) {
        (Some(m), Some(c)) if !m.trim().is_empty() && !c.trim().is_empty() => {
            format!("Trust Mac '{m}' (code {c}) and consume the vault pairing keyshare")
        }
        (None, Some(c)) if !c.trim().is_empty() => {
            format!("Trust the approving Mac (code {c}) and consume the vault pairing keyshare")
        }
        _ => "Trust the approving Mac and consume the vault pairing keyshare".to_owned(),
    };
    if let Err(resp) = crate::presence::presence_gate(&reason).await {
        return resp;
    }
    let lock = Arc::clone(&state.sync_lock);
    let _guard = lock.lock().await;
    let before_fp = key_fingerprint(&state);
    let consumed =
        match consume_keyshare_inner(&state, true, req.expected_code, req.from_machine).await {
            Ok(value) => value,
            Err(response) => return response,
        };
    let fp_after = key_fingerprint(&state);
    let status = match blocking(&state, move |paths, _secrets, _fp| {
        status_for(&paths, &fp_after)
    })
    .await
    {
        Ok(status) => status,
        Err(response) => return response,
    };
    let changed = before_fp != key_fingerprint(&state);
    Json(SyncPairConsumeResponse {
        ok: true,
        consumed: consumed.is_some() || changed,
        fingerprint: Some(key_fingerprint(&state)),
        status,
    })
    .into_response()
}

#[derive(Debug, Default, serde::Deserialize)]
pub struct RotateKeyRequest {
    #[serde(default)]
    pub allow_peer_re_pair: bool,
}

pub async fn handle_rotate_key(
    State(state): State<Arc<DaemonState>>,
    body: Option<Json<RotateKeyRequest>>,
) -> Response {
    if let Err(resp) = crate::presence::presence_gate("Rotate the vault master key").await {
        return resp;
    }
    let allow_peer_re_pair = body
        .map(|Json(req)| req.allow_peer_re_pair)
        .unwrap_or(false);
    let lock = Arc::clone(&state.sync_lock);
    let _sync_guard = lock.lock().await;
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.write().await;
    let old_key = state.master_key_copy();
    let previous = master_key_fingerprint(&*old_key);
    let previous_for_cleanup = previous.clone();
    let rotated = blocking(&state, move |paths, secrets, _fp| {
        if !allow_peer_re_pair {
            let missing = sync_pair::missing_pairing_pubkeys_for_trusted_peers(&paths);
            if !missing.is_empty() {
                return Err(SyncError::new(
                    "rotation_peers_missing_pubkey",
                    format!(
                        "trusted peer(s) lack a pairing_pubkey and would be locked out: {}",
                        missing.join(", ")
                    ),
                    "Re-pair those Macs first or pass allow_peer_re_pair=true to proceed",
                ));
            }
        }
        let new_key = sync_rotate::generate_key();
        let new_fp = master_key_fingerprint(&*new_key);
        let count = sync_rotate::reencrypt_secrets(&paths, &secrets, &old_key, &new_key)?;
        sync_rotate::update_vault_fingerprint_if_present(&paths, &new_fp)?;
        sync_rotate::update_self_machine_fingerprint(&paths, &new_fp)?;
        sync_rotate::reseal_local_stores(&paths, &old_key, &new_key)?;
        axrel_infra::sync::trust::record_retired_fingerprint(&paths, &previous_for_cleanup)?;
        sync_rotate::clear_rotation_marker(&paths);
        axrel_infra::master_key::delete_backup_master_key(&paths, &previous_for_cleanup);
        let cleared = sync_rotate::clear_key_shares(&paths);
        let resealed = sync_pair::reseal_keyshares_for_trusted_peers(&paths, &new_key)?;
        Ok::<_, SyncError>((new_key, new_fp, count, cleared, resealed))
    })
    .await;
    let (new_key, new_fp, count, cleared, resealed) = match rotated {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Err(err) = state.reload_master_key(&new_key) {
        return crate::api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "master_key_reload_failed",
            err,
            "Restart Axrel to load the rotated vault key",
        );
    }
    refresh_proxy_config(&state);
    drop(_rot_guard);
    let follow = match blocking(&state, move |paths, secrets, fp| {
        followup(&paths, &secrets, &fp, "rotate")
    })
    .await
    {
        Ok(value) => value,
        Err(response) => return response,
    };
    if let Some(response) = follow.as_ref() {
        record_sync_round_db(&state, &response.round, &response.files).await;
    }
    record_sync_audit(
        &state,
        "rotate_key",
        &new_fp,
        "ok",
        format!(
            "secrets={count} keyshares_cleared={cleared} keyshares_resealed={resealed} previous={previous}"
        ),
    );
    let fp = key_fingerprint(&state);
    let status = match blocking(&state, move |paths, _secrets, _fp| status_for(&paths, &fp)).await {
        Ok(status) => status,
        Err(response) => return response,
    };
    Json(SyncRotateKeyResponse {
        ok: true,
        fingerprint: new_fp,
        previous_fingerprint: previous,
        secrets_reencrypted: count,
        status,
    })
    .into_response()
}
