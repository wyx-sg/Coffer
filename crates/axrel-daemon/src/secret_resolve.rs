//! Controlled one-shot secret resolution (`POST /v1/secrets/resolve` for `axrel run`)
//! enforcing scoped + TTL `local_process:<argv0>@<cwd>` destination bindings.

use std::collections::BTreeMap;
use std::sync::Arc;

use axrel_app::secret_policy::local_process_target;
use axrel_domain::{ApprovalKind, SecretRef};
use axrel_infra::sqlite::AuditRecord;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use crate::approvals::NewApproval;
use crate::{DaemonState, api_error};

#[derive(Debug, Deserialize)]
pub struct ResolveSecretsRequest {
    pub names: Vec<String>,
    #[serde(default)]
    pub argv0: String,
    #[serde(default)]
    pub cwd: String,
}

#[derive(Debug, Serialize)]
pub struct ResolveSecretsResponse {
    pub values: BTreeMap<String, String>,
}

fn canonicalize_or_raw(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    std::fs::canonicalize(trimmed)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| trimmed.to_owned())
}

pub async fn handle_resolve_secrets(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ResolveSecretsRequest>,
) -> Response {
    let _rot_guard = state.rotation_lock.read().await;
    if req.names.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_secret_ref",
            "names must not be empty".to_owned(),
            "Pass at least one `ENV=secret://name` binding",
        );
    }
    let mut normalized = Vec::new();
    for raw in &req.names {
        let name = raw.strip_prefix("secret://").unwrap_or(raw);
        match SecretRef::from_name(name) {
            Ok(secret_ref) => normalized.push(secret_ref.name().to_owned()),
            Err(err) => {
                return api_error(
                    StatusCode::BAD_REQUEST,
                    "invalid_secret_ref",
                    err.to_string(),
                    "Use secret names with letters, digits, '-', '_' or '.'",
                );
            }
        }
    }
    let canonical_argv0 = canonicalize_or_raw(&req.argv0);
    let canonical_cwd = canonicalize_or_raw(&req.cwd);
    if canonical_argv0.is_empty() || canonical_cwd.is_empty() {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_process_target",
            "both argv0 and cwd are required for scoped local_process secret resolution".to_owned(),
            "Invoke secrets through `axrel run --secret ENV=secret://name -- <cmd>`",
        );
    }
    let scoped_target = local_process_target(&canonical_argv0, &canonical_cwd);
    let unbound: Vec<String> = normalized
        .iter()
        .filter(|name| !state.bindings.is_bound(name, &scoped_target))
        .cloned()
        .collect();
    if !unbound.is_empty() {
        let mut ids = Vec::new();
        for name in &unbound {
            let digest = axrel_domain::canonical_call_digest(
                &scoped_target,
                &format!("{canonical_argv0}:{canonical_cwd}"),
                &serde_json::json!({ "secret": name }),
            );
            let approval = state
                .approvals
                .enqueue(NewApproval {
                    kind: ApprovalKind::SecretDestinationBinding,
                    business_key: Some(format!("binding:{name}:{scoped_target}")),
                    actor: "uds".to_owned(),
                    tool: scoped_target.clone(),
                    env: name.clone(),
                    summary: format!(
                        "Allow secret://{name} for local process `{canonical_argv0}` in `{canonical_cwd}` via `axrel run` (15m session)"
                    ),
                    target_digest: digest,
                    nonce: None,
                    ttl_secs: 300,
                })
                .await;
            if let Ok((row, _)) = approval {
                ids.push(row.id);
            }
        }
        return api_error(
            StatusCode::FORBIDDEN,
            "approval_required",
            format!(
                "secrets not bound to {scoped_target}: {} (approval ids: {})",
                unbound.join(", "),
                ids.join(", ")
            ),
            "Approve the SecretDestinationBinding request, then re-run `axrel run`",
        );
    }
    let mut values = BTreeMap::new();
    for name in &normalized {
        match state.secrets.get(name) {
            Ok(bytes) => {
                let plain = String::from_utf8_lossy(&bytes).into_owned();
                values.insert(name.clone(), plain);
                let _ = state.db.record_audit(AuditRecord {
                    actor: "uds".to_owned(),
                    action: "secret.resolve".to_owned(),
                    target: format!("secret://{name}"),
                    outcome: "ok".to_owned(),
                    detail: format!("target={scoped_target}"),
                });
            }
            Err(err) => {
                return api_error(
                    StatusCode::NOT_FOUND,
                    "secret_not_found",
                    format!("secret://{name}: {err}"),
                    "Store the secret with `axrel secret set`",
                );
            }
        }
    }
    Json(ResolveSecretsResponse { values }).into_response()
}

pub async fn handle_recover_rotation(State(state): State<Arc<DaemonState>>) -> Response {
    if let Err(resp) =
        crate::presence::presence_gate("Recover interrupted vault master-key rotation").await
    {
        return resp;
    }
    let _sync_guard = state.sync_lock.lock().await;
    let _rot_guard = state.rotation_lock.write().await;
    let paths = state.paths.clone();
    let in_memory_key = state.master_key_copy();
    let recovered = tokio::task::spawn_blocking(move || {
        // Always load the persisted master key from Keychain/local store rather than
        // trusting the daemon's potentially stale in-memory key after a partial rotation.
        let active_key = match axrel_infra::master_key::try_load_existing_master_key_result(&paths)
        {
            Ok(Some(persisted)) => persisted,
            Ok(None) => in_memory_key,
            Err(err) => {
                return Err(axrel_infra::sync::SyncError::new(
                    "master_key_load_failed",
                    err.to_string(),
                    "Check Keychain access or ~/.axrel/local permissions",
                ));
            }
        };
        let outcome = axrel_infra::sync::rotate::recover_interrupted_rotation(&paths, &active_key)?;
        Ok((outcome, active_key))
    })
    .await;
    let (outcome, active_key) = match recovered {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                e.code,
                e.message,
                &e.next_action,
            );
        }
        Err(e) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "rotation_recovery_failed",
                e.to_string(),
                "Open Axrel.app → Settings → Security and retry Recover rotation",
            );
        }
    };
    let key_changed = *active_key != *state.master_key_copy();
    if outcome.recovered || key_changed {
        if let Err(err) = state.reload_master_key(&active_key) {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "master_key_reload_failed",
                err,
                "Restart Axrel to load the recovered master key",
            );
        }
        crate::proxy_runtime::refresh_proxy_config(&state);
        if outcome.recovered {
            let detail = format!(
                "reencrypted={} already_current={}",
                outcome.reencrypted_count, outcome.already_current_count
            );
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "master_key.rotation_recovered".to_owned(),
                target: outcome.new_fingerprint.clone(),
                outcome: "ok".to_owned(),
                detail,
            });
        }
    }
    Json(outcome).into_response()
}
