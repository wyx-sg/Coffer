//! X25519 multi-Mac pairing private key storage boundary:
//! - macOS release with `macos-privileged`: Security.framework Data Protection Keychain
//!   (`pairing-x25519-v1`), completely isolated from same-UID agents and never derived
//!   from plaintext `local/sync/device.seed`.
//! - debug/e2e without `macos-privileged`: isolated `local/pairing.key` (0600, random).
//! - release without `macos-privileged` (CLI/proxy): fails closed.

#[cfg(all(
    any(debug_assertions, feature = "e2e"),
    not(all(target_os = "macos", feature = "macos-privileged"))
))]
use std::fs;

#[cfg(all(
    any(debug_assertions, feature = "e2e"),
    not(all(target_os = "macos", feature = "macos-privileged"))
))]
use rand::RngCore;
use zeroize::Zeroizing;

use crate::master_key::MasterKeyError;
use crate::paths::AxrelPaths;

/// Load or generate this Mac's independent 32-byte X25519 pairing secret.
pub fn load_or_init_pairing_key(paths: &AxrelPaths) -> Result<Zeroizing<[u8; 32]>, MasterKeyError> {
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let _ = paths;
        crate::macos_keychain::load_or_create_pairing_key()
    }
    #[cfg(all(
        any(debug_assertions, feature = "e2e"),
        not(all(target_os = "macos", feature = "macos-privileged"))
    ))]
    {
        let key_path = paths.local_dir().join("pairing.key");
        if key_path.exists() {
            let raw = fs::read_to_string(&key_path)?;
            return crate::master_key::decode_hex_key(&raw);
        }
        let mut key = Zeroizing::new([0u8; 32]);
        rand::rngs::OsRng
            .try_fill_bytes(key.as_mut_slice())
            .map_err(|err| MasterKeyError::Io(std::io::Error::other(err.to_string())))?;
        let encoded = Zeroizing::new(crate::master_key::encode_hex_key(&key));
        crate::fs_atomic::write_0600_atomic(&key_path, encoded.as_bytes())?;
        Ok(key)
    }
    #[cfg(all(
        not(any(debug_assertions, feature = "e2e")),
        not(all(target_os = "macos", feature = "macos-privileged"))
    ))]
    {
        let _ = paths;
        Err(MasterKeyError::KeychainUnavailable(
            "run `Axrel.app --daemon` for signed Keychain pairing key storage".to_owned(),
        ))
    }
}
