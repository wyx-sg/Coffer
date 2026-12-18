//! Channel full-config read/write with optimistic concurrency revisions.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_infra::channel_store;
use coffer_infra::sqlite::AuditRecord;
use coffer_ipc::channel::ChannelConfig;
use serde::{Deserialize, Serialize};

use crate::{DaemonState, api_error};

#[derive(Debug, Serialize)]
pub struct ChannelConfigResponse {
    pub config: ChannelConfig,
    pub revision: String,
}

#[derive(Debug, Deserialize)]
pub struct ChannelConfigUpdate {
    pub config: ChannelConfig,
    #[serde(default)]
    pub revision: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ChannelConfigUpdateResponse {
    pub config: ChannelConfig,
    pub revision: String,
    pub summary: coffer_ipc::channel::ChannelSummary,
}

pub async fn handle_get_channel_config(
    State(state): State<Arc<DaemonState>>,
    Path(target): Path<String>,
) -> Response {
    let local = state.paths.local_dir();
    let channels = match channel_store::load_channels(&local) {
        Ok(channels) => channels,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "channel_config_load_failed",
                err.to_string(),
                "Fix local/channels.toml",
            );
        }
    };
    let Some(config) = channels
        .into_iter()
        .find(|config| config.uid == target || config.name == target)
    else {
        return api_error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            format!("channel not found: {target}"),
            "Refresh the channel list",
        );
    };
    Json(ChannelConfigResponse {
        config,
        revision: channel_store::channels_revision(&local),
    })
    .into_response()
}

pub async fn handle_update_channel_config(
    State(state): State<Arc<DaemonState>>,
    Path(target): Path<String>,
    Json(req): Json<ChannelConfigUpdate>,
) -> Response {
    let local = state.paths.local_dir();
    let current_revision = channel_store::channels_revision(&local);
    if let Some(revision) = req.revision.as_deref()
        && revision != current_revision
    {
        return api_error(
            StatusCode::CONFLICT,
            "config_file_stale",
            format!("channels.toml changed concurrently (current revision {current_revision})"),
            "Reload the channel configuration and re-apply your changes",
        );
    }
    let mut config = req.config;
    let channels = match channel_store::load_channels(&local) {
        Ok(channels) => channels,
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "channel_config_load_failed",
                err.to_string(),
                "Fix local/channels.toml",
            );
        }
    };
    let Some(existing) = channels
        .into_iter()
        .find(|item| item.uid == target || item.name == target)
    else {
        return api_error(
            StatusCode::NOT_FOUND,
            "channel_not_found",
            format!("channel not found: {target}"),
            "Refresh the channel list",
        );
    };
    config.uid = existing.uid;
    match state.channels.upsert_channel(config.clone()).await {
        Ok(summary) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "ui".to_owned(),
                action: "channel.config_update".to_owned(),
                target: config.uid.clone(),
                outcome: "ok".to_owned(),
                detail: String::new(),
            });
            Json(ChannelConfigUpdateResponse {
                config,
                revision: channel_store::channels_revision(&local),
                summary,
            })
            .into_response()
        }
        Err(message) => api_error(
            StatusCode::BAD_REQUEST,
            "channel_invalid",
            message,
            "Fix the highlighted channel fields and retry",
        ),
    }
}
