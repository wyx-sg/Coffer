//! HMAC-sealed secret destination bindings (`local/policy/bindings.sealed.json`).
//! Tampering fails closed: no binding is granted. Supports permanent destination
//! bindings as well as TTL-scoped bindings (used by `coffer run` `local_process`).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use coffer_domain::{CryptoError, KeySet, seal_bytes, verify_seal};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::fs_atomic::write_0600_atomic;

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpiringBinding {
    pub target: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretBindingsDocument {
    /// secret name -> bound permanent target identifiers (`provider:<name>`, `http:<group>`,
    /// `mcp:<server>`, legacy `local_process`).
    #[serde(default)]
    pub bindings: BTreeMap<String, Vec<String>>,
    /// secret name -> TTL-scoped bindings (e.g. `local_process:<argv0>@<cwd>`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub expiring_bindings: BTreeMap<String, Vec<ExpiringBinding>>,
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

impl SecretBindingsDocument {
    #[must_use]
    pub fn is_bound(&self, secret_name: &str, target: &str) -> bool {
        self.is_bound_at(secret_name, target, now_unix_secs())
    }

    #[must_use]
    pub fn is_bound_at(&self, secret_name: &str, target: &str, now: i64) -> bool {
        let perm = self
            .bindings
            .get(secret_name)
            .is_some_and(|targets| targets.iter().any(|t| t == target));
        if perm {
            return true;
        }
        self.expiring_bindings.get(secret_name).is_some_and(|list| {
            list.iter()
                .any(|item| item.target == target && item.expires_at > now)
        })
    }

    /// Return all active (permanent + unexpired TTL) targets for a secret.
    #[must_use]
    pub fn active_targets(&self, secret_name: &str, now: i64) -> Vec<String> {
        let mut out = self.bindings.get(secret_name).cloned().unwrap_or_default();
        if let Some(list) = self.expiring_bindings.get(secret_name) {
            for item in list {
                if item.expires_at > now && !out.iter().any(|t| t == &item.target) {
                    out.push(item.target.clone());
                }
            }
        }
        out.sort();
        out
    }

    pub fn grant(&mut self, secret_name: &str, target: &str) {
        let entry = self.bindings.entry(secret_name.to_owned()).or_default();
        if !entry.iter().any(|t| t == target) {
            entry.push(target.to_owned());
            entry.sort();
        }
    }

    pub fn grant_with_expiry(&mut self, secret_name: &str, target: &str, expires_at: i64) {
        let now = now_unix_secs();
        let entry = self
            .expiring_bindings
            .entry(secret_name.to_owned())
            .or_default();
        entry.retain(|item| item.expires_at > now && item.target != target);
        entry.push(ExpiringBinding {
            target: target.to_owned(),
            expires_at,
        });
        entry.sort_by(|a, b| a.target.cmp(&b.target));
    }

    pub fn revoke(&mut self, secret_name: &str, target: &str) {
        if let Some(entry) = self.bindings.get_mut(secret_name) {
            entry.retain(|t| t != target);
            if entry.is_empty() {
                self.bindings.remove(secret_name);
            }
        }
        if let Some(entry) = self.expiring_bindings.get_mut(secret_name) {
            entry.retain(|item| item.target != target);
            if entry.is_empty() {
                self.expiring_bindings.remove(secret_name);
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
    write_lock: Mutex<()>,
}

impl BindingsStore {
    pub fn new(policy_dir: PathBuf, master_ikm: &[u8]) -> Result<Self, BindingsStoreError> {
        let keys = KeySet::derive(master_ikm)?;
        Ok(Self {
            file_path: policy_dir.join("bindings.sealed.json"),
            keys: RwLock::new(keys),
            write_lock: Mutex::new(()),
        })
    }

    pub fn reload_master_key(&self, master_ikm: &[u8]) -> Result<(), BindingsStoreError> {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let keys = KeySet::derive(master_ikm)?;
        if let Ok(mut guard) = self.keys.write() {
            *guard = keys;
        }
        Ok(())
    }

    pub fn load(&self) -> Result<SecretBindingsDocument, BindingsStoreError> {
        self.load_unlocked()
    }

    fn load_unlocked(&self) -> Result<SecretBindingsDocument, BindingsStoreError> {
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
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let keys = self.keys.read().map_err(|_| BindingsStoreError::Tampered)?;
        self.save_sealed(doc, &keys)
    }

    /// Re-seal the existing bindings file under a replacement master key.
    pub fn reseal_with_key(&self, new_master_ikm: &[u8]) -> Result<(), BindingsStoreError> {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !self.file_path.exists() {
            return Ok(());
        }
        let doc = self.load_unlocked()?;
        let new_keys = KeySet::derive(new_master_ikm)?;
        self.save_sealed(&doc, &new_keys)
    }

    fn save_sealed(
        &self,
        doc: &SecretBindingsDocument,
        keys: &KeySet,
    ) -> Result<(), BindingsStoreError> {
        let payload = serde_json::to_vec(doc).map_err(|_| BindingsStoreError::Tampered)?;
        let tag = seal_bytes(keys, BINDINGS_SEAL_PURPOSE, &payload)?;
        let env = SealedEnvelope {
            payload_b64: URL_SAFE_NO_PAD.encode(&payload),
            hmac_b64: URL_SAFE_NO_PAD.encode(tag),
        };
        let encoded = serde_json::to_vec_pretty(&env).map_err(|_| BindingsStoreError::Tampered)?;
        write_0600_atomic(&self.file_path, &encoded)?;
        Ok(())
    }

    /// Fail-closed helper: missing/tampered file yields no bindings.
    #[must_use]
    pub fn is_bound(&self, secret_name: &str, target: &str) -> bool {
        self.load()
            .map(|doc| doc.is_bound(secret_name, target))
            .unwrap_or(false)
    }

    #[must_use]
    pub fn is_bound_at(&self, secret_name: &str, target: &str, now: i64) -> bool {
        self.load()
            .map(|doc| doc.is_bound_at(secret_name, target, now))
            .unwrap_or(false)
    }

    pub fn grant(&self, secret_name: &str, target: &str) -> Result<(), BindingsStoreError> {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut doc = self.load_unlocked()?;
        doc.grant(secret_name, target);
        let keys = self.keys.read().map_err(|_| BindingsStoreError::Tampered)?;
        self.save_sealed(&doc, &keys)
    }

    pub fn grant_with_ttl(
        &self,
        secret_name: &str,
        target: &str,
        ttl_secs: i64,
    ) -> Result<(), BindingsStoreError> {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut doc = self.load_unlocked()?;
        let expires_at = now_unix_secs().saturating_add(ttl_secs.max(1));
        doc.grant_with_expiry(secret_name, target, expires_at);
        let keys = self.keys.read().map_err(|_| BindingsStoreError::Tampered)?;
        self.save_sealed(&doc, &keys)
    }

    pub fn revoke(&self, secret_name: &str, target: &str) -> Result<(), BindingsStoreError> {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut doc = self.load_unlocked()?;
        doc.revoke(secret_name, target);
        let keys = self.keys.read().map_err(|_| BindingsStoreError::Tampered)?;
        self.save_sealed(&doc, &keys)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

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

    #[test]
    fn expiring_bindings_enforce_scope_and_ttl_and_concurrent_grants_never_drop() {
        let dir = std::env::temp_dir().join(format!("coffer-bind-ttl-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store =
            Arc::new(BindingsStore::new(dir.clone(), b"bindings-ttl-key-32-bytes-ok!!!!").unwrap());
        let target = "local_process:/usr/bin/python3@/tmp/work";
        store.grant_with_ttl("tok", target, 600).unwrap();
        let now = now_unix_secs();
        assert!(store.is_bound_at("tok", target, now + 10));
        assert!(!store.is_bound_at("tok", target, now + 601));
        assert!(!store.is_bound_at("tok", "local_process:/bin/sh@/tmp/work", now + 10));

        let mut handles = Vec::new();
        for i in 0..16 {
            let store = Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                store
                    .grant("shared", &format!("provider:p{i}@https://example.com:443"))
                    .unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let doc = store.load().unwrap();
        assert_eq!(doc.bindings.get("shared").map(Vec::len), Some(16));
        let _ = fs::remove_dir_all(&dir);
    }
}
