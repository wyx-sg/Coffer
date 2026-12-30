//! Consuming a locally-addressed pairing keyshare and cleaning local pairing files.

use std::fs;

use zeroize::Zeroizing;

use crate::paths::AxrelPaths;
use crate::sync::SyncError;
use crate::sync::identity;
use crate::sync::pair_codec::{
    KeyshareFile, io_err, keyshare_path, meta, open_with, pair_aad, request_path, sas_code,
    valid_id,
};
use crate::sync::pair_remote;
use crate::sync::pair_support::verified_sender;
use crate::sync::{git, state, trust};

pub type ConsumedKey = (Zeroizing<[u8; 32]>, String);

/// Check for a keyshare addressed to this Mac from an already-trusted peer and decrypt it.
pub fn consume_own_keyshare(
    paths: &AxrelPaths,
    local_key_fingerprint: &str,
) -> Result<Option<ConsumedKey>, SyncError> {
    consume_own_keyshare_inner(paths, local_key_fingerprint, false, None, None)
}

/// Explicitly consume a pairing keyshare (after Touch ID / user confirmation):
/// fetches latest `FETCH_HEAD` without merging, validates SAS + Auth-mode HPKE
/// against the vault's `key_fingerprint` (and optional user-confirmed SAS code +
/// sender machine ID), and trusts ONLY the approving sender.
pub fn consume_own_keyshare_explicit(
    paths: &AxrelPaths,
    local_key_fingerprint: &str,
    expected_sas_code: Option<&str>,
    expected_from_machine: Option<&str>,
) -> Result<Option<ConsumedKey>, SyncError> {
    let local_state = state::load_state(paths);
    if local_state
        .remote
        .as_deref()
        .is_some_and(|r| !r.trim().is_empty())
    {
        let branch = if local_state.branch.trim().is_empty() {
            "main"
        } else {
            local_state.branch.as_str()
        };
        let _ = git::run_fetch(&paths.vault_dir(), "origin", branch);
    }
    consume_own_keyshare_inner(
        paths,
        local_key_fingerprint,
        true,
        expected_sas_code,
        expected_from_machine,
    )
}

fn resolve_explicit_sender(
    vault: &std::path::Path,
    paths: &AxrelPaths,
    from_machine: &str,
) -> Result<state::MachineFile, SyncError> {
    if !valid_id(from_machine) {
        return Err(SyncError::new(
            "pair_keyshare_invalid",
            "Vault keyshare sender machine id is invalid",
            "Ask the other Mac to approve pairing again",
        ));
    }
    let sender = state::read_machine(vault, from_machine)
        .or_else(|| pair_remote::read_remote_machine(vault, from_machine))
        .ok_or_else(|| {
            SyncError::new(
                "pair_keyshare_invalid",
                "Vault keyshare sender machine descriptor is missing",
                "Run Sync now and ask the other Mac to approve pairing again",
            )
        })?;
    if sender.device_pubkey.trim().is_empty() || sender.pairing_pubkey.trim().is_empty() {
        return Err(SyncError::new(
            "pair_keyshare_invalid",
            "Vault keyshare sender descriptor is incomplete",
            "Ask the other Mac to approve pairing again",
        ));
    }
    let trusted = trust::load_machines_verified(paths)?;
    if let Some(trusted_key) = trusted.get(from_machine)
        && trusted_key.trim() != sender.device_pubkey.trim()
    {
        return Err(SyncError::new(
            "pair_keyshare_untrusted",
            format!("Machine {from_machine} device key does not match trusted.toml"),
            "Trust the updated machine descriptor before consuming the pairing keyshare",
        ));
    }
    let sealed_pairing = trust::load_pairing_keys_verified(paths)?;
    if let Some(trusted_pairing) = sealed_pairing.get(from_machine)
        && trusted_pairing.trim() != sender.pairing_pubkey.trim()
    {
        return Err(SyncError::new(
            "pair_keyshare_untrusted",
            format!("Machine {from_machine} pairing key does not match trusted.toml"),
            "Inspect ~/.axrel/vault/.axrel/machines and re-pair devices",
        ));
    }
    Ok(sender)
}

fn read_head_file_utf8(vault: &std::path::Path, rel: &str) -> Option<String> {
    let entries = crate::sync::git::ls_tree(vault, "HEAD").ok()?;
    let entry = entries.into_iter().find(|e| e.path == rel)?;
    let bytes = crate::sync::git::cat_blob(vault, &entry.sha).ok()?;
    String::from_utf8(bytes).ok()
}

fn consume_own_keyshare_inner(
    paths: &AxrelPaths,
    local_key_fingerprint: &str,
    allow_explicit_trust: bool,
    expected_sas_code: Option<&str>,
    expected_from_machine: Option<&str>,
) -> Result<Option<ConsumedKey>, SyncError> {
    let vault = paths.vault_dir();
    let identity = identity::ensure_identity(paths)?;
    let local_state = state::load_state(paths);
    if !valid_id(&local_state.machine_id) {
        return Ok(None);
    }
    let Some(path) = keyshare_path(&vault, &local_state.machine_id) else {
        return Ok(None);
    };
    let (raw, meta) = if allow_explicit_trust {
        let raw = if path.is_file() {
            fs::read_to_string(&path).map_err(io_err)?
        } else {
            match pair_remote::read_remote_keyshare(&vault, &local_state.machine_id) {
                Some(remote_raw) => remote_raw,
                None => return Ok(None),
            }
        };
        (raw, meta(paths, local_key_fingerprint)?)
    } else {
        let rel = format!(".axrel/keyshares/{}.bin", local_state.machine_id);
        let Some(head_raw) = read_head_file_utf8(&vault, &rel) else {
            return Ok(None);
        };
        crate::sync::verify::verify_single_commit(paths, "HEAD")?;
        let head_meta_raw = read_head_file_utf8(&vault, ".axrel/vault.toml").ok_or_else(|| {
            SyncError::new(
                "pair_keyshare_invalid",
                "Verified HEAD commit is missing .axrel/vault.toml",
                "Run Sync now or import key backup in Settings",
            )
        })?;
        let head_meta = toml::from_str::<state::VaultMeta>(&head_meta_raw).map_err(|err| {
            SyncError::new(
                "pair_keyshare_invalid",
                format!("Verified HEAD vault.toml is invalid: {err}"),
                "Inspect remote vault history before retrying",
            )
        })?;
        (head_raw, head_meta)
    };
    let keyshare: KeyshareFile = serde_json::from_str(&raw).map_err(|err| {
        SyncError::new(
            "pair_keyshare_invalid",
            format!("Vault keyshare is malformed: {err}"),
            "Ask the other Mac to approve pairing again",
        )
    })?;
    if keyshare.machine_id != local_state.machine_id || keyshare.request_id != keyshare.machine_id {
        return Err(SyncError::new(
            "pair_keyshare_mismatch",
            "Vault keyshare is addressed to a different machine",
            "Refresh the Sync page",
        ));
    }
    if keyshare.vault_id != meta.vault_id {
        return Err(SyncError::new(
            "vault_id_mismatch",
            "Vault keyshare belongs to a different vault",
            "Refresh the Sync page",
        ));
    }
    if keyshare.from_machine == local_state.machine_id {
        return Err(SyncError::new(
            "pair_keyshare_invalid",
            "Vault keyshare claims to come from this same machine",
            "Ask the other Mac to approve pairing again",
        ));
    }
    if let Some(wanted_sender) = expected_from_machine
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && keyshare.from_machine != wanted_sender
    {
        return Err(SyncError::new(
            "pair_keyshare_mismatch",
            "Pairing keyshare sender does not match the confirmed approving Mac",
            "Verify the approving Mac and retry pairing",
        ));
    }
    let sender = if allow_explicit_trust {
        resolve_explicit_sender(&vault, paths, &keyshare.from_machine)?
    } else {
        verified_sender(&vault, paths, &keyshare.from_machine)?
    };
    let expected_code = sas_code(
        &meta.vault_id,
        &keyshare.from_machine,
        &sender.device_pubkey,
        &sender.pairing_pubkey,
        &keyshare.machine_id,
        &identity.pubkey_openssh,
        &identity.pairing_pubkey_b64,
    );
    if keyshare.code.trim() != expected_code
        || expected_sas_code
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .is_some_and(|confirmed| confirmed != expected_code)
    {
        return Err(SyncError::new(
            "pair_code_mismatch",
            "Pairing keyshare code does not match the locally computed SAS",
            "Verify the six-digit code on both Macs and approve pairing again",
        ));
    }
    let info = pair_aad(
        &meta.vault_id,
        &keyshare.from_machine,
        &sender.device_pubkey,
        &sender.pairing_pubkey,
        &keyshare.machine_id,
        &identity.pubkey_openssh,
        &identity.pairing_pubkey_b64,
    );
    let key = open_with(
        identity.pairing_seed_bytes(),
        &sender.pairing_pubkey,
        &keyshare.encapped_key,
        &keyshare.ciphertext,
        &info,
    )?;
    let fingerprint = axrel_domain::master_key_fingerprint(&*key);
    if fingerprint != meta.key_fingerprint || keyshare.fingerprint != meta.key_fingerprint {
        return Err(SyncError::new(
            "pair_key_fingerprint_mismatch",
            "Keyshare fingerprint does not match this vault",
            "Ask the other Mac to approve pairing again",
        ));
    }
    if fingerprint == local_key_fingerprint {
        return Ok(None);
    }
    if trust::is_fingerprint_retired(paths, &fingerprint)? {
        return Err(SyncError::new(
            "pair_keyshare_replayed",
            "Keyshare refers to a master key fingerprint that was already retired on this Mac",
            "Ask a trusted peer to rotate/re-seal a fresh keyshare or inspect remote history",
        ));
    }
    if allow_explicit_trust {
        trust::trust_machine_with_pairing(
            paths,
            &keyshare.from_machine,
            &sender.device_pubkey,
            Some(&sender.pairing_pubkey),
        )?;
    }
    Ok(Some((key, fingerprint)))
}

/// Remove this Mac's consumed keyshare and any stale local request file.
pub fn cleanup_own_files(paths: &AxrelPaths) -> Result<bool, SyncError> {
    let vault = paths.vault_dir();
    let local_state = state::load_state(paths);
    let mut removed = false;
    if let Some(path) = keyshare_path(&vault, &local_state.machine_id)
        && path.is_file()
    {
        fs::remove_file(&path).map_err(io_err)?;
        removed = true;
    }
    if let Some(path) = request_path(&vault, &local_state.machine_id)
        && path.is_file()
    {
        fs::remove_file(&path).map_err(io_err)?;
        removed = true;
    }
    Ok(removed)
}
