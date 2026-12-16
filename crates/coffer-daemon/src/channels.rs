//! Daemon HTTP handlers for Channels (`vault/channels.toml`) and Vault Git remote configuration.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::channels::{
    ChannelsConfigFile, ExternalBridgeConfig, TelegramChannelConfig, load_channels_config,
    save_channels_config,
};
use coffer_infra::sqlite::AuditRecord;
use coffer_infra::vault_git;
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

pub async fn handle_get_channels(State(state): State<Arc<DaemonState>>) -> Response {
    match load_channels_config(&state.paths.vault_dir()) {
        Ok(cfg) => Json(cfg).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "channels_load_failed",
            err.to_string(),
            "Check ~/.coffer/vault/channels.toml",
        ),
    }
}

pub async fn handle_save_telegram(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<TelegramChannelConfig>,
) -> Response {
    let vault_dir = state.paths.vault_dir();
    let mut cfg: ChannelsConfigFile = load_channels_config(&vault_dir).unwrap_or_default();
    cfg.telegram = req;
    if let Err(err) = save_channels_config(&vault_dir, &cfg) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "channels_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "ui".to_owned(),
        action: "channel.telegram_update".to_owned(),
        target: "telegram".to_owned(),
        outcome: if cfg.telegram.enabled {
            "enabled".to_owned()
        } else {
            "disabled".to_owned()
        },
        detail: cfg.telegram.bot_token_secret.clone(),
    });
    Json(cfg).into_response()
}

pub async fn handle_upsert_bridge(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ExternalBridgeConfig>,
) -> Response {
    let name = req.name.trim().to_owned();
    if name.is_empty() || req.command.trim().is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_bridge",
            "Bridge name and command are required".to_owned(),
            "Provide a bridge name and executable path",
        );
    }
    let vault_dir = state.paths.vault_dir();
    let mut cfg = load_channels_config(&vault_dir).unwrap_or_default();
    let entry = ExternalBridgeConfig {
        name: name.clone(),
        enabled: req.enabled,
        command: req.command.trim().to_owned(),
        args: req.args,
    };
    if let Some(existing) = cfg.bridge.iter_mut().find(|b| b.name == name) {
        *existing = entry;
    } else {
        cfg.bridge.push(entry);
    }
    if let Err(err) = save_channels_config(&vault_dir, &cfg) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "channels_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    Json(cfg).into_response()
}

pub async fn handle_delete_bridge(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let vault_dir = state.paths.vault_dir();
    let mut cfg = load_channels_config(&vault_dir).unwrap_or_default();
    cfg.bridge.retain(|b| b.name != name);
    if let Err(err) = save_channels_config(&vault_dir, &cfg) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "channels_save_failed",
            err.to_string(),
            "Check vault permissions",
        );
    }
    Json(cfg).into_response()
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
