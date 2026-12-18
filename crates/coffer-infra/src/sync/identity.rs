//! Per-machine device identity: Ed25519 SSH signing key + X25519 pairing key.
//!
//! The 32-byte seed is stored under `local/sync/device.seed` (0600, never synced);
//! the OpenSSH private key used by `git -S` is rendered deterministically from it.

use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use ed25519_dalek::SigningKey;
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::paths::CofferPaths;
use crate::sync::git;

use super::SyncError;

const SEED_FILE: &str = "device.seed";
const SIGNING_KEY_FILE: &str = "device_signing_key";

#[derive(Debug, Clone)]
pub struct DeviceIdentity {
    seed: Zeroizing<[u8; 32]>,
    pub pubkey_openssh: String,
    pub signing_key_path: PathBuf,
    pub pairing_pubkey_b64: String,
}

impl DeviceIdentity {
    #[must_use]
    pub fn seed_bytes(&self) -> &[u8; 32] {
        &self.seed
    }
}

fn io_err(err: impl std::fmt::Display, next: &str) -> SyncError {
    SyncError::new("sync_device_key_failed", err.to_string(), next)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| io_err(err, "Check permissions on ~/.coffer/local/sync"))?;
    }
    fs::write(path, bytes)
        .map_err(|err| io_err(err, "Check permissions on ~/.coffer/local/sync"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn ssh_string(out: &mut Vec<u8>, data: &[u8]) {
    let len = u32::try_from(data.len()).unwrap_or(u32::MAX);
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(data);
}

fn openssh_pubkey_blob(pub_bytes: &[u8; 32]) -> Vec<u8> {
    let mut blob = Vec::new();
    ssh_string(&mut blob, b"ssh-ed25519");
    ssh_string(&mut blob, pub_bytes);
    blob
}

fn openssh_public_key(pub_bytes: &[u8; 32]) -> String {
    let blob = openssh_pubkey_blob(pub_bytes);
    format!(
        "ssh-ed25519 {}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(blob)
    )
}

fn openssh_private_key(seed: &[u8; 32], pub_bytes: &[u8; 32]) -> Result<String, SyncError> {
    let mut key = b"openssh-key-v1\0".to_vec();
    ssh_string(&mut key, b"none");
    ssh_string(&mut key, b"none");
    ssh_string(&mut key, b"");
    key.extend_from_slice(&1u32.to_be_bytes());
    let pub_blob = openssh_pubkey_blob(pub_bytes);
    ssh_string(&mut key, &pub_blob);
    let mut private = Vec::new();
    let mut check = [0u8; 4];
    rand::rngs::OsRng
        .try_fill_bytes(&mut check)
        .map_err(|err| io_err(err, "Retry generating the device key"))?;
    private.extend_from_slice(&check);
    private.extend_from_slice(&check);
    ssh_string(&mut private, b"ssh-ed25519");
    ssh_string(&mut private, pub_bytes);
    let mut secret_blob = Vec::with_capacity(64);
    secret_blob.extend_from_slice(seed);
    secret_blob.extend_from_slice(pub_bytes);
    ssh_string(&mut private, &secret_blob);
    ssh_string(&mut private, b"coffer");
    let mut pad: u8 = 1;
    while private.len() % 8 != 0 {
        private.push(pad);
        pad = pad.wrapping_add(1);
    }
    ssh_string(&mut key, &private);
    let encoded = base64::engine::general_purpose::STANDARD.encode(&key);
    let mut out = String::from("-----BEGIN OPENSSH PRIVATE KEY-----\n");
    for chunk in encoded.as_bytes().chunks(70) {
        if let Ok(text) = std::str::from_utf8(chunk) {
            out.push_str(text);
            out.push('\n');
        }
    }
    out.push_str("-----END OPENSSH PRIVATE KEY-----\n");
    Ok(out)
}

fn read_or_create_seed(path: &Path) -> Result<Zeroizing<[u8; 32]>, SyncError> {
    if let Ok(raw) = fs::read_to_string(path) {
        if let Ok(seed) = crate::master_key::decode_hex_key(&raw) {
            return Ok(seed);
        }
    }
    let mut seed = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng
        .try_fill_bytes(seed.as_mut())
        .map_err(|err| io_err(err, "Retry generating the device key"))?;
    let hex = crate::master_key::encode_hex_key(&seed);
    write_private(path, hex.as_bytes())?;
    Ok(seed)
}

pub fn ensure_identity(paths: &CofferPaths) -> Result<DeviceIdentity, SyncError> {
    let dir = paths.sync_dir();
    fs::create_dir_all(&dir)
        .map_err(|err| io_err(err, "Check permissions on ~/.coffer/local/sync"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let seed = read_or_create_seed(&dir.join(SEED_FILE))?;
    let signing = SigningKey::from_bytes(&seed);
    let verifying = signing.verifying_key();
    let pub_bytes = verifying.to_bytes();
    let pubkey_openssh = openssh_public_key(&pub_bytes);
    let signing_key_path = dir.join(SIGNING_KEY_FILE);
    let private = openssh_private_key(&seed, &pub_bytes)?;
    let existing = fs::read_to_string(&signing_key_path).unwrap_or_default();
    if existing != private {
        write_private(&signing_key_path, private.as_bytes())?;
    }
    let pairing_secret = x25519_dalek::StaticSecret::from(*seed);
    let pairing_public = x25519_dalek::PublicKey::from(&pairing_secret);
    let pairing_pubkey_b64 =
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(pairing_public.as_bytes());
    Ok(DeviceIdentity {
        seed,
        pubkey_openssh,
        signing_key_path,
        pairing_pubkey_b64,
    })
}

/// Ensure this Mac's descriptor exists and carries its current device keys.
pub fn ensure_self_machine(
    paths: &CofferPaths,
    local_state: &mut super::state::SyncLocalState,
    local_key_fingerprint: &str,
) -> Result<super::state::MachineFile, String> {
    let machine_id = super::state::ensure_machine_id(paths, local_state);
    let identity = ensure_identity(paths).map_err(|err| err.message)?;
    let vault = paths.vault_dir();
    let existing = super::state::read_machine(&vault, &machine_id);
    let mut machine = existing
        .clone()
        .unwrap_or_else(|| super::state::MachineFile {
            machine_id: machine_id.clone(),
            name: super::state::default_machine_name(),
            platform: super::state::platform_string(),
            coffer_version: env!("CARGO_PKG_VERSION").to_owned(),
            key_fingerprint: local_key_fingerprint.to_owned(),
            last_sync_at: 0,
            device_pubkey: String::new(),
            pairing_pubkey: String::new(),
        });
    let changed = existing.is_none()
        || machine.device_pubkey != identity.pubkey_openssh
        || machine.pairing_pubkey != identity.pairing_pubkey_b64;
    machine.device_pubkey = identity.pubkey_openssh;
    machine.pairing_pubkey = identity.pairing_pubkey_b64;
    if changed {
        super::state::write_machine(&vault, &machine)?;
    }
    Ok(machine)
}

/// Ensure identity, git signing config and self trust entry are ready.
pub fn prepare_signing(
    paths: &CofferPaths,
    vault: &Path,
    machine_id: &str,
) -> Result<(), SyncError> {
    let identity = ensure_identity(paths)?;
    configure_git_signing(vault, &identity)?;
    super::trust::ensure_self(paths, machine_id, &identity.pubkey_openssh)
}

/// Configure repo-local SSH commit signing with the device key.
pub fn configure_git_signing(vault: &Path, identity: &DeviceIdentity) -> Result<(), SyncError> {
    let key_path = identity
        .signing_key_path
        .canonicalize()
        .unwrap_or_else(|_| identity.signing_key_path.clone());
    let key_text = key_path.to_string_lossy().into_owned();
    for (name, value) in [
        ("gpg.format", "ssh"),
        ("user.signingkey", key_text.as_str()),
        ("commit.gpgsign", "true"),
    ] {
        git::run_ok(vault, &["config", name, value]).map_err(|err| {
            SyncError::new(
                "sync_git_signing_failed",
                err.message(),
                "Check the vault Git configuration and device key permissions",
            )
        })?;
    }
    Ok(())
}

/// Compute the SHA256 fingerprint (`SHA256:…`) of an `ssh-ed25519` public key.
#[must_use]
pub fn ssh_pubkey_fingerprint(pubkey: &str) -> Option<String> {
    let mut parts = pubkey.split_whitespace();
    let key_type = parts.next()?;
    let key_data = parts.next()?;
    if key_type != "ssh-ed25519" {
        return None;
    }
    let blob = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(key_data)
        .ok()?;
    let digest = Sha256::digest(&blob);
    Some(format!(
        "SHA256:{}",
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(digest)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_key_fingerprint_matches_ssh_format() {
        let identity = ensure_identity(&CofferPaths::new(
            std::env::temp_dir().join(format!("coffer-ident-test-{}", std::process::id())),
        ))
        .unwrap();
        assert!(identity.pubkey_openssh.starts_with("ssh-ed25519 "));
        let fp = ssh_pubkey_fingerprint(&identity.pubkey_openssh).unwrap();
        assert!(fp.starts_with("SHA256:"));
        let _ = fs::remove_dir_all(
            std::env::temp_dir().join(format!("coffer-ident-test-{}", std::process::id())),
        );
    }
}
