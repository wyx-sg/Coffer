//! Master key loading/storage boundary:
//! - debug/e2e: `COFFER_TEST_KEY_HEX` or isolated `~/.coffer-v2/local/master.key` (0600)
//! - macOS release with `macos-privileged`: Security.framework Keychain
//! - imported backup keys preserved with prior-fingerprint suffix item

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
use std::fs;
#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
use std::path::{Path, PathBuf};

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
use rand::RngCore;
use thiserror::Error;
use zeroize::Zeroizing;

use crate::paths::CofferPaths;

#[derive(Debug, Error)]
pub enum MasterKeyError {
    #[error("invalid COFFER_TEST_KEY_HEX (expected 64 hex chars = 32 bytes)")]
    InvalidTestKey,
    #[error("i/o error on master key: {0}")]
    Io(#[from] std::io::Error),
    #[error("keychain unavailable in this build: {0}")]
    KeychainUnavailable(String),
    #[error("keychain operation failed: {0}")]
    KeychainFailed(String),
}

pub fn decode_hex_key(raw: &str) -> Result<Zeroizing<[u8; 32]>, MasterKeyError> {
    let trimmed = raw.trim();
    if trimmed.len() != 64 {
        return Err(MasterKeyError::InvalidTestKey);
    }
    let mut out = [0u8; 32];
    let bytes = trimmed.as_bytes();
    for (i, slot) in out.iter_mut().enumerate() {
        let hi_idx = i.checked_mul(2).ok_or(MasterKeyError::InvalidTestKey)?;
        let hi = hex_val(*bytes.get(hi_idx).ok_or(MasterKeyError::InvalidTestKey)?)?;
        let lo = hex_val(
            *bytes
                .get(hi_idx + 1)
                .ok_or(MasterKeyError::InvalidTestKey)?,
        )?;
        *slot = (hi << 4) | lo;
    }
    Ok(Zeroizing::new(out))
}

fn hex_val(byte: u8) -> Result<u8, MasterKeyError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(MasterKeyError::InvalidTestKey),
    }
}

#[must_use]
pub fn encode_hex_key(key: &[u8; 32]) -> String {
    let mut out = String::with_capacity(64);
    for byte in key {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterKeyOrigin {
    EnvTestKey,
    FileDebugKey,
    MacosKeychain,
}

/// Load or initialize the master key for a daemon invocation.
pub fn load_or_init_master_key(
    paths: &CofferPaths,
) -> Result<(Zeroizing<[u8; 32]>, MasterKeyOrigin), MasterKeyError> {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    if let Ok(raw) = std::env::var("COFFER_TEST_KEY_HEX")
        && !raw.trim().is_empty()
    {
        let key = decode_hex_key(&raw)?;
        return Ok((key, MasterKeyOrigin::EnvTestKey));
    }

    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let _ = paths;
        let key = crate::macos_keychain::load_or_create_master_key()?;
        Ok((key, MasterKeyOrigin::MacosKeychain))
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        let key_path = debug_key_path(paths);
        #[cfg(any(debug_assertions, feature = "e2e"))]
        {
            load_or_create_debug_key(&key_path)
        }
        #[cfg(not(any(debug_assertions, feature = "e2e")))]
        {
            let _ = key_path;
            Err(MasterKeyError::KeychainUnavailable(
                "run `Coffer.app --daemon` for signed Keychain master key storage".to_owned(),
            ))
        }
    }
}

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
fn debug_key_path(paths: &CofferPaths) -> PathBuf {
    paths.local_dir().join("master.key")
}

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
fn load_or_create_debug_key(
    key_path: &Path,
) -> Result<(Zeroizing<[u8; 32]>, MasterKeyOrigin), MasterKeyError> {
    if key_path.exists() {
        let raw = fs::read_to_string(key_path)?;
        let key = decode_hex_key(&raw)?;
        return Ok((key, MasterKeyOrigin::FileDebugKey));
    }
    let mut key = Zeroizing::new([0u8; 32]);
    rand::rngs::OsRng.fill_bytes(key.as_mut_slice());
    if let Some(parent) = key_path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(key_path, encode_hex_key(&key))?;
    set_0600(key_path);
    Ok((key, MasterKeyOrigin::FileDebugKey))
}

/// Persist a new master key (debug file or macOS Keychain), preserving any previous key
/// under a fingerprint-suffixed backup item when replacing.
pub fn store_master_key(
    paths: &CofferPaths,
    new_key: &[u8; 32],
    previous_key: Option<&[u8; 32]>,
) -> Result<(), MasterKeyError> {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    if let Ok(raw) = std::env::var("COFFER_TEST_KEY_HEX")
        && !raw.trim().is_empty()
    {
        let _ = (paths, new_key, previous_key);
        return Err(MasterKeyError::KeychainUnavailable(
            "COFFER_TEST_KEY_HEX overrides stored master key".to_owned(),
        ));
    }
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let _ = paths;
        crate::macos_keychain::replace_master_key(new_key, previous_key)
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        if let Some(prev) = previous_key {
            let backup = paths.local_dir().join(format!(
                "master.key.prev.{}",
                coffer_domain::master_key_fingerprint(prev)
            ));
            fs::write(&backup, encode_hex_key(prev))?;
            set_0600(&backup);
        }
        let key_path = debug_key_path(paths);
        if let Some(parent) = key_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&key_path, encode_hex_key(new_key))?;
        set_0600(&key_path);
        Ok(())
    }
}

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
fn set_0600(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_key_hex_roundtrip() {
        let hex = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
        let key = decode_hex_key(hex).unwrap();
        assert_eq!(encode_hex_key(&key), hex);
        assert!(decode_hex_key("short").is_err());
    }
}
