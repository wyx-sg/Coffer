//! HMAC-sealed secret destination bindings (`local/policy/bindings.sealed.json`).
//! Tampering fails closed: no binding is granted.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::RwLock;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use coffer_domain::{CryptoError, KeySet, seal_bytes, verify_seal};
use serde::{Deserialize, Serialize};
use thiserror::Error;

const BINDINGS_SEAL_PURPOSE: &str = "coffer-secret-bindings-seal/v1";

#[derive(Debug, Error)]
pub enum BindingsStoreError {
    #[error("bindings crypto error: {0}")]
    Crypto(#[from] CryptoError),
    #[error("bindings file tampered or corrupted")]
    Tampered,
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretBindingsDocument {
    /// secret name -> bound target identifiers (`provider:<name>`, `tool:<group>`,
    /// `mcp:<server>`, `local_process`).
    #[serde(default)]
    pub bindings: BTreeMap<String, Vec<String>>,
}

impl SecretBindingsDocument {
    #[must_use]
    pub fn is_bound(&self, secret_name: &str, target: &str) -> bool {
        self.bindings
            .get(secret_name)
            .is_some_and(|targets| targets.iter().any(|t| t == target))
    }

    pub fn grant(&mut self, secret_name: &str, target: &str) {
        let entry = self.bindings.entry(secret_name.to_owned()).or_default();
        if !entry.iter().any(|t| t == target) {
            entry.push(target.to_owned());
            entry.sort();
        }
    }

    pub fn revoke(&mut self, secret_name: &str, target: &str) {
        if let Some(entry) = self.bindings.get_mut(secret_name) {
            entry.retain(|t| t != target);
            if entry.is_empty() {
                self.bindings.remove(secret_name);
            }
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct SealedEnvelope {
    payload_b64: String,
    hmac_b64: String,
}

pub struct BindingsStore {
    file_path: PathBuf,
    keys: RwLock<KeySet>,
}

impl BindingsStore {
    pub fn new(policy_dir: PathBuf, master_ikm: &[u8]) -> Result<Self, BindingsStoreError> {
        let keys = KeySet::derive(master_ikm)?;
        Ok(Self {
            file_path: policy_dir.join("bindings.sealed.json"),
            keys: RwLock::new(keys),
        })
    }

    pub fn reload_master_key(&self, master_ikm: &[u8]) -> Result<(), BindingsStoreError> {
        let keys = KeySet::derive(master_ikm)?;
        if let Ok(mut guard) = self.keys.write() {
            *guard = keys;
        }
        Ok(())
    }

    pub fn load(&self) -> Result<SecretBindingsDocument, BindingsStoreError> {
        if !self.file_path.exists() {
            return Ok(SecretBindingsDocument::default());
        }
        let raw = fs::read_to_string(&self.file_path)?;
        let env: SealedEnvelope =
            serde_json::from_str(&raw).map_err(|_| BindingsStoreError::Tampered)?;
        let payload = URL_SAFE_NO_PAD
            .decode(env.payload_b64.as_bytes())
            .map_err(|_| BindingsStoreError::Tampered)?;
        let tag = URL_SAFE_NO_PAD
            .decode(env.hmac_b64.as_bytes())
            .map_err(|_| BindingsStoreError::Tampered)?;
        {
            let keys = self.keys.read().map_err(|_| BindingsStoreError::Tampered)?;
            verify_seal(&keys, BINDINGS_SEAL_PURPOSE, &payload, &tag)
                .map_err(|_| BindingsStoreError::Tampered)?;
        }
        serde_json::from_slice(&payload).map_err(|_| BindingsStoreError::Tampered)
    }

    pub fn save(&self, doc: &SecretBindingsDocument) -> Result<(), BindingsStoreError> {
        let keys = self.keys.read().map_err(|_| BindingsStoreError::Tampered)?;
        self.save_sealed(doc, &keys)
    }

    /// Re-seal the existing bindings file under a replacement master key.
    pub fn reseal_with_key(&self, new_master_ikm: &[u8]) -> Result<(), BindingsStoreError> {
        if !self.file_path.exists() {
            return Ok(());
        }
        let doc = self.load()?;
        let new_keys = KeySet::derive(new_master_ikm)?;
        self.save_sealed(&doc, &new_keys)
    }

    fn save_sealed(
        &self,
        doc: &SecretBindingsDocument,
        keys: &KeySet,
    ) -> Result<(), BindingsStoreError> {
        if let Some(parent) = self.file_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let payload = serde_json::to_vec(doc).map_err(|_| BindingsStoreError::Tampered)?;
        let tag = seal_bytes(keys, BINDINGS_SEAL_PURPOSE, &payload)?;
        let env = SealedEnvelope {
            payload_b64: URL_SAFE_NO_PAD.encode(&payload),
            hmac_b64: URL_SAFE_NO_PAD.encode(tag),
        };
        let encoded = serde_json::to_vec_pretty(&env).map_err(|_| BindingsStoreError::Tampered)?;
        fs::write(&self.file_path, encoded)?;
        Ok(())
    }

    /// Fail-closed helper: missing/tampered file yields no bindings.
    #[must_use]
    pub fn is_bound(&self, secret_name: &str, target: &str) -> bool {
        self.load()
            .map(|doc| doc.is_bound(secret_name, target))
            .unwrap_or(false)
    }

    pub fn grant(&self, secret_name: &str, target: &str) -> Result<(), BindingsStoreError> {
        let mut doc = self.load()?;
        doc.grant(secret_name, target);
        self.save(&doc)
    }

    pub fn revoke(&self, secret_name: &str, target: &str) -> Result<(), BindingsStoreError> {
        let mut doc = self.load()?;
        doc.revoke(secret_name, target);
        self.save(&doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_bindings_roundtrip_and_fail_closed_on_tamper() {
        let dir = std::env::temp_dir().join(format!("coffer-bind-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = BindingsStore::new(dir.clone(), b"bindings-test-key-32-bytes-ok!!").unwrap();
        store.grant("db-password", "local_process").unwrap();
        assert!(store.is_bound("db-password", "local_process"));
        assert!(!store.is_bound("db-password", "provider:x"));

        let path = dir.join("bindings.sealed.json");
        let mut value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        value["payload_b64"] = serde_json::Value::String("AAAA".to_owned());
        fs::write(&path, value.to_string()).unwrap();
        assert!(!store.is_bound("db-password", "local_process"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reseal_with_new_key_transfers_bindings_to_replacement_key() {
        let dir = std::env::temp_dir().join(format!("coffer-bind-reseal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let old_key = b"bindings-old-key-32-bytes-ok!!!!";
        let new_key = b"bindings-new-key-32-bytes-ok!!!!";
        let store = BindingsStore::new(dir.clone(), old_key).unwrap();
        store.grant("db-password", "local_process").unwrap();
        store.reseal_with_key(new_key).unwrap();
        assert!(!store.is_bound("db-password", "local_process"));
        let reloaded = BindingsStore::new(dir.clone(), new_key).unwrap();
        assert!(reloaded.is_bound("db-password", "local_process"));
        let _ = fs::remove_dir_all(&dir);
    }
}
