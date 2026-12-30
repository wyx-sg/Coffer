//! HMAC-SHA256 sealed local risk policy store (`~/.axrel/local/policy/tools.sealed.json`).
//! Any tampering or corruption fails closed to `PolicyStoreError::Tampered` (caller forces `Destructive`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};

use axrel_domain::{CryptoError, KeySet, PolicyDocument, seal_bytes, verify_seal};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::fs_atomic::write_0600_atomic;

const POLICY_SEAL_PURPOSE: &str = "axrel-policy-seal/v1";

#[derive(Debug, Error)]
pub enum PolicyStoreError {
    #[error("policy crypto error: {0}")]
    Crypto(#[from] CryptoError),
    #[error("policy file tampered or corrupted")]
    Tampered,
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Serialize, Deserialize)]
struct SealedEnvelope {
    payload_b64: String,
    hmac_b64: String,
}

pub struct PolicyStore {
    file_path: PathBuf,
    sentinel_path: PathBuf,
    initialized: AtomicBool,
    keys: RwLock<KeySet>,
    write_lock: Mutex<()>,
}

impl PolicyStore {
    pub fn new(policy_dir: PathBuf, master_ikm: &[u8]) -> Result<Self, PolicyStoreError> {
        Self::new_with_existing_install(policy_dir, master_ikm, false)
    }

    /// Construct a sealed policy store, failing closed (`Tampered`) if an existing
    /// installation had both `tools.sealed.json` and its sentinel deleted before restart.
    pub fn new_with_existing_install(
        policy_dir: PathBuf,
        master_ikm: &[u8],
        existing_install: bool,
    ) -> Result<Self, PolicyStoreError> {
        let keys = KeySet::derive(master_ikm)?;
        let file_path = policy_dir.join("tools.sealed.json");
        let sentinel_path = policy_dir.join(".tools-policy.init");
        let bindings_exists = policy_dir.join("bindings.sealed.json").exists();
        let initialized = AtomicBool::new(
            file_path.exists() || sentinel_path.exists() || bindings_exists || existing_install,
        );
        Ok(Self {
            file_path,
            sentinel_path,
            initialized,
            keys: RwLock::new(keys),
            write_lock: Mutex::new(()),
        })
    }

    /// Seal an initial policy file on first daemon boot; fail closed if the
    /// sentinel indicates a policy file previously existed and was deleted.
    pub fn ensure_initialized(&self) -> Result<(), PolicyStoreError> {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.file_path.exists() {
            self.initialized.store(true, Ordering::Release);
            let _ = write_0600_atomic(&self.sentinel_path, b"v1\n");
            return Ok(());
        }
        if self.initialized.load(Ordering::Acquire) || self.sentinel_path.exists() {
            return Err(PolicyStoreError::Tampered);
        }
        let keys = self.keys.read().map_err(|_| PolicyStoreError::Tampered)?;
        self.save_sealed(&PolicyDocument::default(), &keys)
    }

    pub fn reload_master_key(&self, master_ikm: &[u8]) -> Result<(), PolicyStoreError> {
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

    /// Load and verify the sealed policy document.
    /// Fails closed (`Tampered`) if a previously initialized policy file was deleted or modified.
    pub fn load(&self) -> Result<PolicyDocument, PolicyStoreError> {
        self.load_unlocked()
    }

    fn load_unlocked(&self) -> Result<PolicyDocument, PolicyStoreError> {
        if !self.file_path.exists() {
            if self.initialized.load(Ordering::Acquire) || self.sentinel_path.exists() {
                return Err(PolicyStoreError::Tampered);
            }
            return Ok(PolicyDocument::default());
        }
        let raw = fs::read_to_string(&self.file_path)?;
        let env: SealedEnvelope =
            serde_json::from_str(&raw).map_err(|_| PolicyStoreError::Tampered)?;
        let payload = URL_SAFE_NO_PAD
            .decode(env.payload_b64.as_bytes())
            .map_err(|_| PolicyStoreError::Tampered)?;
        let tag = URL_SAFE_NO_PAD
            .decode(env.hmac_b64.as_bytes())
            .map_err(|_| PolicyStoreError::Tampered)?;
        {
            let keys = self.keys.read().map_err(|_| PolicyStoreError::Tampered)?;
            verify_seal(&keys, POLICY_SEAL_PURPOSE, &payload, &tag)
                .map_err(|_| PolicyStoreError::Tampered)?;
        }
        serde_json::from_slice(&payload).map_err(|_| PolicyStoreError::Tampered)
    }

    pub fn save(&self, doc: &PolicyDocument) -> Result<(), PolicyStoreError> {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let keys = self.keys.read().map_err(|_| PolicyStoreError::Tampered)?;
        self.save_sealed(doc, &keys)
    }

    /// Atomically load, mutate, and re-seal the policy document under an exclusive write lock.
    /// Skips disk writes and fsyncs when `mutate` leaves the document unchanged.
    pub fn update<F>(&self, mutate: F) -> Result<PolicyDocument, PolicyStoreError>
    where
        F: FnOnce(&mut PolicyDocument),
    {
        let _guard = self
            .write_lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut doc = self.load_unlocked()?;
        let before = doc.clone();
        mutate(&mut doc);
        if doc == before && self.file_path.exists() {
            return Ok(doc);
        }
        let keys = self.keys.read().map_err(|_| PolicyStoreError::Tampered)?;
        self.save_sealed(&doc, &keys)?;
        Ok(doc)
    }

    /// Re-seal the existing policy file under a replacement master key.
    pub fn reseal_with_key(&self, new_master_ikm: &[u8]) -> Result<(), PolicyStoreError> {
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

    fn save_sealed(&self, doc: &PolicyDocument, keys: &KeySet) -> Result<(), PolicyStoreError> {
        let payload = serde_json::to_vec(doc).map_err(|_| PolicyStoreError::Tampered)?;
        let tag = seal_bytes(keys, POLICY_SEAL_PURPOSE, &payload)?;
        let env = SealedEnvelope {
            payload_b64: URL_SAFE_NO_PAD.encode(&payload),
            hmac_b64: URL_SAFE_NO_PAD.encode(tag),
        };
        let encoded = serde_json::to_vec_pretty(&env).map_err(|_| PolicyStoreError::Tampered)?;
        write_0600_atomic(&self.file_path, &encoded)?;
        let _ = write_0600_atomic(&self.sentinel_path, b"v1\n");
        self.initialized.store(true, Ordering::Release);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axrel_domain::RiskLevel;
    use std::sync::Arc;

    #[test]
    fn sealed_policy_roundtrips_and_detects_tampering() {
        let dir = std::env::temp_dir().join(format!("axrel-pol-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = PolicyStore::new(dir.clone(), b"test-master-key-32-bytes-policy!").unwrap();

        let mut doc = PolicyDocument::default();
        doc.overrides
            .insert("jira:delete_issue".to_owned(), RiskLevel::Destructive);
        store.save(&doc).unwrap();
        assert_eq!(store.load().unwrap(), doc);

        // Simulate same-UID prompt-injected agent tampering with policy file.
        let path = dir.join("tools.sealed.json");
        let mut value: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        value["payload_b64"] = serde_json::Value::String("AAAA".to_owned());
        fs::write(&path, value.to_string()).unwrap();
        assert!(matches!(store.load(), Err(PolicyStoreError::Tampered)));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reseal_with_new_key_transfers_policy_to_replacement_key() {
        let dir = std::env::temp_dir().join(format!("axrel-pol-reseal-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let old_key = b"test-master-key-32-bytes-policy!";
        let new_key = b"replacement-master-key-32-bytes-!!";
        let store = PolicyStore::new(dir.clone(), old_key).unwrap();
        let mut doc = PolicyDocument::default();
        doc.overrides
            .insert("jira:delete_issue".to_owned(), RiskLevel::Destructive);
        store.save(&doc).unwrap();
        store.reseal_with_key(new_key).unwrap();
        assert!(matches!(store.load(), Err(PolicyStoreError::Tampered)));
        let reloaded = PolicyStore::new(dir.clone(), new_key).unwrap();
        assert_eq!(reloaded.load().unwrap(), doc);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_updates_preserve_all_policy_entries_without_corruption() {
        let dir = std::env::temp_dir().join(format!("axrel-pol-conc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store =
            Arc::new(PolicyStore::new(dir.clone(), b"test-master-key-32-bytes-policy!").unwrap());
        let mut handles = Vec::new();
        for i in 0..16 {
            let store = Arc::clone(&store);
            handles.push(std::thread::spawn(move || {
                store
                    .update(|doc| {
                        doc.disabled_tools.insert(format!("srv:tool_{i}"));
                    })
                    .unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        let final_doc = store.load().unwrap();
        assert_eq!(final_doc.disabled_tools.len(), 16);
        for i in 0..16 {
            assert!(final_doc.disabled_tools.contains(&format!("srv:tool_{i}")));
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_policy_file_after_init_fails_closed_as_tampered() {
        let dir = std::env::temp_dir().join(format!("axrel-pol-del-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = PolicyStore::new(dir.clone(), b"test-master-key-32-bytes-policy!").unwrap();
        store.ensure_initialized().unwrap();
        assert!(store.load().is_ok());

        // Deleting tools.sealed.json must fail closed in memory AND across fresh PolicyStore instances.
        fs::remove_file(dir.join("tools.sealed.json")).unwrap();
        assert!(matches!(store.load(), Err(PolicyStoreError::Tampered)));
        let fresh = PolicyStore::new(dir.clone(), b"test-master-key-32-bytes-policy!").unwrap();
        assert!(matches!(fresh.load(), Err(PolicyStoreError::Tampered)));
        assert!(matches!(
            fresh.ensure_initialized(),
            Err(PolicyStoreError::Tampered)
        ));

        // Deleting BOTH tools.sealed.json and .tools-policy.init on an existing install
        // must still fail closed on restart.
        let _ = fs::remove_file(dir.join(".tools-policy.init"));
        let restart = PolicyStore::new_with_existing_install(
            dir.clone(),
            b"test-master-key-32-bytes-policy!",
            true,
        )
        .unwrap();
        assert!(matches!(restart.load(), Err(PolicyStoreError::Tampered)));
        assert!(matches!(
            restart.ensure_initialized(),
            Err(PolicyStoreError::Tampered)
        ));

        let _ = fs::remove_dir_all(&dir);
    }
}
