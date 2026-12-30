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
pub use crate::secret_resolve::{handle_recover_rotation, handle_resolve_secrets};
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
        write!(
            f,
            "ExportRequest {{ passphrase: [REDACTED], out: {:?}, force: {} }}",
            self.out, self.force
        )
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
        write!(
            f,
            "ImportRequest {{ passphrase: [REDACTED], backup_len: {} }}",
            self.backup.len()
        )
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
    Json(KeyFingerprintResponse {
        fingerprint: master_key_fingerprint(state.master_key_copy().as_slice()),
        security_tier: axrel_infra::detect_security_tier().as_str().to_owned(),
    })
    .into_response()
}

pub async fn handle_key_export(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<ExportRequest>,
) -> Response {
    let reason = req.out.as_deref().map_or_else(
        || "Export encrypted master key backup".to_owned(),
        |out| format!("Export encrypted master key backup to {out}"),
    );
    if let Err(resp) = crate::presence::presence_gate(&reason).await {
        return resp;
    }
    let key = state.master_key_copy();
    let passphrase = req.passphrase;
    let key_for_export = Zeroizing::new(*key);
    let backup = match tokio::task::spawn_blocking(move || {
        create_backup(
            key_for_export.as_slice(),
            &passphrase,
            &Argon2Params::production(),
        )
    })
    .await
    {
        Ok(Ok(b)) => b,
        Ok(Err(err)) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "key_export_failed",
                err.to_string(),
                "Use a passphrase of at least 8 characters",
            );
        }
        Err(_) => {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "key_export_failed",
                "key export task failed".to_owned(),
                "Retry",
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
    let _sync_guard = state.sync_lock.lock().await;
    let _rot_guard = state.rotation_lock.write().await;
    let new_key_vec = Zeroizing::new(new_key_arr);
    let old_key = state.master_key_copy();
    let replaced = *old_key != *new_key_vec;
    if replaced {
        let marker = axrel_infra::sync::rotate::RotationMarker {
            old_fingerprint: master_key_fingerprint(&*old_key),
            new_fingerprint: master_key_fingerprint(&*new_key_vec),
            started_at: crate::approvals::now_unix(),
            secrets: Vec::new(),
        };
        if let Err(err) = axrel_infra::sync::rotate::write_rotation_marker(
            &state.paths,
            &marker,
            &old_key,
            &new_key_vec,
        ) {
            return api_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "master_key_store_failed",
                err.message,
                "Check ~/.axrel/local/policy permissions",
            );
        }
    }
    if let Err(err) = store_master_key(&state.paths, &new_key_vec, Some(&old_key)) {
        if replaced {
            axrel_infra::sync::rotate::clear_rotation_marker(&state.paths);
        }
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "master_key_store_failed",
            err.to_string(),
            "Check Keychain access or ~/.axrel/local permissions",
        );
    }
    if replaced {
        let paths = state.paths.clone();
        let old_copy = *old_key;
        let new_copy = *new_key_vec;
        let resealed = tokio::task::spawn_blocking(move || {
            axrel_infra::sync::rotate::reseal_local_stores(&paths, &old_copy, &new_copy)
        })
        .await;
        match resealed {
            Ok(Ok(())) => {}
            Ok(Err(err)) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    err.code,
                    err.message,
                    "Run `axrel secret recover-rotation` or restart Axrel to finish key recovery",
                );
            }
            Err(err) => {
                return api_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "reseal_task_failed",
                    err.to_string(),
                    "Run `axrel secret recover-rotation` or restart Axrel to finish key recovery",
                );
            }
        }
        // Note: unlike `rotate`, `secret key import` intentionally preserves the
        // previous key backup (`master.key.prev.<old_fp>`) so any locally-created
        // secrets encrypted under the prior key remain recoverable.
        axrel_infra::sync::rotate::clear_rotation_marker(&state.paths);
    }
    if let Err(err) = state.reload_master_key(&new_key_vec) {
        let _ = state.db.record_audit(AuditRecord {
            actor: "uds".to_owned(),
            action: "master_key.imported".to_owned(),
            target: master_key_fingerprint(new_key_vec.as_slice()),
            outcome: "reload_failed".to_owned(),
            detail: err.clone(),
        });
        return api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "master_key_reload_failed",
            err,
            "Restart Axrel to load the imported master key cleanly",
        );
    }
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
        outcome: "ok".to_owned(),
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
