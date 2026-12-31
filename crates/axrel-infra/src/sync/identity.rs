//! Per-machine device identity: Ed25519 SSH signing key + Keychain-isolated X25519 pairing key.
//!
//! The 32-byte signing seed is stored under `local/sync/device.seed` (0600, never synced) for
//! Git SSH commit signing. The X25519 pairing private key is NEVER derived from `device.seed`:
//! it is stored independently in macOS Data Protection Keychain (`pairing-x25519-v1`, or
//! `local/pairing.key` in debug/e2e builds) so same-UID agents cannot open historical keyshares.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use ed25519_dalek::SigningKey;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::paths::AxrelPaths;
use crate::sync::git;

use super::SyncError;

const SEED_FILE: &str = "device.seed";
const SIGNING_KEY_FILE: &str = "device_signing_key";
const SIGNING_INFO: &[u8] = b"axrel/device-signing-key/v1";

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone)]
pub struct DeviceSigningIdentity {
    signing_seed: Zeroizing<[u8; 32]>,
    pub pubkey_openssh: String,
    pub signing_key_path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct DeviceIdentity {
    signing_seed: Zeroizing<[u8; 32]>,
    pairing_seed: Zeroizing<[u8; 32]>,
    pub pubkey_openssh: String,
    pub signing_key_path: PathBuf,
    pub pairing_pubkey_b64: String,
}

impl DeviceIdentity {
    #[must_use]
    pub fn seed_bytes(&self) -> &[u8; 32] {
        &self.signing_seed
    }

    #[must_use]
    pub fn signing_seed_bytes(&self) -> &[u8; 32] {
        &self.signing_seed
    }

    #[must_use]
    pub fn pairing_seed_bytes(&self) -> &[u8; 32] {
        &self.pairing_seed
    }
}

fn io_err(err: impl std::fmt::Display, next: &str) -> SyncError {
    SyncError::new("sync_device_key_failed", err.to_string(), next)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| io_err(err, "Check permissions on ~/.axrel/local/sync"))?;
    }
    let temp = crate::sync::fs_util::unique_temp_path(path);
    let result = (|| -> Result<(), SyncError> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&temp)
            .map_err(|err| io_err(err, "Check permissions on ~/.axrel/local/sync"))?;
        file.write_all(bytes)
            .map_err(|err| io_err(err, "Check permissions on ~/.axrel/local/sync"))?;
        let _ = file.sync_all();
        drop(file);
        fs::rename(&temp, path)
            .map_err(|err| io_err(err, "Check permissions on ~/.axrel/local/sync"))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn hkdf_sha256(ikm: &[u8], info: &[u8]) -> Result<Zeroizing<[u8; 32]>, SyncError> {
    let mut extract = <HmacSha256 as Mac>::new_from_slice(&[0u8; 32])
        .map_err(|err| io_err(err, "Retry generating the device key"))?;
    extract.update(ikm);
    let prk = extract.finalize().into_bytes();
    let mut expand = <HmacSha256 as Mac>::new_from_slice(&prk)
        .map_err(|err| io_err(err, "Retry generating the device key"))?;
    expand.update(info);
    expand.update(&[1u8]);
    let block = expand.finalize().into_bytes();
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&block);
    Ok(out)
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

fn deterministic_checkint(seed: &[u8; 32]) -> [u8; 4] {
    let mut hasher = Sha256::new();
    hasher.update(b"axrel-checkint/v1");
    hasher.update(seed);
    let digest = hasher.finalize();
    let mut check = [0u8; 4];
    for (slot, byte) in check.iter_mut().zip(digest.iter()) {
        *slot = *byte;
    }
    check
}

fn openssh_private_key(
    seed: &[u8; 32],
    pub_bytes: &[u8; 32],
) -> Result<Zeroizing<String>, SyncError> {
    let mut key = Zeroizing::new(b"openssh-key-v1\0".to_vec());
    ssh_string(&mut key, b"none");
    ssh_string(&mut key, b"none");
    ssh_string(&mut key, b"");
    key.extend_from_slice(&1u32.to_be_bytes());
    let pub_blob = openssh_pubkey_blob(pub_bytes);
    ssh_string(&mut key, &pub_blob);
    let mut private = Zeroizing::new(Vec::new());
    let check = deterministic_checkint(seed);
    private.extend_from_slice(&check);
    private.extend_from_slice(&check);
    ssh_string(&mut private, b"ssh-ed25519");
    ssh_string(&mut private, pub_bytes);
    let mut secret_blob = Zeroizing::new(Vec::with_capacity(64));
    secret_blob.extend_from_slice(seed);
    secret_blob.extend_from_slice(pub_bytes);
    ssh_string(&mut private, &secret_blob);
    ssh_string(&mut private, b"axrel");
    let mut pad: u8 = 1;
    while private.len() % 8 != 0 {
        private.push(pad);
        pad = pad.wrapping_add(1);
    }
    ssh_string(&mut key, &private);
    let encoded = Zeroizing::new(base64::engine::general_purpose::STANDARD.encode(&*key));
    let mut out = Zeroizing::new(String::from("-----BEGIN OPENSSH PRIVATE KEY-----\n"));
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
    if let Ok(raw) = fs::read_to_string(path)
        && let Ok(seed) = crate::master_key::decode_hex_key(&raw)
    {
        return Ok(seed);
    }
    let mut seed = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng
        .try_fill_bytes(seed.as_mut())
        .map_err(|err| io_err(err, "Retry generating the device key"))?;
    let hex = Zeroizing::new(crate::master_key::encode_hex_key(&seed));
    write_private(path, hex.as_bytes())?;
    Ok(seed)
}

/// Ensure only the Ed25519 Git commit signing identity (zero Keychain dependency).
pub fn ensure_signing_identity(paths: &AxrelPaths) -> Result<DeviceSigningIdentity, SyncError> {
    let dir = paths.sync_dir();
    fs::create_dir_all(&dir)
        .map_err(|err| io_err(err, "Check permissions on ~/.axrel/local/sync"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let seed = read_or_create_seed(&dir.join(SEED_FILE))?;
    let signing_seed = hkdf_sha256(&*seed, SIGNING_INFO)?;
    let signing = SigningKey::from_bytes(&signing_seed);
    let verifying = signing.verifying_key();
    let pub_bytes = verifying.to_bytes();
    let pubkey_openssh = openssh_public_key(&pub_bytes);
    let signing_key_path = dir.join(SIGNING_KEY_FILE);
    let private = openssh_private_key(&signing_seed, &pub_bytes)?;
    let existing = fs::read_to_string(&signing_key_path).unwrap_or_default();
    if existing != private.as_str() {
        write_private(&signing_key_path, private.as_bytes())?;
    }
    Ok(DeviceSigningIdentity {
        signing_seed,
        pubkey_openssh,
        signing_key_path,
    })
}

pub fn ensure_identity(paths: &AxrelPaths) -> Result<DeviceIdentity, SyncError> {
    let signing = ensure_signing_identity(paths)?;
    let pairing_seed = crate::pairing_key::load_or_init_pairing_key(paths).map_err(|err| {
        SyncError::new(
            "sync_pairing_key_failed",
            err.to_string(),
            "Run Axrel.app with Keychain access to use multi-Mac pairing",
        )
    })?;
    let pairing_secret = x25519_dalek::StaticSecret::from(*pairing_seed);
    let pairing_public = x25519_dalek::PublicKey::from(&pairing_secret);
    let pairing_pubkey_b64 =
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(pairing_public.as_bytes());
    Ok(DeviceIdentity {
        signing_seed: signing.signing_seed,
        pairing_seed,
        pubkey_openssh: signing.pubkey_openssh,
        signing_key_path: signing.signing_key_path,
        pairing_pubkey_b64,
    })
}

/// Ensure this Mac's descriptor exists and carries its current device keys.
pub fn ensure_self_machine(
    paths: &AxrelPaths,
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
            axrel_version: env!("CARGO_PKG_VERSION").to_owned(),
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

/// Ensure signing identity, git signing config and self trust entry are ready.
pub fn prepare_signing(
    paths: &AxrelPaths,
    vault: &Path,
    machine_id: &str,
) -> Result<(), SyncError> {
    let identity = ensure_signing_identity(paths)?;
    configure_git_signing_key_path(vault, &identity.signing_key_path)?;
    super::trust::ensure_self(paths, machine_id, &identity.pubkey_openssh)
}

/// Configure repo-local SSH commit signing with the device key.
pub fn configure_git_signing(vault: &Path, identity: &DeviceIdentity) -> Result<(), SyncError> {
    configure_git_signing_key_path(vault, &identity.signing_key_path)
}

/// Configure repo-local SSH commit signing from an explicit OpenSSH private key path.
pub fn configure_git_signing_key_path(
    vault: &Path,
    signing_key_path: &Path,
) -> Result<(), SyncError> {
    let key_path = signing_key_path
        .canonicalize()
        .unwrap_or_else(|_| signing_key_path.to_path_buf());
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
#[path = "identity_tests.rs"]
mod tests;
