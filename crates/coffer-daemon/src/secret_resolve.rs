//! Controlled one-shot secret resolution (`POST /v1/secrets/resolve` for `coffer run`)
//! enforcing scoped + TTL `local_process:<argv0>@<cwd>` destination bindings.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_app::secret_policy::local_process_target;
use coffer_domain::{ApprovalKind, SecretRef};
use coffer_infra::sqlite::AuditRecord;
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
    let scoped_target = local_process_target(&canonical_argv0, &canonical_cwd);
    let unbound: Vec<String> = normalized
        .iter()
        .filter(|name| {
            !state.bindings.is_bound(name, &scoped_target)
                && !state.bindings.is_bound(name, "local_process")
        })
        .cloned()
        .collect();
    if !unbound.is_empty() {
        let mut ids = Vec::new();
        for name in &unbound {
            let digest = coffer_domain::canonical_call_digest(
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
                        "Allow secret://{name} for local process `{canonical_argv0}` in `{canonical_cwd}` via `coffer run` (15m session)"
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
            "Approve the SecretDestinationBinding request, then re-run `coffer run`",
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
                    "Store the secret with `coffer secret set`",
                );
            }
        }
    }
    Json(ResolveSecretsResponse { values }).into_response()
}
