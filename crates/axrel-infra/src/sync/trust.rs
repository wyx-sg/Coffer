//! Local trusted-machine registry (`local/sync/trusted.toml`, never synced),
//! integrity-protected by an HMAC sidecar (`local/sync/trusted.mac`) derived from `K_seal_v2`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use axrel_domain::{KeySet, seal_bytes, verify_seal};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::paths::AxrelPaths;
use crate::sync::SyncError;
use crate::sync::fs_util;
use crate::sync::identity::ssh_pubkey_fingerprint;

pub(crate) const TRUSTED_SEAL_PURPOSE: &str = "axrel-sync-trusted/v1";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TrustedFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    machines: BTreeMap<String, String>,
    #[serde(default)]
    pairing_keys: BTreeMap<String, String>,
    #[serde(default)]
    retired_fingerprints: Vec<String>,
}

fn default_version() -> u32 {
    1
}

fn io_err(err: impl std::fmt::Display) -> SyncError {
    SyncError::new(
        "sync_trust_failed",
        err.to_string(),
        "Check permissions on ~/.axrel/local/sync",
    )
}

fn tampered_err(detail: &str) -> SyncError {
    SyncError::new(
        "sync_trust_tampered",
        format!("Local trusted-machine registry failed integrity verification ({detail})"),
        "Inspect ~/.axrel/local/sync/trusted.toml and re-pair devices in Axrel.app",
    )
}

#[must_use]
pub fn sync_trusted_mac_path(paths: &AxrelPaths) -> PathBuf {
    paths.sync_dir().join("trusted.mac")
}

fn seal_key_if_present(paths: &AxrelPaths) -> Result<Option<KeySet>, SyncError> {
    match crate::master_key::try_load_existing_master_key_result(paths) {
        Ok(Some(key)) => KeySet::derive(key.as_slice()).map(Some).map_err(io_err),
        Ok(None) => Ok(None),
        Err(err) => Err(tampered_err(&format!("master key unavailable: {err}"))),
    }
}

fn verify_mac_with_key(paths: &AxrelPaths, raw: &str, keys: &KeySet) -> Result<(), SyncError> {
    let mac_raw = fs::read_to_string(sync_trusted_mac_path(paths))
        .map_err(|_| tampered_err("missing trusted.mac seal"))?;
    let tag = URL_SAFE_NO_PAD
        .decode(mac_raw.trim().as_bytes())
        .map_err(|_| tampered_err("malformed trusted.mac seal"))?;
    verify_seal(keys, TRUSTED_SEAL_PURPOSE, raw.as_bytes(), &tag)
        .map_err(|_| tampered_err("HMAC mismatch"))
}

fn write_mac_with_key(paths: &AxrelPaths, raw: &str, keys: &KeySet) -> Result<(), SyncError> {
    let tag = seal_bytes(keys, TRUSTED_SEAL_PURPOSE, raw.as_bytes()).map_err(io_err)?;
    let encoded = format!("{}\n", URL_SAFE_NO_PAD.encode(tag));
    fs_util::atomic_write_string(&sync_trusted_mac_path(paths), &encoded, Some(0o600))
        .map_err(io_err)
}

fn read_file_verified(paths: &AxrelPaths) -> Result<TrustedFile, SyncError> {
    let path = paths.sync_trusted_path();
    if !path.exists() {
        if sync_trusted_mac_path(paths).exists() {
            return Err(tampered_err(
                "trusted.toml missing while trusted.mac exists",
            ));
        }
        return Ok(TrustedFile {
            version: 1,
            machines: BTreeMap::new(),
            pairing_keys: BTreeMap::new(),
            retired_fingerprints: Vec::new(),
        });
    }
    let raw = fs::read_to_string(&path).map_err(io_err)?;
    match seal_key_if_present(paths)? {
        Some(keys) => verify_mac_with_key(paths, &raw, &keys)?,
        None if sync_trusted_mac_path(paths).exists()
            || !cfg!(any(debug_assertions, feature = "e2e")) =>
        {
            return Err(tampered_err(
                "seal key unavailable for trusted.toml verification",
            ));
        }
        None => {}
    }
    toml::from_str::<TrustedFile>(&raw).map_err(|err| tampered_err(&err.to_string()))
}

fn write_file(paths: &AxrelPaths, file: &TrustedFile) -> Result<(), SyncError> {
    fs::create_dir_all(paths.sync_dir()).map_err(io_err)?;
    let text = toml::to_string_pretty(file).map_err(io_err)?;
    fs_util::atomic_write_string(&paths.sync_trusted_path(), &text, Some(0o600)).map_err(io_err)?;
    if let Some(keys) = seal_key_if_present(paths)? {
        write_mac_with_key(paths, &text, &keys)?;
    }
    Ok(())
}

/// Load locally trusted machine keys, failing closed if `trusted.toml` or its HMAC
/// seal was tampered with or deleted.
pub fn load_machines_verified(paths: &AxrelPaths) -> Result<BTreeMap<String, String>, SyncError> {
    Ok(read_file_verified(paths)?.machines)
}

/// Check whether a master-key fingerprint was previously retired/rotated on this machine.
pub fn is_fingerprint_retired(paths: &AxrelPaths, fp: &str) -> Result<bool, SyncError> {
    let file = read_file_verified(paths)?;
    Ok(file.retired_fingerprints.iter().any(|item| item == fp))
}

/// Persist a retired master-key fingerprint into HMAC-sealed `trusted.toml` to block rollback replay.
pub fn record_retired_fingerprint(paths: &AxrelPaths, fp: &str) -> Result<(), SyncError> {
    let trimmed = fp.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let mut file = read_file_verified(paths)?;
    if !file.retired_fingerprints.iter().any(|item| item == trimmed) {
        file.retired_fingerprints.push(trimmed.to_owned());
        if file.retired_fingerprints.len() > 256 {
            let excess = file.retired_fingerprints.len() - 256;
            file.retired_fingerprints.drain(0..excess);
        }
        write_file(paths, &file)?;
    }
    Ok(())
}

/// Variant of [`record_retired_fingerprint`] that verifies and seals `trusted.toml`
/// with an explicitly supplied active master key (used during rotation recovery).
pub fn record_retired_fingerprint_with_key(
    paths: &AxrelPaths,
    fp: &str,
    active_master_key: &[u8; 32],
) -> Result<(), SyncError> {
    let trimmed = fp.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let keys = KeySet::derive(active_master_key).map_err(io_err)?;
    let path = paths.sync_trusted_path();
    let mut file = if !path.exists() {
        if sync_trusted_mac_path(paths).exists() {
            return Err(tampered_err(
                "trusted.toml missing while trusted.mac exists",
            ));
        }
        TrustedFile {
            version: 1,
            machines: BTreeMap::new(),
            pairing_keys: BTreeMap::new(),
            retired_fingerprints: Vec::new(),
        }
    } else {
        let raw = fs::read_to_string(&path).map_err(io_err)?;
        verify_mac_with_key(paths, &raw, &keys)?;
        toml::from_str::<TrustedFile>(&raw).map_err(|err| tampered_err(&err.to_string()))?
    };
    if !file.retired_fingerprints.iter().any(|item| item == trimmed) {
        file.retired_fingerprints.push(trimmed.to_owned());
        if file.retired_fingerprints.len() > 256 {
            let excess = file.retired_fingerprints.len() - 256;
            file.retired_fingerprints.drain(0..excess);
        }
        fs::create_dir_all(paths.sync_dir()).map_err(io_err)?;
        let text = toml::to_string_pretty(&file).map_err(io_err)?;
        fs_util::atomic_write_string(&path, &text, Some(0o600)).map_err(io_err)?;
        write_mac_with_key(paths, &text, &keys)?;
    }
    Ok(())
}

/// Load HMAC-sealed peer HPKE `pairing_pubkey` values alongside trusted device keys.
pub fn load_pairing_keys_verified(
    paths: &AxrelPaths,
) -> Result<BTreeMap<String, String>, SyncError> {
    Ok(read_file_verified(paths)?.pairing_keys)
}

#[must_use]
pub fn load_machines(paths: &AxrelPaths) -> BTreeMap<String, String> {
    load_machines_verified(paths).unwrap_or_default()
}

/// Re-seal `local/sync/trusted.mac` from `old_key` to `new_key` (used by `.cfk` key import).
pub fn reseal_trusted_with_master_keys(
    paths: &AxrelPaths,
    old_key: &[u8; 32],
    new_key: &[u8; 32],
) -> Result<(), SyncError> {
    let old_keys = KeySet::derive(old_key).map_err(io_err)?;
    let new_keys = KeySet::derive(new_key).map_err(io_err)?;
    reseal_trusted_file_if_needed(paths, &old_keys, &new_keys)
}

/// Re-seal `local/sync/trusted.mac` during master-key rotation (strict: must verify under `old_keys`).
pub(crate) fn reseal_trusted_file(
    paths: &AxrelPaths,
    old_keys: &KeySet,
    new_keys: &KeySet,
) -> Result<(), SyncError> {
    let path = paths.sync_trusted_path();
    if !path.exists() {
        return Ok(());
    }
    let raw = fs::read_to_string(&path).map_err(io_err)?;
    verify_mac_with_key(paths, &raw, old_keys)?;
    write_mac_with_key(paths, &raw, new_keys)
}

/// Idempotent variant used during rotation crash recovery.
pub(crate) fn reseal_trusted_file_if_needed(
    paths: &AxrelPaths,
    old_keys: &KeySet,
    new_keys: &KeySet,
) -> Result<(), SyncError> {
    let path = paths.sync_trusted_path();
    if !path.exists() {
        return Ok(());
    }
    let raw = fs::read_to_string(&path).map_err(io_err)?;
    if verify_mac_with_key(paths, &raw, new_keys).is_ok() {
        return Ok(());
    }
    verify_mac_with_key(paths, &raw, old_keys)?;
    write_mac_with_key(paths, &raw, new_keys)
}

pub fn ensure_self(
    paths: &AxrelPaths,
    machine_id: &str,
    pubkey_openssh: &str,
) -> Result<(), SyncError> {
    let mut file = read_file_verified(paths)?;
    if file.machines.get(machine_id).map(String::as_str) != Some(pubkey_openssh) {
        file.machines
            .insert(machine_id.to_owned(), pubkey_openssh.to_owned());
        write_file(paths, &file)?;
    }
    Ok(())
}

pub fn trust_machine(
    paths: &AxrelPaths,
    machine_id: &str,
    pubkey_openssh: &str,
) -> Result<(), SyncError> {
    trust_machine_with_pairing(paths, machine_id, pubkey_openssh, None)
}

pub fn trust_machine_with_pairing(
    paths: &AxrelPaths,
    machine_id: &str,
    pubkey_openssh: &str,
    pairing_pubkey: Option<&str>,
) -> Result<(), SyncError> {
    let pubkey = pubkey_openssh.trim();
    if machine_id.trim().is_empty() || ssh_pubkey_fingerprint(pubkey).is_none() {
        return Err(SyncError::new(
            "invalid_device_pubkey",
            "Device public key is missing or malformed",
            "Refresh the Sync page and retry pairing",
        ));
    }
    let mut file = read_file_verified(paths)?;
    let mut changed = false;
    if file.machines.get(machine_id).map(String::as_str) != Some(pubkey) {
        file.machines
            .insert(machine_id.to_owned(), pubkey.to_owned());
        changed = true;
    }
    if let Some(pair_key) = pairing_pubkey.map(str::trim).filter(|k| !k.is_empty())
        && file.pairing_keys.get(machine_id).map(String::as_str) != Some(pair_key)
    {
        file.pairing_keys
            .insert(machine_id.to_owned(), pair_key.to_owned());
        changed = true;
    }
    if changed {
        write_file(paths, &file)?;
    }
    Ok(())
}

pub fn untrust_machine(paths: &AxrelPaths, machine_id: &str) -> Result<(), SyncError> {
    let mut file = read_file_verified(paths)?;
    let removed_dev = file.machines.remove(machine_id).is_some();
    let removed_pair = file.pairing_keys.remove(machine_id).is_some();
    if removed_dev || removed_pair {
        write_file(paths, &file)?;
    }
    Ok(())
}

/// Write an `allowed_signers` file for `git log %G?` verification, using ONLY
/// keys from the local trusted registry.
pub fn write_allowed_signers(
    paths: &AxrelPaths,
    trusted: &BTreeMap<String, String>,
) -> Result<std::path::PathBuf, SyncError> {
    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    for pubkey in trusted.values() {
        let Some((key_type, key_data)) = key_pair(pubkey) else {
            continue;
        };
        let line = format!("axrel@local {key_type} {key_data}");
        lines.insert(line.clone(), line);
    }
    let path = paths.sync_dir().join("allowed_signers");
    fs::create_dir_all(paths.sync_dir()).map_err(io_err)?;
    let content = lines.into_values().collect::<Vec<_>>().join("\n");
    fs_util::atomic_write_string(&path, &content, Some(0o600)).map_err(io_err)?;
    Ok(path)
}

fn key_pair(pubkey: &str) -> Option<(&str, &str)> {
    let mut parts = pubkey.split_whitespace();
    let key_type = parts.next()?;
    let key_data = parts.next()?;
    (key_type == "ssh-ed25519" && !key_data.is_empty()).then_some((key_type, key_data))
}

#[cfg(test)]
#[path = "trust_tests.rs"]
mod tests;
