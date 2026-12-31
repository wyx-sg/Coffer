//! Real macOS `Security.framework` Keychain master key storage (feature `macos-privileged`).

use rand::RngCore;
use zeroize::Zeroizing;

use crate::master_key::MasterKeyError;
use crate::platform_security::keychain_service_name;

const ACCOUNT_PRIMARY: &str = "master-ikm-v2";
const ACCOUNT_PAIRING: &str = "pairing-x25519-v1";

/// Read the primary keychain key without creating or replacing it.
pub fn load_master_key_optional() -> Result<Option<Zeroizing<[u8; 32]>>, MasterKeyError> {
    let service = keychain_service_name();
    crate::macos_native::keychain_load(service, ACCOUNT_PRIMARY)
        .map_err(MasterKeyError::KeychainFailed)
}

pub fn load_or_create_master_key() -> Result<Zeroizing<[u8; 32]>, MasterKeyError> {
    load_or_create_key_for_account(ACCOUNT_PRIMARY)
}

/// Load or initialize the X25519 multi-Mac pairing private key inside macOS Data Protection Keychain.
pub fn load_or_create_pairing_key() -> Result<Zeroizing<[u8; 32]>, MasterKeyError> {
    load_or_create_key_for_account(ACCOUNT_PAIRING)
}

fn load_or_create_key_for_account(account: &str) -> Result<Zeroizing<[u8; 32]>, MasterKeyError> {
    let service = keychain_service_name();
    match crate::macos_native::keychain_load(service, account) {
        Ok(Some(key)) => Ok(key),
        Ok(None) => {
            let mut key = Zeroizing::new([0u8; 32]);
            rand::rngs::OsRng.fill_bytes(key.as_mut_slice());
            crate::macos_native::keychain_store(service, account, &key)
                .map_err(MasterKeyError::KeychainFailed)?;
            Ok(key)
        }
        Err(err) => Err(MasterKeyError::KeychainFailed(err)),
    }
}

/// Replace primary key, preserving any previous distinct key as a fingerprint-suffixed
/// backup item so imports never silently discard the old key.
pub fn replace_master_key(
    new_key: &[u8; 32],
    previous_key: Option<&[u8; 32]>,
) -> Result<(), MasterKeyError> {
    let service = keychain_service_name();
    if let Some(prev) = previous_key
        && prev != new_key
    {
        let fp = axrel_domain::master_key_fingerprint(prev);
        let backup_account = format!("{ACCOUNT_PRIMARY}.prev.{fp}");
        crate::macos_native::keychain_store(service, &backup_account, prev)
            .map_err(MasterKeyError::KeychainFailed)?;
    }
    crate::macos_native::keychain_store(service, ACCOUNT_PRIMARY, new_key)
        .map_err(MasterKeyError::KeychainFailed)
}

/// Delete the primary master key, any fingerprint-suffixed rotation backups, and the
/// X25519 pairing private key from macOS Keychain via native `SecItemDelete`.
pub fn delete_all_master_keys() -> Result<usize, MasterKeyError> {
    let service = keychain_service_name();
    let master_deleted = crate::macos_native::keychain_delete(service, ACCOUNT_PRIMARY)
        .map_err(MasterKeyError::KeychainFailed)?;
    let pairing_deleted = crate::macos_native::keychain_delete(service, ACCOUNT_PAIRING)
        .map_err(MasterKeyError::KeychainFailed)?;
    Ok(master_deleted.saturating_add(pairing_deleted))
}

/// Load a preserved previous master key backup (`master-ikm-v2.prev.<fp>`) for rotation recovery.
pub fn load_backup_master_key(
    fingerprint: &str,
) -> Result<Option<Zeroizing<[u8; 32]>>, MasterKeyError> {
    let service = keychain_service_name();
    let account = format!("{ACCOUNT_PRIMARY}.prev.{fingerprint}");
    crate::macos_native::keychain_load(service, &account).map_err(MasterKeyError::KeychainFailed)
}

/// Delete a completed rotation's previous master key backup (`master-ikm-v2.prev.<fp>`)
/// so a replayed `rotation-in-progress.json` can never silently re-seal old stores.
pub fn delete_backup_master_key(fingerprint: &str) -> Result<(), MasterKeyError> {
    let service = keychain_service_name();
    let account = format!("{ACCOUNT_PRIMARY}.prev.{fingerprint}");
    let _ = crate::macos_native::keychain_delete(service, &account)
        .map_err(MasterKeyError::KeychainFailed)?;
    Ok(())
}
