//! Crash-recovery transaction marker & resume logic for interrupted master-key rotations.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use axrel_domain::master_key_fingerprint;
use serde::{Deserialize, Serialize};

use crate::paths::AxrelPaths;
use crate::secret_store::SecretStore;
use crate::sync::SyncError;
use crate::sync::rotate::{
    reseal_local_stores_if_needed, update_self_machine_fingerprint,
    update_vault_fingerprint_if_present,
};

const ROTATION_MARKER_FILE: &str = "rotation-in-progress.json";
const ROTATION_MARKER_PURPOSE_NEW: &str = "axrel-rotation-marker-new/v1";
const ROTATION_MARKER_PURPOSE_OLD: &str = "axrel-rotation-marker-old/v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationMarker {
    pub old_fingerprint: String,
    pub new_fingerprint: String,
    pub started_at: i64,
    pub secrets: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SealedRotationMarker {
    version: u8,
    payload_b64: String,
    new_mac_hex: String,
    old_mac_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationRecoveryOutcome {
    pub recovered: bool,
    pub old_fingerprint: Option<String>,
    pub new_fingerprint: String,
    pub reencrypted_count: usize,
    pub already_current_count: usize,
}

#[must_use]
pub fn rotation_marker_path(paths: &AxrelPaths) -> PathBuf {
    paths.policy_dir().join(ROTATION_MARKER_FILE)
}

#[must_use]
pub fn read_rotation_marker(paths: &AxrelPaths) -> Option<RotationMarker> {
    let raw = fs::read_to_string(rotation_marker_path(paths)).ok()?;
    if let Ok(env) = serde_json::from_str::<SealedRotationMarker>(&raw) {
        use base64::Engine as _;
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(env.payload_b64.as_bytes())
            .ok()?;
        return serde_json::from_slice::<RotationMarker>(&payload).ok();
    }
    None
}

/// Write an HMAC-sealed rotation transaction marker bound to both `old_key` (for pre-commit
/// crash cleanup) and `new_key` (for post-commit crash recovery). Unsealed or forged markers
/// are rejected fail-closed so same-UID processes cannot roll back revoked bindings.
pub fn write_rotation_marker(
    paths: &AxrelPaths,
    marker: &RotationMarker,
    old_key: &[u8; 32],
    new_key: &[u8; 32],
) -> Result<(), SyncError> {
    use base64::Engine as _;
    let path = rotation_marker_path(paths);
    let payload = serde_json::to_vec(marker).map_err(|err| {
        SyncError::new(
            "master_key_store_failed",
            format!("failed to serialize rotation marker: {err}"),
            "Retry rotating the vault key",
        )
    })?;
    let old_ks = axrel_domain::KeySet::derive(old_key).map_err(|err| {
        SyncError::new(
            "master_key_store_failed",
            format!("failed to derive old seal key: {err}"),
            "Retry rotating the vault key",
        )
    })?;
    let new_ks = axrel_domain::KeySet::derive(new_key).map_err(|err| {
        SyncError::new(
            "master_key_store_failed",
            format!("failed to derive new seal key: {err}"),
            "Retry rotating the vault key",
        )
    })?;
    let old_mac = axrel_domain::seal_bytes(&old_ks, ROTATION_MARKER_PURPOSE_OLD, &payload)
        .map_err(|e| {
            SyncError::new(
                "master_key_store_failed",
                format!("failed to seal rotation marker: {e}"),
                "Retry rotating the vault key",
            )
        })?;
    let new_mac = axrel_domain::seal_bytes(&new_ks, ROTATION_MARKER_PURPOSE_NEW, &payload)
        .map_err(|e| {
            SyncError::new(
                "master_key_store_failed",
                format!("failed to seal rotation marker: {e}"),
                "Retry rotating the vault key",
            )
        })?;
    let env = SealedRotationMarker {
        version: 1,
        payload_b64: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&payload),
        new_mac_hex: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(new_mac),
        old_mac_hex: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(old_mac),
    };
    let encoded = serde_json::to_vec_pretty(&env).map_err(|err| {
        SyncError::new(
            "master_key_store_failed",
            format!("failed to encode sealed rotation marker: {err}"),
            "Retry rotating the vault key",
        )
    })?;
    crate::fs_atomic::write_0600_atomic(&path, &encoded).map_err(|err| {
        SyncError::new(
            "master_key_store_failed",
            format!("could not write rotation transaction marker: {err}"),
            "Check Keychain access or ~/.axrel/local permissions",
        )
    })
}

fn read_verified_rotation_marker(
    paths: &AxrelPaths,
    current_key: &[u8; 32],
) -> Result<Option<(RotationMarker, bool)>, SyncError> {
    use base64::Engine as _;
    let path = rotation_marker_path(paths);
    if !path.exists() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path).map_err(|err| {
        SyncError::new(
            "rotation_recovery_failed",
            format!("failed to read rotation marker: {err}"),
            "Check ~/.axrel/local/policy permissions",
        )
    })?;
    let env: SealedRotationMarker = serde_json::from_str(&raw).map_err(|_| {
        SyncError::new(
            "rotation_marker_tampered",
            "rotation-in-progress.json is unsealed or corrupted; refusing automatic recovery",
            "Inspect ~/.axrel/local/policy/rotation-in-progress.json and remove it if unauthorized",
        )
    })?;
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(env.payload_b64.as_bytes())
        .map_err(|_| {
            SyncError::new(
                "rotation_marker_tampered",
                "rotation marker payload is malformed",
                "Inspect ~/.axrel/local/policy/rotation-in-progress.json",
            )
        })?;
    let current_ks = axrel_domain::KeySet::derive(current_key).map_err(|err| {
        SyncError::new(
            "rotation_recovery_failed",
            err.to_string(),
            "Verify master key availability",
        )
    })?;
    let new_mac_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(env.new_mac_hex.as_bytes())
        .unwrap_or_default();
    let old_mac_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(env.old_mac_hex.as_bytes())
        .unwrap_or_default();
    let is_post_commit = axrel_domain::verify_seal(
        &current_ks,
        ROTATION_MARKER_PURPOSE_NEW,
        &payload,
        &new_mac_bytes,
    )
    .is_ok();
    let is_pre_commit = !is_post_commit
        && axrel_domain::verify_seal(
            &current_ks,
            ROTATION_MARKER_PURPOSE_OLD,
            &payload,
            &old_mac_bytes,
        )
        .is_ok();
    if !is_post_commit && !is_pre_commit {
        return Err(SyncError::new(
            "rotation_marker_tampered",
            "rotation marker HMAC verification failed; refusing automatic recovery",
            "Inspect ~/.axrel/local/policy/rotation-in-progress.json",
        ));
    }
    let marker: RotationMarker = serde_json::from_slice(&payload).map_err(|_| {
        SyncError::new(
            "rotation_marker_tampered",
            "rotation marker JSON is malformed",
            "Inspect ~/.axrel/local/policy/rotation-in-progress.json",
        )
    })?;
    Ok(Some((marker, is_pre_commit)))
}

pub fn clear_rotation_marker(paths: &AxrelPaths) {
    let _ = fs::remove_file(rotation_marker_path(paths));
}

fn cleanup_staging_dirs(paths: &AxrelPaths) {
    let Ok(entries) = fs::read_dir(paths.secrets_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with(".rotate-tmp-") && entry.path().is_dir() {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Complete an interrupted master-key rotation using the current active key and the
/// preserved previous backup key (`*.prev.<old_fingerprint>`).
pub fn recover_interrupted_rotation(
    paths: &AxrelPaths,
    current_key: &[u8; 32],
) -> Result<RotationRecoveryOutcome, SyncError> {
    let current_fp = master_key_fingerprint(current_key);
    let Some((marker, is_pre_commit)) = read_verified_rotation_marker(paths, current_key)? else {
        return Ok(RotationRecoveryOutcome {
            recovered: false,
            old_fingerprint: None,
            new_fingerprint: current_fp,
            reencrypted_count: 0,
            already_current_count: 0,
        });
    };
    // Pre-commit crash: daemon crashed between writing the marker and committing new_key to Keychain.
    if is_pre_commit && current_fp == marker.old_fingerprint {
        cleanup_staging_dirs(paths);
        clear_rotation_marker(paths);
        return Ok(RotationRecoveryOutcome {
            recovered: true,
            old_fingerprint: Some(marker.old_fingerprint),
            new_fingerprint: current_fp,
            reencrypted_count: 0,
            already_current_count: marker.secrets.len(),
        });
    }
    let backup_key = crate::master_key::load_backup_master_key(paths, &marker.old_fingerprint)
        .map_err(|err| {
            SyncError::new(
                "rotation_recovery_failed",
                format!("failed to load previous master key: {err}"),
                "Restore the previous master key backup (.cfk) or verify Keychain access",
            )
        })?
        .ok_or_else(|| {
            SyncError::new(
                "rotation_recovery_missing_backup_key",
                format!(
                    "previous master key backup ({}) was not found",
                    marker.old_fingerprint
                ),
                "Import your .cfk backup for the previous key before retrying recovery",
            )
        })?;
    if master_key_fingerprint(backup_key.as_slice()) != marker.old_fingerprint {
        return Err(SyncError::new(
            "rotation_recovery_failed",
            "backup key fingerprint does not match rotation marker".to_owned(),
            "Verify Keychain backup items before retrying recovery",
        ));
    }

    let current_store = SecretStore::new(paths.secrets_dir(), current_key).map_err(|err| {
        SyncError::new(
            "rotation_recovery_failed",
            err.to_string(),
            "Check vault/secrets permissions",
        )
    })?;
    let old_store =
        SecretStore::new(paths.secrets_dir(), backup_key.as_slice()).map_err(|err| {
            SyncError::new(
                "rotation_recovery_failed",
                err.to_string(),
                "Check vault/secrets permissions",
            )
        })?;

    // Reseal local stores first so import/keyshare crashes never strand sealed stores on old_key.
    reseal_local_stores_if_needed(paths, &backup_key, current_key)?;

    let mut names: BTreeSet<String> = marker.secrets.iter().cloned().collect();
    if let Ok(listed) = current_store.list() {
        for uri in listed {
            names.insert(uri.strip_prefix("secret://").unwrap_or(&uri).to_owned());
        }
    }
    let is_import_or_keyshare = marker.secrets.is_empty();

    let mut reencrypted_count = 0usize;
    let mut already_current_count = 0usize;
    for name in &names {
        let enc_path = paths.secrets_dir().join(format!("{name}.enc"));
        if !enc_path.exists() {
            continue;
        }
        if current_store.get(name).is_ok() {
            already_current_count += 1;
            continue;
        }
        let plaintext = match old_store.get(name) {
            Ok(pt) => pt,
            Err(_) if is_import_or_keyshare => continue,
            Err(err) => {
                return Err(SyncError::new(
                    "rotation_recovery_failed",
                    format!(
                        "secret://{name} could not be decrypted with current or previous key: {err}"
                    ),
                    "Inspect vault/secrets and restore the affected ciphertext from backup",
                ));
            }
        };
        if is_import_or_keyshare {
            continue;
        }
        current_store.set(name, &plaintext).map_err(|err| {
            SyncError::new(
                "rotation_recovery_failed",
                format!("could not re-encrypt secret://{name}: {err}"),
                "Check vault/secrets write permissions and retry",
            )
        })?;
        reencrypted_count += 1;
    }

    if update_vault_fingerprint_if_present(paths, &current_fp)? {
        update_self_machine_fingerprint(paths, &current_fp)?;
    }
    if marker.old_fingerprint != current_fp {
        crate::sync::trust::record_retired_fingerprint_with_key(
            paths,
            &marker.old_fingerprint,
            current_key,
        )?;
    }
    cleanup_staging_dirs(paths);
    clear_rotation_marker(paths);
    crate::master_key::delete_backup_master_key(paths, &marker.old_fingerprint);

    Ok(RotationRecoveryOutcome {
        recovered: true,
        old_fingerprint: Some(marker.old_fingerprint),
        new_fingerprint: current_fp,
        reencrypted_count,
        already_current_count,
    })
}

/// On daemon startup (without Touch ID), only clean up a verified pre-commit crash marker
/// where Keychain still holds `old_fingerprint`. Post-commit crashes require explicit
/// Touch ID via `POST /v1/secrets/recover-rotation` so a same-UID marker replay can never
/// silently re-seal revoked local stores on restart.
pub fn cleanup_pre_commit_rotation_marker(
    paths: &AxrelPaths,
    current_key: &[u8; 32],
) -> Result<bool, SyncError> {
    let current_fp = master_key_fingerprint(current_key);
    let Some((marker, is_pre_commit)) = read_verified_rotation_marker(paths, current_key)? else {
        return Ok(false);
    };
    if is_pre_commit && current_fp == marker.old_fingerprint {
        cleanup_staging_dirs(paths);
        clear_rotation_marker(paths);
        return Ok(true);
    }
    Err(SyncError::new(
        "rotation_recovery_required",
        "interrupted master-key rotation requires explicit Touch ID recovery",
        "Open Axrel.app → Settings → Security and confirm Recover rotation",
    ))
}
