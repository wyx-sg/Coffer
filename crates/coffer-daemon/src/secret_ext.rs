//! Secret resolution (`coffer run`) and encrypted master key backup handlers.

use std::collections::BTreeMap;
use std::{fs, path::Path, sync::Arc};

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use coffer_domain::{
    ApprovalKind, Argon2Params, SecretRef, create_backup, decrypt_backup, master_key_fingerprint,
    preview_backup,
};
use coffer_infra::master_key::store_master_key;
use coffer_infra::platform_security::{PresenceOutcome, evaluate_hardware_presence};
use coffer_infra::sqlite::AuditRecord;
use serde::{Deserialize, Serialize};

use crate::approvals::NewApproval;
use crate::proxy_runtime::refresh_proxy_config;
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

#[derive(Debug, Deserialize)]
pub struct ExportRequest {
    pub passphrase: String,
    #[serde(default)]
    pub out: Option<String>,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Serialize)]
pub struct ExportResponse {
    pub fingerprint: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub written_path: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PreviewRequest {
    pub backup: String,
}

#[derive(Debug, Serialize)]
pub struct PreviewResponse {
    pub file_fingerprint: String,
    pub current_fingerprint: String,
    pub matches_current: bool,
    pub protected: bool,
}

#[derive(Debug, Deserialize)]
pub struct ImportRequest {
    pub passphrase: String,
    pub backup: String,
}

#[derive(Debug, Serialize)]
pub struct ImportResponse {
    pub fingerprint: String,
    pub replaced: bool,
    pub readable_count: usize,
    pub locked_refs: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct KeyFingerprintResponse {
    pub fingerprint: String,
    pub security_tier: String,
}

fn presence_gate(reason: &str) -> Result<(), Response> {
    #[cfg(not(debug_assertions))]
    {
        match evaluate_hardware_presence(reason) {
            PresenceOutcome::Approved => Ok(()),
            PresenceOutcome::Denied => Err(api_error(
                StatusCode::FORBIDDEN,
                "presence_denied",
                "human presence verification was denied".to_owned(),
                "Retry and complete Touch ID or system authentication",
            )),
            PresenceOutcome::Unavailable(message) => Err(api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "presence_unavailable",
                format!("human presence unavailable: {message}"),
                "Run from a signed Coffer.app Aqua session or interactive tty",
            )),
        }
    }
    #[cfg(debug_assertions)]
    {
        if std::env::var("COFFER_REQUIRE_PRESENCE").ok().as_deref() == Some("1") {
            match evaluate_hardware_presence(reason) {
                PresenceOutcome::Approved => return Ok(()),
                _ => {
                    return Err(api_error(
                        StatusCode::FORBIDDEN,
                        "presence_denied",
                        "human presence verification unavailable".to_owned(),
                        "Complete Touch ID in Coffer.app",
                    ));
                }
            }
        }
        Ok(())
    }
}

pub async fn handle_resolve_secrets(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ResolveSecretsRequest>,
) -> Response {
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
    let unbound: Vec<String> = normalized
        .iter()
        .filter(|name| !state.bindings.is_bound(name, "local_process"))
        .cloned()
        .collect();
    if !unbound.is_empty() {
        let mut ids = Vec::new();
        for name in &unbound {
            let digest = coffer_domain::canonical_call_digest(
                "local_process",
                &format!("{}:{}", req.argv0, req.cwd),
                &serde_json::json!({ "secret": name }),
            );
            let approval = state
                .approvals
                .enqueue(NewApproval {
                    kind: ApprovalKind::SecretDestinationBinding,
                    business_key: Some(format!("binding:{name}:local_process")),
                    actor: "uds".to_owned(),
                    tool: "local_process".to_owned(),
                    env: name.clone(),
                    summary: format!(
                        "Allow secret://{name} to be injected into `{}` in {}",
                        req.argv0, req.cwd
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
                "secrets not bound to local_process: {} (approval ids: {})",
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
                    detail: format!("argv0={} cwd={}", req.argv0, req.cwd),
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

pub async fn handle_key_fingerprint(State(state): State<Arc<DaemonState>>) -> Response {
    let key = state.master_key_copy();
    Json(KeyFingerprintResponse {
        fingerprint: master_key_fingerprint(&key),
        security_tier: coffer_infra::detect_security_tier().as_str().to_owned(),
    })
    .into_response()
}

pub async fn handle_key_export(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ExportRequest>,
) -> Response {
    if let Err(resp) = presence_gate("Export encrypted master key backup") {
        return resp;
    }
    let key = state.master_key_copy();
    let backup = match create_backup(&key, &req.passphrase, &Argon2Params::production()) {
        Ok(b) => b,
        Err(err) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "key_export_failed",
                err.to_string(),
                "Use a passphrase of at least 8 characters",
            );
        }
    };
    let fingerprint = master_key_fingerprint(&key);
    let mut written_path = None;
    if let Some(out) = req.out.as_deref() {
        let path = Path::new(out);
        if path.exists() && !req.force {
            return api_error(
                StatusCode::CONFLICT,
                "file_exists",
                format!("backup file already exists: {out}"),
                "Pass --force or choose another path",
            );
        }
        if let Err(err) = write_private_file(path, backup.as_bytes()) {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "backup_write_failed",
                err.to_string(),
                "Check the destination directory permissions",
            );
        }
        written_path = Some(out.to_owned());
    }
    let _ = state.db.record_audit(AuditRecord {
        actor: "uds".to_owned(),
        action: "master_key.exported".to_owned(),
        target: fingerprint.clone(),
        outcome: "ok".to_owned(),
        detail: written_path.clone().unwrap_or_else(|| "inline".to_owned()),
    });
    Json(ExportResponse {
        fingerprint,
        backup: written_path.is_none().then_some(backup),
        written_path,
    })
    .into_response()
}

pub async fn handle_key_preview(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<PreviewRequest>,
) -> Response {
    let preview = match preview_backup(&req.backup) {
        Ok(p) => p,
        Err(err) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "invalid_backup",
                err.to_string(),
                "Provide a valid .cfk v2 backup file",
            );
        }
    };
    let key = state.master_key_copy();
    let current = master_key_fingerprint(&key);
    Json(PreviewResponse {
        matches_current: preview.file_fingerprint == current,
        file_fingerprint: preview.file_fingerprint,
        current_fingerprint: current,
        protected: preview.protected,
    })
    .into_response()
}

pub async fn handle_key_import(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ImportRequest>,
) -> Response {
    if let Err(resp) = presence_gate("Import encrypted master key backup") {
        return resp;
    }
    let plaintext = match decrypt_backup(&req.backup, &req.passphrase) {
        Ok(p) => p,
        Err(err) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "backup_decrypt_failed",
                err.to_string(),
                "Check the passphrase and backup file integrity",
            );
        }
    };
    let Ok(new_key_vec): Result<[u8; 32], _> = plaintext.try_into() else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_master_key",
            "backup did not contain a 32-byte master key".to_owned(),
            "Use a backup exported by Coffer v2",
        );
    };
    let old_key = state.master_key_copy();
    let replaced = old_key != new_key_vec;
    if let Err(err) = store_master_key(&state.paths, &new_key_vec, Some(&old_key)) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "master_key_store_failed",
            err.to_string(),
            "Check Keychain access or ~/.coffer/local permissions",
        );
    }
    let reload = state.reload_master_key(&new_key_vec);
    let mut readable_count = 0usize;
    let mut locked_refs = Vec::new();
    for uri in state.secrets.list().unwrap_or_default() {
        let name = uri.strip_prefix("secret://").unwrap_or(&uri);
        match state.secrets.get(name) {
            Ok(_) => readable_count += 1,
            Err(_) => locked_refs.push(uri),
        }
    }
    refresh_proxy_config(&state);
    let fingerprint = master_key_fingerprint(&new_key_vec);
    let _ = state.db.record_audit(AuditRecord {
        actor: "uds".to_owned(),
        action: "master_key.imported".to_owned(),
        target: fingerprint.clone(),
        outcome: if reload.is_ok() {
            "ok"
        } else {
            "reload_failed"
        }
        .to_owned(),
        detail: format!("readable={readable_count} locked={}", locked_refs.len()),
    });
    Json(ImportResponse {
        fingerprint,
        replaced,
        readable_count,
        locked_refs,
    })
    .into_response()
}

fn write_private_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("cfk.tmp");
    fs::write(&tmp, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}
