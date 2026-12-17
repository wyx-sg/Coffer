//! Vault Git remote configuration handlers (legacy channel config handlers were
//! replaced by the machine-local channel manager).

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::sqlite::AuditRecord;
use coffer_infra::vault_git;
use coffer_ipc::VaultSyncResponse;
use serde::{Deserialize, Serialize};

use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct VaultGitStatusResponse {
    pub initialized: bool,
    pub remote_url: String,
}

#[derive(Debug, Deserialize)]
pub struct SetVaultRemoteRequest {
    pub remote_url: String,
}

pub async fn handle_get_vault_git(State(state): State<Arc<DaemonState>>) -> Response {
    let vault_dir = state.paths.vault_dir();
    let initialized = vault_dir.join(".git").exists();
    let remote_url = vault_git::get_remote_url(&vault_dir).unwrap_or_default();
    Json(VaultGitStatusResponse {
        initialized,
        remote_url,
    })
    .into_response()
}

pub async fn handle_set_vault_remote(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SetVaultRemoteRequest>,
) -> Response {
    let vault_dir = state.paths.vault_dir();
    let url = req.remote_url.clone();
    match tokio::task::spawn_blocking(move || vault_git::set_remote_url(&vault_dir, &url)).await {
        Ok(Ok(outcome)) => Json(VaultGitStatusResponse {
            initialized: true,
            remote_url: if outcome.detail.starts_with("cleared") {
                String::new()
            } else {
                req.remote_url.trim().to_owned()
            },
        })
        .into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::BAD_REQUEST,
            "vault_remote_failed",
            err.to_string(),
            "Provide a valid Git remote URL (SSH or HTTPS)",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "vault_task_failed",
            err.to_string(),
            "Retry configuring vault remote",
        ),
    }
}

#[allow(dead_code)]
pub(crate) fn record_channel_audit(state: &DaemonState, action: &str, target: &str, outcome: &str) {
    let _ = state.db.record_audit(AuditRecord {
        actor: "cli".to_owned(),
        action: action.to_owned(),
        target: target.to_owned(),
        outcome: outcome.to_owned(),
        detail: String::new(),
    });
}

pub(crate) async fn handle_vault_push(State(state): State<Arc<DaemonState>>) -> Response {
    let vault_dir = state.paths.vault_dir();
    match tokio::task::spawn_blocking(move || vault_git::vault_push(&vault_dir)).await {
        Ok(Ok(outcome)) => Json(VaultSyncResponse {
            action: "push".to_owned(),
            changed: outcome.changed,
            detail: outcome.detail,
        })
        .into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::BAD_GATEWAY,
            "vault_push_failed",
            err.to_string(),
            "Verify your git remote and credentials under ~/.coffer/vault",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "vault_task_failed",
            err.to_string(),
            "Retry `coffer vault push`",
        ),
    }
}

pub(crate) async fn handle_vault_pull(State(state): State<Arc<DaemonState>>) -> Response {
    let vault_dir = state.paths.vault_dir();
    match tokio::task::spawn_blocking(move || vault_git::vault_pull(&vault_dir)).await {
        Ok(Ok(outcome)) => Json(VaultSyncResponse {
            action: "pull".to_owned(),
            changed: outcome.changed,
            detail: outcome.detail,
        })
        .into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::BAD_GATEWAY,
            "vault_pull_failed",
            err.to_string(),
            "Resolve git divergence inside ~/.coffer/vault and retry",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "vault_task_failed",
            err.to_string(),
            "Retry `coffer vault pull`",
        ),
    }
}
