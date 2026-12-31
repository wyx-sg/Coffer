//! Vault master-key rotation: staged secret re-encryption, local store re-sealing,
//! metadata updates and keyshare cleanup.

use std::fs;
use std::path::Path;

use axrel_domain::{KeySet, seal_bytes, verify_seal};
use base64::Engine as _;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::paths::AxrelPaths;
use crate::secret_store::SecretStore;
use crate::sync::SyncError;
use crate::sync::fs_util;
use crate::sync::state;

pub use crate::sync::rotate_recovery::{
    RotationMarker, RotationRecoveryOutcome, cleanup_pre_commit_rotation_marker,
    clear_rotation_marker, read_rotation_marker, recover_interrupted_rotation,
    rotation_marker_path, write_rotation_marker,
};

const POLICY_SEAL_PURPOSE: &str = "axrel-policy-seal/v1";
const BINDINGS_SEAL_PURPOSE: &str = "axrel-secret-bindings-seal/v1";

use crate::sync::rotate_seal::reseal_approvals_file;

#[derive(Debug, Clone)]
pub struct RotateOutcome {
    pub new_key: Zeroizing<[u8; 32]>,
    pub new_fingerprint: String,
    pub previous_fingerprint: String,
    pub secrets_reencrypted: usize,
}

#[derive(Debug, Serialize, Deserialize)]
struct SealedEnvelope {
    payload_b64: String,
    hmac_b64: String,
}

pub fn generate_key() -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(key.as_mut());
    key
}

fn rotate_err(detail: impl Into<String>, next: &str) -> SyncError {
    SyncError::new("rotate_secret_failed", detail.into(), next)
}

/// Re-encrypt every secret under `new_key` atomically. All secrets are read and
/// decrypted first, staged ciphertexts are written under a temp directory, then
/// `store_master_key` is committed before any live `secrets/*.enc` is replaced.
pub fn reencrypt_secrets(
    paths: &AxrelPaths,
    secrets: &SecretStore,
    old_key: &[u8; 32],
    new_key: &[u8; 32],
) -> Result<usize, SyncError> {
    let names = secrets.list().map_err(|err| {
        rotate_err(
            err.to_string(),
            "Check permissions on ~/.axrel/vault/secrets",
        )
    })?;
    let mut plaintexts: Vec<(String, Zeroizing<Vec<u8>>)> = Vec::with_capacity(names.len());
    for uri in names {
        let name = uri.strip_prefix("secret://").unwrap_or(&uri).to_owned();
        let plaintext = secrets.get(&name).map_err(|err| {
            rotate_err(
                format!("Could not read secret://{name}: {err}"),
                "Fix unreadable secrets before rotating the vault key",
            )
        })?;
        plaintexts.push((name, plaintext));
    }
    let staging = paths
        .secrets_dir()
        .join(format!(".rotate-tmp-{}", state::random_id("r")));
    fs::create_dir_all(&staging).map_err(|err| {
        rotate_err(
            err.to_string(),
            "Check permissions on ~/.axrel/vault/secrets",
        )
    })?;
    let mut key_committed = false;
    let result = (|| -> Result<usize, SyncError> {
        let staged_store = SecretStore::new(staging.clone(), new_key)
            .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
        for (name, plaintext) in &plaintexts {
            staged_store.set(name, plaintext).map_err(|err| {
                rotate_err(
                    format!("Could not re-encrypt secret://{name}: {err}"),
                    "Check permissions on ~/.axrel/vault/secrets",
                )
            })?;
        }
        let marker = RotationMarker {
            old_fingerprint: axrel_domain::master_key_fingerprint(old_key),
            new_fingerprint: axrel_domain::master_key_fingerprint(new_key),
            started_at: state::now_epoch(),
            secrets: plaintexts.iter().map(|(name, _)| name.clone()).collect(),
        };
        write_rotation_marker(paths, &marker, old_key, new_key)?;
        crate::master_key::store_master_key(paths, new_key, Some(old_key)).map_err(|err| {
            clear_rotation_marker(paths);
            SyncError::new(
                "master_key_store_failed",
                err.to_string(),
                "Check Keychain access or ~/.axrel/local permissions",
            )
        })?;
        key_committed = true;
        for (name, _) in &plaintexts {
            let from = staging.join(format!("{name}.enc"));
            let to = paths.secrets_dir().join(format!("{name}.enc"));
            fs::rename(&from, &to).map_err(|err| {
                rotate_err(
                    format!("Could not activate re-encrypted secret://{name}: {err}"),
                    "Check permissions on ~/.axrel/vault/secrets",
                )
            })?;
        }
        // Leave rotation marker intact until caller finishes resealing local stores and
        // updating vault/machine fingerprints.
        Ok(plaintexts.len())
    })();
    if result.is_err() && key_committed {
        if let Ok(restore) = SecretStore::new(paths.secrets_dir(), old_key) {
            for (name, plaintext) in &plaintexts {
                let _ = restore.set(name, plaintext);
            }
        }
        if crate::master_key::store_master_key(paths, old_key, Some(new_key)).is_ok() {
            clear_rotation_marker(paths);
        }
    }
    let _ = fs::remove_dir_all(&staging);
    result
}

fn reseal_file(
    path: &Path,
    old_keys: &KeySet,
    new_keys: &KeySet,
    purpose: &str,
) -> Result<(), SyncError> {
    let raw = fs::read_to_string(path).map_err(|err| {
        rotate_err(
            err.to_string(),
            "Check permissions on ~/.axrel/local/policy",
        )
    })?;
    let envelope: SealedEnvelope = serde_json::from_str(&raw).map_err(|_| {
        rotate_err(
            format!("{} is malformed", path.display()),
            "Restore the local sealed policy file from backup",
        )
    })?;
    let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(envelope.payload_b64.as_bytes())
        .map_err(|_| {
            rotate_err(
                format!("{} payload is malformed", path.display()),
                "Restore the local sealed policy file from backup",
            )
        })?;
    let tag = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(envelope.hmac_b64.as_bytes())
        .map_err(|_| {
            rotate_err(
                format!("{} seal is malformed", path.display()),
                "Restore the local sealed policy file from backup",
            )
        })?;
    verify_seal(old_keys, purpose, &payload, &tag).map_err(|_| {
        rotate_err(
            format!("{} failed seal verification", path.display()),
            "Restore the local sealed policy file from backup",
        )
    })?;
    let new_tag = seal_bytes(new_keys, purpose, &payload)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
    let next = SealedEnvelope {
        payload_b64: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&payload),
        hmac_b64: base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(new_tag),
    };
    let text = serde_json::to_vec_pretty(&next)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
    fs_util::atomic_write_mode(path, &text, Some(0o600)).map_err(|err| {
        rotate_err(
            err.to_string(),
            "Check permissions on ~/.axrel/local/policy",
        )
    })
}

/// Re-seal local HMAC-protected policy/bindings files from `old_key` to `new_key`.
/// Missing files are skipped; tampered or malformed files fail closed.
pub fn reseal_local_stores(
    paths: &AxrelPaths,
    old_key: &[u8; 32],
    new_key: &[u8; 32],
) -> Result<(), SyncError> {
    let policy_dir = paths.policy_dir();
    let old_keys = KeySet::derive(old_key)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
    let new_keys = KeySet::derive(new_key)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
    for (name, purpose) in [
        ("tools.sealed.json", POLICY_SEAL_PURPOSE),
        ("policy.sealed.json", POLICY_SEAL_PURPOSE),
        ("bindings.sealed.json", BINDINGS_SEAL_PURPOSE),
    ] {
        let path = policy_dir.join(name);
        if path.exists() {
            reseal_file(&path, &old_keys, &new_keys, purpose)?;
        }
    }
    let approvals_path = policy_dir.join("approvals.sealed.json");
    if approvals_path.exists() {
        reseal_approvals_file(&approvals_path, &old_keys, &new_keys)?;
    }
    crate::sync::trust::reseal_trusted_file(paths, &old_keys, &new_keys)?;
    Ok(())
}

/// Idempotent variant used during crash recovery: files already validly sealed under
/// `new_key` are kept; files still sealed under `old_key` are upgraded to `new_key`.
pub(crate) fn reseal_local_stores_if_needed(
    paths: &AxrelPaths,
    old_key: &[u8; 32],
    new_key: &[u8; 32],
) -> Result<(), SyncError> {
    let policy_dir = paths.policy_dir();
    let old_keys = KeySet::derive(old_key)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotation recovery"))?;
    let new_keys = KeySet::derive(new_key)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotation recovery"))?;
    for (name, purpose) in [
        ("tools.sealed.json", POLICY_SEAL_PURPOSE),
        ("policy.sealed.json", POLICY_SEAL_PURPOSE),
        ("bindings.sealed.json", BINDINGS_SEAL_PURPOSE),
    ] {
        let path = policy_dir.join(name);
        if !path.exists() {
            continue;
        }
        if reseal_file(&path, &new_keys, &new_keys, purpose).is_ok() {
            continue;
        }
        reseal_file(&path, &old_keys, &new_keys, purpose)?;
    }
    let approvals_path = policy_dir.join("approvals.sealed.json");
    if approvals_path.exists()
        && reseal_approvals_file(&approvals_path, &new_keys, &new_keys).is_err()
    {
        reseal_approvals_file(&approvals_path, &old_keys, &new_keys)?;
    }
    crate::sync::trust::reseal_trusted_file_if_needed(paths, &old_keys, &new_keys)?;
    Ok(())
}

pub fn update_vault_fingerprint_if_present(
    paths: &AxrelPaths,
    new_fingerprint: &str,
) -> Result<bool, SyncError> {
    if state::read_vault_meta(&paths.vault_dir()).is_none() {
        return Ok(false);
    }
    update_vault_fingerprint(paths, new_fingerprint)?;
    Ok(true)
}

pub fn update_vault_fingerprint(
    paths: &AxrelPaths,
    new_fingerprint: &str,
) -> Result<(), SyncError> {
    let vault = paths.vault_dir();
    let mut meta = state::read_vault_meta(&vault).ok_or_else(|| {
        SyncError::new(
            "sync_vault_meta_missing",
            "Vault metadata is missing",
            "Run Sync now once to initialize the vault metadata",
        )
    })?;
    meta.key_fingerprint = new_fingerprint.to_owned();
    state::write_vault_meta(&vault, &meta).map_err(|err| {
        SyncError::new(
            "sync_vault_meta_failed",
            err,
            "Check permissions on ~/.axrel/vault/.axrel",
        )
    })
}

pub fn update_self_machine_fingerprint(
    paths: &AxrelPaths,
    new_fingerprint: &str,
) -> Result<(), SyncError> {
    let local_state = state::load_state(paths);
    if local_state.machine_id.trim().is_empty() {
        return Ok(());
    }
    let vault = paths.vault_dir();
    let Some(mut machine) = state::read_machine(&vault, &local_state.machine_id) else {
        return Ok(());
    };
    machine.key_fingerprint = new_fingerprint.to_owned();
    state::write_machine(&vault, &machine)
        .map_err(|err| SyncError::new("sync_machine_failed", err, "Check vault permissions"))
}

/// Remove pending pairing requests and sealed keyshares after rotation.
pub fn clear_key_shares(paths: &AxrelPaths) -> usize {
    let dir = paths.vault_dir().join(".axrel").join("keyshares");
    let Ok(entries) = fs::read_dir(&dir) else {
        return 0;
    };
    let mut removed = 0usize;
    for entry in entries.flatten() {
        if entry.path().is_file() && fs::remove_file(entry.path()).is_ok() {
            removed += 1;
        }
    }
    removed
}
