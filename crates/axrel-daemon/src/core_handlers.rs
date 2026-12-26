//! Core daemon HTTP handlers for status and secret CRUD.

use std::sync::Arc;

use axrel_app::collect_status;
use axrel_domain::RequestState;
use axrel_infra::HostEnvironment;
use axrel_infra::secret_store::SecretStoreError;
use axrel_infra::sqlite::AuditRecord;
use axrel_ipc::{
    AgentErrorEnvelope, SecretListResponse, SecretMutateResponse, SecretSetRequest, StatusSnapshot,
};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::DaemonState;

pub(crate) async fn handle_status(State(state): State<Arc<DaemonState>>) -> Response {
    let secret_count = state.secrets.list().map(|list| list.len()).unwrap_or(0);
    let env = HostEnvironment::from_paths(state.paths.clone());
    let mut snapshot: StatusSnapshot = collect_status(&env, secret_count);
    snapshot.daemon_running = true;
    snapshot.channel_attention = state.channels.attention_items().await;
    snapshot.proxy = state
        .proxy_manager
        .status()
        .map(|s| axrel_ipc::ProxyStatusView {
            pid: s.pid,
            bound_addr: s.bound_addr,
            status: s.status,
            degraded_reason: s.degraded_reason,
        });
    Json(snapshot).into_response()
}

pub(crate) async fn handle_list_secrets(State(state): State<Arc<DaemonState>>) -> Response {
    match state.secrets.list() {
        Ok(secrets) => Json(SecretListResponse { secrets }).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "secret_list_failed",
            err.to_string(),
            "Run `axrel doctor --json` to inspect vault permissions",
        ),
    }
}

pub(crate) async fn handle_set_secret(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SecretSetRequest>,
) -> Response {
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.read().await;
    if crate::sync_doctor::vault_key_differs(&state) {
        return api_error(
            StatusCode::CONFLICT,
            "key_differs",
            "Local master key differs from this vault's key; secrets are read-only on this Mac"
                .to_owned(),
            "Import the matching key backup (.cfk) in Settings › Security, then retry",
        );
    }
    match state.secrets.set(&req.name, req.value.as_bytes()) {
        Ok(secret_ref) => {
            if req.label.is_some() || req.description.is_some() {
                let _ = axrel_infra::secret_meta::set_secret_meta(
                    &state.paths.local_dir(),
                    secret_ref.name(),
                    req.label.as_deref(),
                    req.description.as_deref(),
                );
            }
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "secret.set".to_owned(),
                target: secret_ref.uri(),
                outcome: "ok".to_owned(),
                detail: String::new(),
            });
            Json(SecretMutateResponse {
                uri: secret_ref.uri(),
                ok: true,
            })
            .into_response()
        }
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "secret_set_failed",
            err.to_string(),
            "Use ASCII letters, digits, '-', '_', or '.' for the secret name",
        ),
    }
}

pub(crate) async fn handle_delete_secret(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.read().await;
    if crate::sync_doctor::vault_key_differs(&state) {
        return api_error(
            StatusCode::CONFLICT,
            "key_differs",
            "Local master key differs from this vault's key; secrets are read-only on this Mac"
                .to_owned(),
            "Import the matching key backup (.cfk) in Settings › Security, then retry",
        );
    }
    match state.secrets.remove(&name) {
        Ok(secret_ref) => {
            axrel_infra::secret_meta::remove_secret_meta(
                &state.paths.local_dir(),
                secret_ref.name(),
            );
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "secret.delete".to_owned(),
                target: secret_ref.uri(),
                outcome: "ok".to_owned(),
                detail: String::new(),
            });
            Json(SecretMutateResponse {
                uri: secret_ref.uri(),
                ok: true,
            })
            .into_response()
        }
        Err(SecretStoreError::NotFound(uri)) => api_error(
            StatusCode::NOT_FOUND,
            "secret_not_found",
            format!("secret not found: {uri}"),
            "Run `axrel secret list --json` to inspect existing secret references",
        ),
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "secret_delete_failed",
            err.to_string(),
            "Check secret name and vault permissions",
        ),
    }
}

pub(crate) fn api_error(
    status: StatusCode,
    code: &str,
    message: String,
    next_action: &str,
) -> Response {
    (
        status,
        Json(AgentErrorEnvelope {
            error_code: code.to_owned(),
            message,
            request_state: RequestState::NotSent,
            next_action: next_action.to_owned(),
        }),
    )
        .into_response()
}
