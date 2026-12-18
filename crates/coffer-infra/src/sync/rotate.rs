//! Vault master-key rotation: re-encrypt all local secrets and update metadata.

use std::fs;

use rand::RngCore;
use zeroize::Zeroizing;

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::SyncError;
use crate::sync::state;

#[derive(Debug, Clone)]
pub struct RotateOutcome {
    pub new_key: Zeroizing<[u8; 32]>,
    pub new_fingerprint: String,
    pub previous_fingerprint: String,
    pub secrets_reencrypted: usize,
}

pub fn generate_key() -> Zeroizing<[u8; 32]> {
    let mut key = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(key.as_mut());
    key
}

/// Re-encrypt every secret under `new_key` using the current store to read values.
pub fn reencrypt_secrets(
    paths: &CofferPaths,
    secrets: &SecretStore,
    new_key: &[u8; 32],
) -> Result<usize, SyncError> {
    let names = secrets.list().map_err(|err| {
        SyncError::new(
            "rotate_secret_failed",
            err.to_string(),
            "Check permissions on ~/.coffer/vault/secrets",
        )
    })?;
    let new_store = SecretStore::new(paths.secrets_dir(), new_key).map_err(|err| {
        SyncError::new(
            "rotate_secret_failed",
            err.to_string(),
            "Retry rotating the vault key",
        )
    })?;
    let mut count = 0usize;
    for uri in names {
        let name = uri.strip_prefix("secret://").unwrap_or(&uri);
        let plaintext = secrets.get(name).map_err(|err| {
            SyncError::new(
                "rotate_secret_failed",
                format!("Could not read secret://{name}: {err}"),
                "Fix unreadable secrets before rotating the vault key",
            )
        })?;
        new_store.set(name, &plaintext).map_err(|err| {
            SyncError::new(
                "rotate_secret_failed",
                format!("Could not re-encrypt secret://{name}: {err}"),
                "Check permissions on ~/.coffer/vault/secrets",
            )
        })?;
        count += 1;
    }
    Ok(count)
}

pub fn update_vault_fingerprint(
    paths: &CofferPaths,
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
            "Check permissions on ~/.coffer/vault/.coffer",
        )
    })
}

pub fn update_self_machine_fingerprint(
    paths: &CofferPaths,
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
pub fn clear_key_shares(paths: &CofferPaths) -> usize {
    let dir = paths.vault_dir().join(".coffer").join("keyshares");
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
