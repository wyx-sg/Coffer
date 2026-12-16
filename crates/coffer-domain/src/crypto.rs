//! Pure `XChaCha20-Poly1305` + `HKDF-SHA256` cryptographic framing (zero I/O, zero RNG inside domain).

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::SecretRef;

pub const CF2_MAGIC: &[u8; 4] = b"CF2\x01";
pub const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;
const INFO_SECRET_V2: &[u8] = b"coffer/secret-aead/v2";
const INFO_GRANT_V2: &[u8] = b"coffer/presence-grant/v2";
const INFO_SEAL_V2: &[u8] = b"coffer/boundary-seal/v2";

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CryptoError {
    #[error("master key input must not be empty")]
    EmptyMasterKey,
    #[error("HKDF expansion failed")]
    KdfFailed,
    #[error("ciphertext frame is too short")]
    FrameTooShort,
    #[error("unsupported ciphertext magic header")]
    InvalidMagic,
    #[error("AEAD encryption failed")]
    EncryptFailed,
    #[error("AEAD decryption failed (wrong key, tampered data, or mismatched secret ref)")]
    DecryptFailed,
    #[error("HMAC seal verification failed")]
    InvalidSeal,
}

/// Domain-separated subkeys derived from the root master key via `HKDF-SHA256`.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct KeySet {
    secret_v2: [u8; KEY_LEN],
    grant_v2: [u8; KEY_LEN],
    seal_v2: [u8; KEY_LEN],
}

impl KeySet {
    pub fn derive(master_ikm: &[u8]) -> Result<Self, CryptoError> {
        if master_ikm.is_empty() {
            return Err(CryptoError::EmptyMasterKey);
        }
        let hk = Hkdf::<Sha256>::new(None, master_ikm);
        let mut secret_v2 = [0u8; KEY_LEN];
        let mut grant_v2 = [0u8; KEY_LEN];
        let mut seal_v2 = [0u8; KEY_LEN];
        hk.expand(INFO_SECRET_V2, &mut secret_v2)
            .map_err(|_| CryptoError::KdfFailed)?;
        hk.expand(INFO_GRANT_V2, &mut grant_v2)
            .map_err(|_| CryptoError::KdfFailed)?;
        hk.expand(INFO_SEAL_V2, &mut seal_v2)
            .map_err(|_| CryptoError::KdfFailed)?;
        Ok(Self {
            secret_v2,
            grant_v2,
            seal_v2,
        })
    }

    #[must_use]
    pub fn secret_key(&self) -> &[u8; KEY_LEN] {
        &self.secret_v2
    }

    #[must_use]
    pub fn grant_key(&self) -> &[u8; KEY_LEN] {
        &self.grant_v2
    }

    #[must_use]
    pub fn seal_key(&self) -> &[u8; KEY_LEN] {
        &self.seal_v2
    }
}

/// Encrypt a secret value into binary frame: `CF2\x01 || Nonce(24B) || Ciphertext+Tag`.
/// The caller supplies a fresh 24-byte cryptographic random nonce (keeping `coffer-domain` pure).
pub fn encrypt_secret_v2(
    keys: &KeySet,
    secret_ref: &SecretRef,
    nonce: &[u8; NONCE_LEN],
    plaintext: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let cipher = XChaCha20Poly1305::new(keys.secret_key().into());
    let aad = secret_ref.aead_aad_v2();
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::EncryptFailed)?;

    let mut frame = Vec::with_capacity(CF2_MAGIC.len() + NONCE_LEN + ciphertext.len());
    frame.extend_from_slice(CF2_MAGIC);
    frame.extend_from_slice(nonce);
    frame.extend_from_slice(&ciphertext);
    Ok(frame)
}

/// Decrypt a `CF2\x01` frame and verify it is cryptographically bound to `secret_ref`.
pub fn decrypt_secret_v2(
    keys: &KeySet,
    secret_ref: &SecretRef,
    frame: &[u8],
) -> Result<Vec<u8>, CryptoError> {
    let header_len = CF2_MAGIC.len() + NONCE_LEN;
    if frame.len() <= header_len {
        return Err(CryptoError::FrameTooShort);
    }
    let (magic, rest) = frame.split_at(CF2_MAGIC.len());
    if magic != CF2_MAGIC {
        return Err(CryptoError::InvalidMagic);
    }
    let (nonce_bytes, ciphertext) = rest.split_at(NONCE_LEN);
    let cipher = XChaCha20Poly1305::new(keys.secret_key().into());
    let aad = secret_ref.aead_aad_v2();
    cipher
        .decrypt(
            XNonce::from_slice(nonce_bytes),
            Payload {
                msg: ciphertext,
                aad: &aad,
            },
        )
        .map_err(|_| CryptoError::DecryptFailed)
}

/// Compute a purpose-bound HMAC-SHA256 seal for local policy or binding files.
pub fn seal_bytes(keys: &KeySet, purpose: &str, payload: &[u8]) -> Result<[u8; 32], CryptoError> {
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(keys.seal_key()).map_err(|_| CryptoError::KdfFailed)?;
    let purpose_bytes = purpose.as_bytes();
    let len = u32::try_from(purpose_bytes.len()).unwrap_or(u32::MAX);
    mac.update(&len.to_be_bytes());
    mac.update(purpose_bytes);
    mac.update(payload);
    let result = mac.finalize().into_bytes();
    let mut tag = [0u8; 32];
    tag.copy_from_slice(&result);
    Ok(tag)
}

/// Verify a purpose-bound HMAC-SHA256 seal in constant time.
pub fn verify_seal(
    keys: &KeySet,
    purpose: &str,
    payload: &[u8],
    expected_tag: &[u8],
) -> Result<(), CryptoError> {
    let mut mac =
        <HmacSha256 as Mac>::new_from_slice(keys.seal_key()).map_err(|_| CryptoError::KdfFailed)?;
    let purpose_bytes = purpose.as_bytes();
    let len = u32::try_from(purpose_bytes.len()).unwrap_or(u32::MAX);
    mac.update(&len.to_be_bytes());
    mac.update(purpose_bytes);
    mac.update(payload);
    mac.verify_slice(expected_tag)
        .map_err(|_| CryptoError::InvalidSeal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_encrypt_and_reject_mismatched_ref() {
        let keys = KeySet::derive(b"test-master-key-material-32bytes").unwrap();
        let ref_a = SecretRef::parse("secret://jira-live").unwrap();
        let ref_b = SecretRef::parse("secret://jira-test").unwrap();
        let nonce = [7u8; NONCE_LEN];

        let frame = encrypt_secret_v2(&keys, &ref_a, &nonce, b"sk-live-secret").unwrap();
        let plain = decrypt_secret_v2(&keys, &ref_a, &frame).unwrap();
        assert_eq!(plain, b"sk-live-secret");

        // Cross-ref copy attack must fail AEAD authentication.
        assert_eq!(
            decrypt_secret_v2(&keys, &ref_b, &frame),
            Err(CryptoError::DecryptFailed)
        );
    }

    #[test]
    fn seal_detects_purpose_or_payload_tampering() {
        let keys = KeySet::derive(b"test-master-key-material-32bytes").unwrap();
        let tag = seal_bytes(&keys, "policy/v1", b"{\"jira\":\"destructive\"}").unwrap();
        assert!(verify_seal(&keys, "policy/v1", b"{\"jira\":\"destructive\"}", &tag).is_ok());
        assert_eq!(
            verify_seal(&keys, "policy/v1", b"{\"jira\":\"read\"}", &tag),
            Err(CryptoError::InvalidSeal)
        );
        assert_eq!(
            verify_seal(&keys, "bindings/v1", b"{\"jira\":\"destructive\"}", &tag),
            Err(CryptoError::InvalidSeal)
        );
    }
}
