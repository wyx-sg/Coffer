//! Encrypted `vault/secrets/<name>.enc` storage using `CF2\x01` `XChaCha20-Poly1305` + AAD.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use coffer_domain::{
    CryptoError, KeySet, NONCE_LEN, SecretRef, SecretRefError, decrypt_secret_v2, encrypt_secret_v2,
};
use rand::RngCore;
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Debug, Error)]
pub enum SecretStoreError {
    #[error(transparent)]
    InvalidRef(#[from] SecretRefError),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    #[error("secret not found: {0}")]
    NotFound(String),
    #[error("corrupted base64 secret file: {0}")]
    InvalidEncoding(String),
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
}

pub struct SecretStore {
    secrets_dir: PathBuf,
    keys: RwLock<KeySet>,
}

impl SecretStore {
    pub fn new(secrets_dir: PathBuf, master_ikm: &[u8]) -> Result<Self, SecretStoreError> {
        let keys = KeySet::derive(master_ikm)?;
        Ok(Self {
            secrets_dir,
            keys: RwLock::new(keys),
        })
    }

    /// Hot-reload derived keys after a master key import.
    pub fn reload_master_key(&self, master_ikm: &[u8]) -> Result<(), SecretStoreError> {
        let keys = KeySet::derive(master_ikm)?;
        if let Ok(mut guard) = self.keys.write() {
            *guard = keys;
        }
        Ok(())
    }

    pub fn set(&self, name: &str, plaintext: &[u8]) -> Result<SecretRef, SecretStoreError> {
        let secret_ref = SecretRef::from_name(name)?;
        fs::create_dir_all(&self.secrets_dir)?;
        let mut nonce = [0u8; NONCE_LEN];
        rand::rngs::OsRng.fill_bytes(&mut nonce);
        let frame = {
            let keys = self
                .keys
                .read()
                .map_err(|_| SecretStoreError::Crypto(CryptoError::EmptyMasterKey))?;
            encrypt_secret_v2(&keys, &secret_ref, &nonce, plaintext)?
        };
        let encoded = format!("{}\n", URL_SAFE_NO_PAD.encode(&frame));
        let path = self.secret_path(&secret_ref);
        atomic_write_0600(&path, encoded.as_bytes())?;
        Ok(secret_ref)
    }

    pub fn get(&self, name: &str) -> Result<Zeroizing<Vec<u8>>, SecretStoreError> {
        let secret_ref = SecretRef::from_name(name)?;
        let path = self.secret_path(&secret_ref);
        if !path.exists() {
            return Err(SecretStoreError::NotFound(secret_ref.uri()));
        }
        let encoded = fs::read_to_string(&path)?;
        let frame = URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .map_err(|e| SecretStoreError::InvalidEncoding(e.to_string()))?;
        let plain = {
            let keys = self
                .keys
                .read()
                .map_err(|_| SecretStoreError::Crypto(CryptoError::EmptyMasterKey))?;
            decrypt_secret_v2(&keys, &secret_ref, &frame)?
        };
        Ok(Zeroizing::new(plain))
    }

    pub fn remove(&self, name: &str) -> Result<SecretRef, SecretStoreError> {
        let secret_ref = SecretRef::from_name(name)?;
        let path = self.secret_path(&secret_ref);
        if !path.exists() {
            return Err(SecretStoreError::NotFound(secret_ref.uri()));
        }
        fs::remove_file(path)?;
        Ok(secret_ref)
    }

    pub fn list(&self) -> Result<Vec<String>, SecretStoreError> {
        if !self.secrets_dir.exists() {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for entry in fs::read_dir(&self.secrets_dir)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) == Some("enc")
                && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                && SecretRef::from_name(stem).is_ok()
            {
                names.push(format!("{}{stem}", SecretRef::SCHEME));
            }
        }
        names.sort();
        Ok(names)
    }

    fn secret_path(&self, secret_ref: &SecretRef) -> PathBuf {
        self.secrets_dir.join(format!("{}.enc", secret_ref.name()))
    }
}

fn atomic_write_0600(target: &Path, content: &[u8]) -> io::Result<()> {
    let tmp = target.with_extension("enc.tmp");
    fs::write(&tmp, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
    }
    fs::rename(&tmp, target)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_list_get_remove_secret_roundtrip() {
        let dir = std::env::temp_dir().join(format!("coffer-sec-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = SecretStore::new(dir.clone(), b"dev-test-master-key-32-bytes-ok!").unwrap();

        let uri = store.set("jira-live", b"super-secret-value").unwrap();
        assert_eq!(uri.uri(), "secret://jira-live");
        assert_eq!(store.list().unwrap(), vec!["secret://jira-live"]);
        assert_eq!(
            store.get("jira-live").unwrap().as_slice(),
            b"super-secret-value"
        );

        store.remove("jira-live").unwrap();
        assert!(store.list().unwrap().is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
