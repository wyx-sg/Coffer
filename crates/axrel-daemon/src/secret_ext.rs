//! Secret resolution (`axrel run`) and encrypted master key backup handlers.

use std::fmt;
use std::path::Path;
use std::sync::Arc;

use axrel_domain::{
    Argon2Params, create_backup, decrypt_backup, master_key_fingerprint, preview_backup,
};
use axrel_infra::master_key::store_master_key;
use axrel_infra::sqlite::AuditRecord;
use axrel_ipc::zeroizing_serde;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::proxy_runtime::refresh_proxy_config;
pub use crate::secret_resolve::handle_resolve_secrets;
use crate::{DaemonState, api_error};

#[derive(Deserialize)]
pub struct ExportRequest {
    #[serde(with = "zeroizing_serde")]
    pub passphrase: Zeroizing<String>,
    #[serde(default)]
    pub out: Option<String>,
    #[serde(default)]
    pub force: bool,
}

impl fmt::Debug for ExportRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExportRequest")
            .field("passphrase", &"[REDACTED]")
            .field("out", &self.out)
            .field("force", &self.force)
            .finish()
    }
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

#[derive(Deserialize)]
pub struct ImportRequest {
    #[serde(with = "zeroizing_serde")]
    pub passphrase: Zeroizing<String>,
    pub backup: String,
}

impl fmt::Debug for ImportRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportRequest")
            .field("passphrase", &"[REDACTED]")
            .field("backup_len", &self.backup.len())
            .finish()
    }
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

pub async fn handle_key_fingerprint(State(state): State<Arc<DaemonState>>) -> Response {
    let key = state.master_key_copy();
    Json(KeyFingerprintResponse {
        fingerprint: master_key_fingerprint(key.as_slice()),
        security_tier: axrel_infra::detect_security_tier().as_str().to_owned(),
    })
    .into_response()
}

pub async fn handle_key_export(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ExportRequest>,
) -> Response {
    let reason = match req.out.as_deref() {
        Some(out) => format!("Export encrypted master key backup to {out}"),
        None => "Export encrypted master key backup".to_owned(),
    };
    if let Err(resp) = crate::presence::presence_gate(&reason).await {
        return resp;
    }
    let key = state.master_key_copy();
    let backup = match create_backup(key.as_slice(), &req.passphrase, &Argon2Params::production()) {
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
    let fingerprint = master_key_fingerprint(key.as_slice());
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
        if let Err(err) =
            axrel_infra::proxy_tokens::write_private_atomic_file(path, backup.as_bytes())
        {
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
    let current = master_key_fingerprint(key.as_slice());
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
    if let Err(resp) = crate::presence::presence_gate("Import encrypted master key backup").await {
        return resp;
    }
    let backup = req.backup;
    let passphrase = req.passphrase;
    let decrypted = tokio::task::spawn_blocking(move || decrypt_backup(&backup, &passphrase)).await;
    let plaintext = match decrypted {
        Ok(Ok(plaintext)) => plaintext,
        Ok(Err(err)) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "backup_decrypt_failed",
                err.to_string(),
                "Check the passphrase and backup file integrity",
            );
        }
        Err(_) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "backup_decrypt_failed",
                "backup decryption task failed".to_owned(),
                "Retry",
            );
        }
    };
    let Ok(new_key_arr): Result<[u8; 32], _> = plaintext.as_slice().try_into() else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_master_key",
            "backup did not contain a 32-byte master key".to_owned(),
            "Use a backup exported by Axrel v2",
        );
    };
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.write().await;
    let new_key_vec = Zeroizing::new(new_key_arr);
    let old_key = state.master_key_copy();
    let replaced = *old_key != *new_key_vec;
    if let Err(err) = store_master_key(&state.paths, &new_key_vec, Some(&old_key)) {
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "master_key_store_failed",
            err.to_string(),
            "Check Keychain access or ~/.axrel/local permissions",
        );
    }
    if replaced {
        if let Err(err) = state.policy.reseal_with_key(new_key_vec.as_slice()) {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "policy_reseal_failed",
                err.to_string(),
                "Restore local policy files from backup and retry the import",
            );
        }
        if let Err(err) = state.bindings.reseal_with_key(new_key_vec.as_slice()) {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "bindings_reseal_failed",
                err.to_string(),
                "Restore local binding files from backup and retry the import",
            );
        }
    }
    let reload = state.reload_master_key(&new_key_vec);
    let secrets_for_check = Arc::clone(&state.secrets);
    let check = tokio::task::spawn_blocking(move || {
        let mut readable_count = 0usize;
        let mut locked_refs = Vec::new();
        for uri in secrets_for_check.list().unwrap_or_default() {
            let name = uri.strip_prefix("secret://").unwrap_or(&uri);
            match secrets_for_check.get(name) {
                Ok(_) => readable_count += 1,
                Err(_) => locked_refs.push(uri),
            }
        }
        (readable_count, locked_refs)
    })
    .await;
    let (readable_count, locked_refs) = check.unwrap_or_default();
    refresh_proxy_config(&state);
    let fingerprint = master_key_fingerprint(new_key_vec.as_slice());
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

pub async fn handle_recover_rotation(State(state): State<Arc<DaemonState>>) -> Response {
    if let Err(resp) =
        crate::presence::presence_gate("Recover interrupted vault master-key rotation").await
    {
        return resp;
    }
    let rot_lock = Arc::clone(&state.rotation_lock);
    let _rot_guard = rot_lock.write().await;
    let paths = state.paths.clone();
    let current_key = state.master_key_copy();
    let recovered = tokio::task::spawn_blocking(move || {
        axrel_infra::sync::rotate::recover_interrupted_rotation(&paths, &current_key)
    })
    .await;
    let outcome = match recovered {
        Ok(Ok(outcome)) => outcome,
        Ok(Err(err)) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                err.code,
                err.message,
                &err.next_action,
            );
        }
        Err(err) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "rotation_recovery_failed",
                err.to_string(),
                "Retry `axrel secret recover-rotation`",
            );
        }
    };
    if outcome.recovered {
        let current = state.master_key_copy();
        let _ = state.reload_master_key(&current);
        refresh_proxy_config(&state);
        let _ = state.db.record_audit(AuditRecord {
            actor: "uds".to_owned(),
            action: "master_key.rotation_recovered".to_owned(),
            target: outcome.new_fingerprint.clone(),
            outcome: "ok".to_owned(),
            detail: format!(
                "reencrypted={} already_current={}",
                outcome.reencrypted_count, outcome.already_current_count
            ),
        });
    }
    Json(outcome).into_response()
}
