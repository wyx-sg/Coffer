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
pub(crate) const SERVER_INFO_PREFIX: &str = "coffer-sync-pair-v2";

type Kem = X25519HkdfSha256;
type Kdf = HkdfSha256;
type Aead = ChaCha20Poly1305;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PairRequestFile {
    #[serde(default = "default_version")]
    pub(crate) version: u32,
    pub(crate) machine_id: String,
    pub(crate) name: String,
    #[serde(default)]
    pub(crate) device_pubkey: String,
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

fn sorted_parties(
    machine_a: &str,
    device_a: &str,
    pairing_a: &str,
    machine_b: &str,
    device_b: &str,
    pairing_b: &str,
) -> [(String, String, String); 2] {
    let mut pairs = [
        (
            machine_a.to_owned(),
            device_a.trim().to_owned(),
            pairing_a.trim().to_owned(),
        ),
        (
            machine_b.to_owned(),
            device_b.trim().to_owned(),
            pairing_b.trim().to_owned(),
        ),
    ];
    pairs.sort();
    pairs
}

/// Deterministic six-digit SAS code binding vault id, both machine ids, both
/// device public keys and both pairing public keys.
#[must_use]
pub fn sas_code(
    vault_id: &str,
    machine_a: &str,
    device_a: &str,
    pairing_a: &str,
    machine_b: &str,
    device_b: &str,
    pairing_b: &str,
) -> String {
    let pairs = sorted_parties(
        machine_a, device_a, pairing_a, machine_b, device_b, pairing_b,
    );
    let mut hasher = Sha256::new();
    hasher.update(b"coffer/pair-sas/v2|");
    hasher.update(vault_id.as_bytes());
    for (id, device, pairing) in &pairs {
        hasher.update(b"|");
        hasher.update(id.as_bytes());
        hasher.update(b":");
        hasher.update(device.as_bytes());
        hasher.update(b":");
        hasher.update(pairing.as_bytes());
    }
    let digest = hasher.finalize();
    let n = digest
        .iter()
        .take(4)
        .fold(0u32, |acc, byte| (acc << 8) | u32::from(*byte));
    format!("{:06}", n % 1_000_000)
}

/// HPKE `info`/AAD bytes binding both machine ids, both device public keys and
/// both pairing public keys.
#[must_use]
pub(crate) fn pair_aad(
    vault_id: &str,
    machine_a: &str,
    device_a: &str,
    pairing_a: &str,
    machine_b: &str,
    device_b: &str,
    pairing_b: &str,
) -> Vec<u8> {
    let pairs = sorted_parties(
        machine_a, device_a, pairing_a, machine_b, device_b, pairing_b,
    );
    let mut out = format!("{SERVER_INFO_PREFIX}|{vault_id}").into_bytes();
    for (id, device, pairing) in &pairs {
        out.extend_from_slice(b"|");
        out.extend_from_slice(id.as_bytes());
        out.extend_from_slice(b":");
        out.extend_from_slice(device.as_bytes());
        out.extend_from_slice(b":");
        out.extend_from_slice(pairing.as_bytes());
    }
    out
}

fn sender_keypair(
    seed: &[u8; 32],
) -> Result<(<Kem as KemTrait>::PrivateKey, <Kem as KemTrait>::PublicKey), SyncError> {
    let private = <Kem as KemTrait>::PrivateKey::from_bytes(seed).map_err(|err| {
        SyncError::new(
            "pair_seal_failed",
            format!("Device pairing key is invalid: {err}"),
            "Retry pairing",
        )
    })?;
    let public = Kem::sk_to_pk(&private);
    Ok((private, public))
}

fn decode_pubkey(
    raw: &str,
    error_code: &'static str,
) -> Result<<Kem as KemTrait>::PublicKey, SyncError> {
    let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(raw.trim())
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(raw.trim()))
        .map_err(|_| {
            SyncError::new(
                error_code,
                "Pairing public key is invalid base64",
                "Ask the other Mac to refresh its pairing material",
            )
        })?;
    <Kem as KemTrait>::PublicKey::from_bytes(&bytes).map_err(|err| {
        SyncError::new(
            error_code,
            format!("Pairing public key is invalid: {err}"),
            "Ask the other Mac to refresh its pairing material",
        )
    })
}

pub(crate) fn seal_for(
    sender_seed: &[u8; 32],
    recipient_pubkey_b64: &str,
    master_key: &[u8; 32],
    info: &[u8],
) -> Result<(String, String), SyncError> {
    let sender = sender_keypair(sender_seed)?;
    let recipient = decode_pubkey(recipient_pubkey_b64, "invalid_device_pubkey")?;
    let mut rng = rand::rngs::OsRng;
    let (encapped, ciphertext) = single_shot_seal::<Aead, Kdf, Kem, _>(
        &OpModeS::<Kem>::Auth(sender),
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
    sender_pubkey_b64: &str,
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
    let sender_pub = decode_pubkey(sender_pubkey_b64, "pair_open_failed")?;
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
        &OpModeR::<Kem>::Auth(sender_pub),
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
