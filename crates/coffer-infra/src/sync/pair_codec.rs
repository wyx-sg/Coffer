//! Shared types and codecs for six-digit SAS pairing and HPKE keyshares.

use std::path::{Path, PathBuf};

use base64::Engine as _;
use hpke::aead::ChaCha20Poly1305;
use hpke::kdf::HkdfSha256;
use hpke::kem::X25519HkdfSha256;
use hpke::{
    Deserializable, Kem as KemTrait, OpModeR, OpModeS, Serializable, single_shot_open,
    single_shot_seal,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::paths::CofferPaths;
use crate::sync::SyncError;
use crate::sync::state::{self, VaultMeta};

pub(crate) const VERSION: u32 = 1;
pub(crate) const SERVER_INFO_PREFIX: &str = "coffer-sync-pair-v1";

type Kem = X25519HkdfSha256;
type Kdf = HkdfSha256;
type Aead = ChaCha20Poly1305;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PairRequestFile {
    #[serde(default = "default_version")]
    pub(crate) version: u32,
    pub(crate) machine_id: String,
    pub(crate) name: String,
    pub(crate) pairing_pubkey: String,
    pub(crate) vault_id: String,
    #[serde(default)]
    pub(crate) created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct KeyshareFile {
    #[serde(default = "default_version")]
    pub(crate) version: u32,
    pub(crate) request_id: String,
    pub(crate) machine_id: String,
    pub(crate) vault_id: String,
    pub(crate) fingerprint: String,
    pub(crate) from_machine: String,
    pub(crate) code: String,
    pub(crate) encapped_key: String,
    pub(crate) ciphertext: String,
}

pub(crate) fn default_version() -> u32 {
    VERSION
}

pub(crate) fn io_err(err: impl std::fmt::Display) -> SyncError {
    SyncError::new(
        "sync_io_failed",
        err.to_string(),
        "Check permissions on ~/.coffer/vault/.coffer",
    )
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

pub(crate) fn keyshares_dir(vault: &Path) -> PathBuf {
    vault.join(".coffer").join("keyshares")
}

pub(crate) fn request_path(vault: &Path, machine_id: &str) -> Option<PathBuf> {
    valid_id(machine_id).then(|| keyshares_dir(vault).join(format!("{machine_id}.request.json")))
}

pub(crate) fn keyshare_path(vault: &Path, machine_id: &str) -> Option<PathBuf> {
    valid_id(machine_id).then(|| keyshares_dir(vault).join(format!("{machine_id}.bin")))
}

/// Deterministic six-digit SAS code for a pair of machines in a vault.
#[must_use]
pub fn sas_code(
    vault_id: &str,
    machine_a: &str,
    pubkey_a: &str,
    machine_b: &str,
    pubkey_b: &str,
) -> String {
    let mut pairs = [
        (machine_a.to_owned(), pubkey_a.trim().to_owned()),
        (machine_b.to_owned(), pubkey_b.trim().to_owned()),
    ];
    pairs.sort();
    let mut hasher = Sha256::new();
    hasher.update(b"coffer/pair-sas/v1|");
    hasher.update(vault_id.as_bytes());
    for (id, key) in &pairs {
        hasher.update(b"|");
        hasher.update(id.as_bytes());
        hasher.update(b":");
        hasher.update(key.as_bytes());
    }
    let digest = hasher.finalize();
    let n = digest
        .iter()
        .take(4)
        .fold(0u32, |acc, byte| (acc << 8) | u32::from(*byte));
    format!("{:06}", n % 1_000_000)
}

pub(crate) fn seal_for(
    recipient_pubkey_b64: &str,
    master_key: &[u8; 32],
    info: &[u8],
) -> Result<(String, String), SyncError> {
    let pub_bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(recipient_pubkey_b64.trim())
        .map_err(|_| {
            SyncError::new(
                "invalid_device_pubkey",
                "Pairing public key is invalid base64",
                "Ask the other Mac to refresh its request",
            )
        })?;
    let recipient = <Kem as KemTrait>::PublicKey::from_bytes(&pub_bytes).map_err(|err| {
        SyncError::new(
            "invalid_device_pubkey",
            format!("Pairing public key is invalid: {err}"),
            "Ask the other Mac to refresh its request",
        )
    })?;
    let mut rng = rand::rngs::OsRng;
    let (encapped, ciphertext) = single_shot_seal::<Aead, Kdf, Kem, _>(
        &OpModeS::<Kem>::Base,
        &recipient,
        info,
        master_key,
        info,
        &mut rng,
    )
    .map_err(|err| {
        SyncError::new(
            "pair_seal_failed",
            format!("Could not seal the vault key: {err}"),
            "Retry pairing",
        )
    })?;
    Ok((
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(encapped.to_bytes()),
        base64::engine::general_purpose::STANDARD.encode(ciphertext),
    ))
}

pub(crate) fn open_with(
    seed: &[u8; 32],
    encapped_b64: &str,
    ciphertext_b64: &str,
    info: &[u8],
) -> Result<Zeroizing<[u8; 32]>, SyncError> {
    let secret = <Kem as KemTrait>::PrivateKey::from_bytes(seed).map_err(|err| {
        SyncError::new(
            "pair_open_failed",
            format!("Device pairing key is invalid: {err}"),
            "Re-run pairing",
        )
    })?;
    let encapped_bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(encapped_b64.trim())
        .map_err(|_| {
            SyncError::new(
                "pair_open_failed",
                "Keyshare encapsulated key is malformed",
                "Retry pairing",
            )
        })?;
    let encapped = <Kem as KemTrait>::EncappedKey::from_bytes(&encapped_bytes).map_err(|err| {
        SyncError::new(
            "pair_open_failed",
            format!("Keyshare encapsulated key is invalid: {err}"),
            "Retry pairing",
        )
    })?;
    let ciphertext = base64::engine::general_purpose::STANDARD
        .decode(ciphertext_b64.trim())
        .map_err(|_| {
            SyncError::new(
                "pair_open_failed",
                "Keyshare ciphertext is malformed",
                "Retry pairing",
            )
        })?;
    let plain = single_shot_open::<Aead, Kdf, Kem>(
        &OpModeR::<Kem>::Base,
        &secret,
        &encapped,
        info,
        &ciphertext,
        info,
    )
    .map_err(|err| {
        SyncError::new(
            "pair_open_failed",
            format!("Could not open the vault keyshare: {err}"),
            "Check that this is the target Mac and retry pairing",
        )
    })?;
    let mut key = Zeroizing::new([0u8; 32]);
    if plain.len() != key.len() {
        return Err(SyncError::new(
            "pair_open_failed",
            "Keyshare plaintext has the wrong length",
            "Retry pairing",
        ));
    }
    key.copy_from_slice(&plain);
    Ok(key)
}

pub(crate) fn meta(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
) -> Result<VaultMeta, SyncError> {
    let vault = paths.vault_dir();
    state::ensure_vault_meta(&vault, local_key_fingerprint)
        .map(|(meta, _)| meta)
        .map_err(|err| {
            SyncError::new(
                "sync_vault_meta_failed",
                err,
                "Check permissions on ~/.coffer/vault/.coffer",
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sas_code_is_deterministic_and_symmetric() {
        let a = sas_code("v1", "m_a", "ssh-ed25519 AAA", "m_b", "ssh-ed25519 BBB");
        let b = sas_code("v1", "m_b", "ssh-ed25519 BBB", "m_a", "ssh-ed25519 AAA");
        assert_eq!(a, b);
        assert_eq!(a.len(), 6);
        assert!(a.chars().all(|c| c.is_ascii_digit()));
        assert_ne!(
            a,
            sas_code("v2", "m_a", "ssh-ed25519 AAA", "m_b", "ssh-ed25519 BBB")
        );
    }

    #[test]
    fn hpke_seal_and_open_roundtrip() {
        let seed = [7u8; 32];
        let private = <Kem as KemTrait>::PrivateKey::from_bytes(&seed).unwrap();
        let public = Kem::sk_to_pk(&private);
        let pub_b64 = base64::engine::general_purpose::STANDARD_NO_PAD.encode(public.to_bytes());
        let key = [9u8; 32];
        let (enc, ct) = seal_for(&pub_b64, &key, b"info").unwrap();
        let opened = open_with(&seed, &enc, &ct, b"info").unwrap();
        assert_eq!(&*opened, &key);
    }
}
