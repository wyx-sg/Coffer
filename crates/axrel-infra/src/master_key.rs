//! Master key loading/storage boundary:
//! - debug/e2e: `AXREL_TEST_KEY_HEX` or isolated `~/.axrel-v2/local/master.key` (0600)
//! - macOS release with `macos-privileged`: Security.framework Keychain
//! - imported backup keys preserved with prior-fingerprint suffix item

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
use std::path::PathBuf;
#[cfg(all(
    any(debug_assertions, feature = "e2e"),
    not(all(target_os = "macos", feature = "macos-privileged"))
))]
use std::{fs, path::Path};

#[cfg(all(
    any(debug_assertions, feature = "e2e"),
    not(all(target_os = "macos", feature = "macos-privileged"))
))]
use rand::RngCore;
use thiserror::Error;
use zeroize::Zeroizing;

use crate::paths::AxrelPaths;

#[derive(Debug, Error)]
pub enum MasterKeyError {
    #[error("invalid AXREL_TEST_KEY_HEX (expected 64 hex chars = 32 bytes)")]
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
    paths: &AxrelPaths,
) -> Result<(Zeroizing<[u8; 32]>, MasterKeyOrigin), MasterKeyError> {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    if let Ok(raw) = std::env::var("AXREL_TEST_KEY_HEX")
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
                "run `Axrel.app --daemon` for signed Keychain master key storage".to_owned(),
            ))
        }
    }
}

#[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
fn debug_key_path(paths: &AxrelPaths) -> PathBuf {
    paths.local_dir().join("master.key")
}

/// Best-effort read of an already-initialized master key without creating one.
pub fn try_load_existing_master_key(paths: &AxrelPaths) -> Option<Zeroizing<[u8; 32]>> {
    try_load_existing_master_key_result(paths).ok().flatten()
}

/// Read an already-initialized master key, surfacing Keychain/decode errors instead of
/// collapsing them into `None` so callers can fail closed.
pub fn try_load_existing_master_key_result(
    paths: &AxrelPaths,
) -> Result<Option<Zeroizing<[u8; 32]>>, MasterKeyError> {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    if let Ok(raw) = std::env::var("AXREL_TEST_KEY_HEX")
        && !raw.trim().is_empty()
    {
        return decode_hex_key(&raw).map(Some);
    }

    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let _ = paths;
        crate::macos_keychain::load_master_key_optional()
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        #[cfg(any(debug_assertions, feature = "e2e"))]
        {
            let key_path = debug_key_path(paths);
            if !key_path.exists() {
                return Ok(None);
            }
            let raw = fs::read_to_string(key_path)?;
            decode_hex_key(&raw).map(Some)
        }
        #[cfg(not(any(debug_assertions, feature = "e2e")))]
        {
            let _ = paths;
            Ok(None)
        }
    }
}

#[cfg(all(
    any(debug_assertions, feature = "e2e"),
    not(all(target_os = "macos", feature = "macos-privileged"))
))]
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
    write_private_atomic(key_path, encode_hex_key(&key).as_bytes())?;
    Ok((key, MasterKeyOrigin::FileDebugKey))
}

#[cfg(all(
    any(debug_assertions, feature = "e2e"),
    not(all(target_os = "macos", feature = "macos-privileged"))
))]
fn random_suffix() -> String {
    use std::fmt::Write as _;
    let mut bytes = [0u8; 8];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(16);
    for byte in bytes {
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[cfg(all(
    any(debug_assertions, feature = "e2e"),
    not(all(target_os = "macos", feature = "macos-privileged"))
))]
fn write_private_atomic(path: &Path, content: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let tmp = path.with_file_name(format!("{file_name}.{}.tmp", random_suffix()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    if let Err(err) = file.write_all(content) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    drop(file);
    if let Err(err) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(())
}

/// Persist a new master key (debug file or macOS Keychain), preserving any previous key
/// under a fingerprint-suffixed backup item when replacing.
pub fn store_master_key(
    paths: &AxrelPaths,
    new_key: &[u8; 32],
    previous_key: Option<&[u8; 32]>,
) -> Result<(), MasterKeyError> {
    #[cfg(any(debug_assertions, feature = "e2e"))]
    if let Ok(raw) = std::env::var("AXREL_TEST_KEY_HEX")
        && !raw.trim().is_empty()
    {
        let _ = (paths, new_key, previous_key);
        return Err(MasterKeyError::KeychainUnavailable(
            "AXREL_TEST_KEY_HEX overrides stored master key".to_owned(),
        ));
    }
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let _ = paths;
        crate::macos_keychain::replace_master_key(new_key, previous_key)
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        #[cfg(any(debug_assertions, feature = "e2e"))]
        {
            if let Some(prev) = previous_key {
                let backup = paths.local_dir().join(format!(
                    "master.key.prev.{}",
                    axrel_domain::master_key_fingerprint(prev)
                ));
                write_private_atomic(&backup, encode_hex_key(prev).as_bytes())?;
            }
            let key_path = debug_key_path(paths);
            write_private_atomic(&key_path, encode_hex_key(new_key).as_bytes())?;
            Ok(())
        }
        #[cfg(not(any(debug_assertions, feature = "e2e")))]
        {
            let _ = (paths, new_key, previous_key);
            Err(MasterKeyError::KeychainUnavailable(
                "run `Axrel.app --daemon` for signed Keychain master key storage".to_owned(),
            ))
        }
    }
}

/// Load a preserved previous master key backup by fingerprint (`*.prev.<fp>`) for crash recovery.
pub fn load_backup_master_key(
    paths: &AxrelPaths,
    fingerprint: &str,
) -> Result<Option<Zeroizing<[u8; 32]>>, MasterKeyError> {
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let _ = paths;
        crate::macos_keychain::load_backup_master_key(fingerprint)
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        #[cfg(any(debug_assertions, feature = "e2e"))]
        {
            let backup = paths
                .local_dir()
                .join(format!("master.key.prev.{fingerprint}"));
            if !backup.exists() {
                return Ok(None);
            }
            let raw = fs::read_to_string(&backup)?;
            decode_hex_key(&raw).map(Some)
        }
        #[cfg(not(any(debug_assertions, feature = "e2e")))]
        {
            let _ = (paths, fingerprint);
            Err(MasterKeyError::KeychainUnavailable(
                "run `Axrel.app --daemon` for signed Keychain master key storage".to_owned(),
            ))
        }
    }
}

/// Delete a preserved previous master key backup (`*.prev.<fp>`) once rotation/import/recovery
/// completes so stale rotation markers can never be replayed against retained old keys.
pub fn delete_backup_master_key(paths: &AxrelPaths, fingerprint: &str) {
    if fingerprint.trim().is_empty()
        || !fingerprint
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b'-' || b == b'_')
    {
        return;
    }
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let _ = paths;
        let _ = crate::macos_keychain::delete_backup_master_key(fingerprint);
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        #[cfg(any(debug_assertions, feature = "e2e"))]
        {
            let backup = paths
                .local_dir()
                .join(format!("master.key.prev.{fingerprint}"));
            let _ = fs::remove_file(backup);
        }
        #[cfg(not(any(debug_assertions, feature = "e2e")))]
        {
            let _ = paths;
        }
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

    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    #[test]
    fn private_atomic_write_is_0600_and_replaces_without_leftover_temp() {
        let dir = std::env::temp_dir().join(format!("axrel-mkey-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("master.key");
        write_private_atomic(&path, b"one").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        write_private_atomic(&path, b"two").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"two");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(&dir);
    }
}
