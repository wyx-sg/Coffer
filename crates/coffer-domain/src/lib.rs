#![forbid(unsafe_code)]

//! Pure domain types, crypto framing, and security invariants for Coffer.
//! Zero I/O, zero platform cfg, zero wall-clock access.

pub mod crypto;
pub mod types;

pub use crypto::{
    CF2_MAGIC, CryptoError, KeySet, NONCE_LEN, decrypt_secret_v2, encrypt_secret_v2, seal_bytes,
    verify_seal,
};
pub use types::{RequestState, RiskLevel, SecretRef, SecretRefError, SecurityTier};
