//! Encrypted cross-machine master key backup (`.cfk` v2 JSON envelope):
//! `Argon2id` passphrase KDF + `XChaCha20-Poly1305` AEAD bound to key fingerprint.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;
use zeroize::Zeroizing;

pub const BACKUP_VERSION: u32 = 2;
pub const MIN_PASSPHRASE_LEN: usize = 8;
pub const MAX_M_COST_KIB: u32 = 262_144;
pub const MAX_T_COST: u32 = 10;
pub const MAX_P_COST: u32 = 4;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const AAD_PREFIX: &[u8] = b"coffer-master-key-backup/v2\x00";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Argon2Params {
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

impl Argon2Params {
    #[must_use]
    pub const fn production() -> Self {
        Self {
            m_cost_kib: 65_536,
            t_cost: 3,
            p_cost: 1,
        }
    }

    #[must_use]
    pub const fn lightweight_for_tests() -> Self {
        Self {
            m_cost_kib: 1_024,
            t_cost: 1,
            p_cost: 1,
        }
    }

    fn validate(&self) -> Result<(), BackupError> {
        if self.m_cost_kib == 0 || self.m_cost_kib > MAX_M_COST_KIB {
            return Err(BackupError::InvalidKdfParams(
                "m_cost_kib out of bounds".to_owned(),
            ));
        }
        if self.t_cost == 0 || self.t_cost > MAX_T_COST {
            return Err(BackupError::InvalidKdfParams(
                "t_cost out of bounds".to_owned(),
            ));
        }
        if self.p_cost == 0 || self.p_cost > MAX_P_COST {
            return Err(BackupError::InvalidKdfParams(
                "p_cost out of bounds".to_owned(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfSpec {
    pub name: String,
    pub salt_b64: String,
    pub m_cost_kib: u32,
    pub t_cost: u32,
    pub p_cost: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEnvelope {
    pub coffer_master_key_backup: u32,
    pub fingerprint: String,
    pub kdf: KdfSpec,
    pub cipher: String,
    pub nonce_b64: String,
    pub ciphertext_b64: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupPreview {
    pub file_fingerprint: String,
    pub protected: bool,
}

#[derive(Debug, Error)]
pub enum BackupError {
    #[error("passphrase must be at least {MIN_PASSPHRASE_LEN} characters")]
    WeakPassphrase,
    #[error("invalid backup envelope: {0}")]
    InvalidEnvelope(String),
    #[error("invalid KDF parameters: {0}")]
    InvalidKdfParams(String),
    #[error("unsupported backup version: {0}")]
    UnsupportedVersion(u32),
    #[error("decryption failed (wrong passphrase or corrupted backup)")]
    DecryptFailed,
    #[error("fingerprint mismatch after decryption")]
    FingerprintMismatch,
    #[error("key derivation failed: {0}")]
    Kdf(String),
}

/// First 12 hex chars of `SHA-256(master_key)`.
#[must_use]
pub fn master_key_fingerprint(master_key: &[u8]) -> String {
    let digest = Sha256::digest(master_key);
    let mut out = String::with_capacity(12);
    for byte in digest.iter().take(6) {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn aad_for(fingerprint: &str) -> Vec<u8> {
    let mut aad = Vec::with_capacity(AAD_PREFIX.len() + fingerprint.len());
    aad.extend_from_slice(AAD_PREFIX);
    aad.extend_from_slice(fingerprint.as_bytes());
    aad
}

fn aad_for_header(fingerprint: &str, kdf: &KdfSpec, cipher: &str) -> Vec<u8> {
    format!(
        "coffer-master-key-backup/v2-header\x00{fingerprint}\x00{}\x00{}\x00{}:{}:{}\x00{cipher}",
        kdf.name, kdf.salt_b64, kdf.m_cost_kib, kdf.t_cost, kdf.p_cost
    )
    .into_bytes()
}

fn derive_key(
    passphrase: &str,
    salt: &[u8],
    params: &Argon2Params,
) -> Result<Zeroizing<[u8; 32]>, BackupError> {
    params.validate()?;
    let argon_params = Params::new(params.m_cost_kib, params.t_cost, params.p_cost, Some(32))
        .map_err(|e| BackupError::Kdf(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, argon_params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut())
        .map_err(|e| BackupError::Kdf(e.to_string()))?;
    Ok(key)
}

/// Encrypt a master key into a `.cfk` JSON backup string.
pub fn create_backup(
    master_key: &[u8],
    passphrase: &str,
    params: &Argon2Params,
) -> Result<String, BackupError> {
    if passphrase.chars().count() < MIN_PASSPHRASE_LEN {
        return Err(BackupError::WeakPassphrase);
    }
    params.validate()?;
    let fingerprint = master_key_fingerprint(master_key);
    let mut salt = [0u8; SALT_LEN];
    rand::rngs::OsRng.fill_bytes(&mut salt);
    let mut nonce = [0u8; NONCE_LEN];
    rand::rngs::OsRng.fill_bytes(&mut nonce);
    let key_bytes = derive_key(passphrase, &salt, params)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(*key_bytes));
    let kdf = KdfSpec {
        name: "argon2id".to_owned(),
        salt_b64: STANDARD.encode(salt),
        m_cost_kib: params.m_cost_kib,
        t_cost: params.t_cost,
        p_cost: params.p_cost,
    };
    let cipher_name = "xchacha20-poly1305";
    let aad = aad_for_header(&fingerprint, &kdf, cipher_name);
    let ciphertext = cipher
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: master_key,
                aad: &aad,
            },
        )
        .map_err(|_| BackupError::DecryptFailed)?;
    let envelope = BackupEnvelope {
        coffer_master_key_backup: BACKUP_VERSION,
        fingerprint,
        kdf,
        cipher: cipher_name.to_owned(),
        nonce_b64: STANDARD.encode(nonce),
        ciphertext_b64: STANDARD.encode(ciphertext),
    };
    serde_json::to_string_pretty(&envelope).map_err(|e| BackupError::InvalidEnvelope(e.to_string()))
}

fn parse_envelope(backup_json: &str) -> Result<BackupEnvelope, BackupError> {
    let envelope: BackupEnvelope = serde_json::from_str(backup_json)
        .map_err(|e| BackupError::InvalidEnvelope(e.to_string()))?;
    if envelope.coffer_master_key_backup != BACKUP_VERSION {
        return Err(BackupError::UnsupportedVersion(
            envelope.coffer_master_key_backup,
        ));
    }
    if envelope.kdf.name != "argon2id" {
        return Err(BackupError::InvalidKdfParams(format!(
            "unsupported kdf '{}'",
            envelope.kdf.name
        )));
    }
    if envelope.cipher != "xchacha20-poly1305" {
        return Err(BackupError::InvalidEnvelope(format!(
            "unsupported cipher '{}'",
            envelope.cipher
        )));
    }
    let params = Argon2Params {
        m_cost_kib: envelope.kdf.m_cost_kib,
        t_cost: envelope.kdf.t_cost,
        p_cost: envelope.kdf.p_cost,
    };
    params.validate()?;
    Ok(envelope)
}

/// Parse the backup header without requiring the passphrase.
pub fn preview_backup(backup_json: &str) -> Result<BackupPreview, BackupError> {
    let envelope = parse_envelope(backup_json)?;
    if envelope.fingerprint.is_empty() || envelope.fingerprint.len() > 32 {
        return Err(BackupError::InvalidEnvelope(
            "invalid fingerprint".to_owned(),
        ));
    }
    Ok(BackupPreview {
        file_fingerprint: envelope.fingerprint,
        protected: true,
    })
}

/// Decrypt a backup and verify the embedded fingerprint matches the recovered key.
pub fn decrypt_backup(
    backup_json: &str,
    passphrase: &str,
) -> Result<Zeroizing<Vec<u8>>, BackupError> {
    let envelope = parse_envelope(backup_json)?;
    let salt = STANDARD
        .decode(envelope.kdf.salt_b64.as_bytes())
        .map_err(|e| BackupError::InvalidEnvelope(e.to_string()))?;
    if salt.len() != SALT_LEN {
        return Err(BackupError::InvalidEnvelope(
            "salt must be 16 bytes".to_owned(),
        ));
    }
    let nonce_vec = STANDARD
        .decode(envelope.nonce_b64.as_bytes())
        .map_err(|e| BackupError::InvalidEnvelope(e.to_string()))?;
    let ciphertext = STANDARD
        .decode(envelope.ciphertext_b64.as_bytes())
        .map_err(|e| BackupError::InvalidEnvelope(e.to_string()))?;
    let nonce: [u8; NONCE_LEN] = nonce_vec
        .try_into()
        .map_err(|_| BackupError::InvalidEnvelope("nonce must be 24 bytes".to_owned()))?;
    let params = Argon2Params {
        m_cost_kib: envelope.kdf.m_cost_kib,
        t_cost: envelope.kdf.t_cost,
        p_cost: envelope.kdf.p_cost,
    };
    let key_bytes = derive_key(passphrase, &salt, &params)?;
    let cipher = XChaCha20Poly1305::new(&Key::from(*key_bytes));
    let header_aad = aad_for_header(&envelope.fingerprint, &envelope.kdf, &envelope.cipher);
    let legacy_aad = aad_for(&envelope.fingerprint);
    let plaintext = cipher
        .decrypt(
            &XNonce::from(nonce),
            Payload {
                msg: &ciphertext,
                aad: &header_aad,
            },
        )
        .or_else(|_| {
            cipher.decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &ciphertext,
                    aad: &legacy_aad,
                },
            )
        })
        .map_err(|_| BackupError::DecryptFailed)?;
    let plaintext = Zeroizing::new(plaintext);
    if master_key_fingerprint(&plaintext) != envelope.fingerprint {
        return Err(BackupError::FingerprintMismatch);
    }
    Ok(plaintext)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_roundtrips_preview_and_rejects_bad_passphrase_or_tamper() {
        let key = b"0123456789abcdef0123456789abcdef";
        let params = Argon2Params::lightweight_for_tests();
        let encoded = create_backup(key, "correct-horse", &params).unwrap();
        let preview = preview_backup(&encoded).unwrap();
        assert_eq!(preview.file_fingerprint, master_key_fingerprint(key));
        assert!(preview.protected);

        let recovered = decrypt_backup(&encoded, "correct-horse").unwrap();
        assert_eq!(recovered.as_slice(), key.as_slice());

        assert!(matches!(
            decrypt_backup(&encoded, "wrong-horse"),
            Err(BackupError::DecryptFailed)
        ));

        let mut value: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        value["fingerprint"] = serde_json::Value::String("000000000000".to_owned());
        assert!(decrypt_backup(&value.to_string(), "correct-horse").is_err());
    }

    #[test]
    fn rejects_weak_passphrase_and_oversized_kdf() {
        let key = [7u8; 32];
        assert!(matches!(
            create_backup(&key, "short", &Argon2Params::lightweight_for_tests()),
            Err(BackupError::WeakPassphrase)
        ));
        let params = Argon2Params {
            m_cost_kib: MAX_M_COST_KIB + 1,
            t_cost: 1,
            p_cost: 1,
        };
        assert!(create_backup(&key, "long-enough-pass", &params).is_err());
    }

    #[test]
    fn rejects_tampered_kdf_params_and_preserves_legacy_aad_compat() {
        let key = b"abcdef0123456789abcdef0123456789";
        let params = Argon2Params::lightweight_for_tests();
        let encoded = create_backup(key, "correct-horse", &params).unwrap();
        let mut tampered: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        tampered["kdf"]["t_cost"] = serde_json::json!(2);
        assert!(decrypt_backup(&tampered.to_string(), "correct-horse").is_err());

        let mut bad_salt: serde_json::Value = serde_json::from_str(&encoded).unwrap();
        bad_salt["kdf"]["salt_b64"] = serde_json::json!(STANDARD.encode([1u8; 8]));
        assert!(decrypt_backup(&bad_salt.to_string(), "correct-horse").is_err());

        // Legacy v2 backup encrypted with fingerprint-only AAD remains readable.
        let salt = [9u8; SALT_LEN];
        let nonce = [4u8; NONCE_LEN];
        let fp = master_key_fingerprint(key);
        let derived = derive_key("correct-horse", &salt, &params).unwrap();
        let cipher = XChaCha20Poly1305::new(&Key::from(*derived));
        let ct = cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: key,
                    aad: &aad_for(&fp),
                },
            )
            .unwrap();
        let legacy_env = BackupEnvelope {
            coffer_master_key_backup: BACKUP_VERSION,
            fingerprint: fp,
            kdf: KdfSpec {
                name: "argon2id".to_owned(),
                salt_b64: STANDARD.encode(salt),
                m_cost_kib: params.m_cost_kib,
                t_cost: params.t_cost,
                p_cost: params.p_cost,
            },
            cipher: "xchacha20-poly1305".to_owned(),
            nonce_b64: STANDARD.encode(nonce),
            ciphertext_b64: STANDARD.encode(ct),
        };
        let legacy_json = serde_json::to_string(&legacy_env).unwrap();
        let recovered = decrypt_backup(&legacy_json, "correct-horse").unwrap();
        assert_eq!(recovered.as_slice(), key.as_slice());
    }
}
