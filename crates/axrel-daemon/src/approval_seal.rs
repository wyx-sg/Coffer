//! HMAC-sealed replay-prevention & pending-row authenticity store for approvals.
//! Defends against same-UID SQLite mutations (`UPDATE approvals SET consumed_at = NULL`
//! or forged pending rows inserted directly into `runs.db`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use axrel_domain::{
    KeySet, PendingApprovalFields, compute_pending_approval_mac, seal_bytes, verify_seal,
};
use axrel_infra::fs_atomic::write_0600_atomic;
use axrel_infra::sqlite_approvals::ApprovalRow;
use serde::{Deserialize, Serialize};

const SEAL_PURPOSE: &str = "axrel-approvals-seal/v1";

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct ApprovalSealDoc {
    /// `"{approval_id}\0{nonce}"` -> `expires_at`
    #[serde(default)]
    consumed: BTreeMap<String, i64>,
    /// `approval_id` -> `(mac_hex, expires_at)`
    #[serde(default)]
    pending_macs: BTreeMap<String, (String, i64)>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SealedEnvelope {
    version: u8,
    payload_b64: String,
    mac_hex: String,
}

pub(crate) struct ApprovalSealStore {
    file_path: Option<PathBuf>,
    keys: Arc<RwLock<KeySet>>,
    state: Mutex<ApprovalSealDoc>,
    /// Grants issued during this live daemon process lifetime (never persisted).
    /// Blocks snapshot-rollback / delete + restart replay of pre-boot grants.
    issued_this_boot: Mutex<BTreeSet<String>>,
    /// True when `approvals.sealed.json` existed on disk at startup but failed
    /// I/O, JSON, or HMAC verification. Fail-closed on all approval operations
    /// until repaired and reloaded.
    tampered: AtomicBool,
}

impl ApprovalSealStore {
    #[must_use]
    pub(crate) fn new(file_path: Option<PathBuf>, keys: Arc<RwLock<KeySet>>) -> Self {
        let (initial, tampered) = match file_path.as_ref() {
            Some(path) if path.exists() => match load_sealed(path, &keys) {
                Some(doc) => (doc, false),
                None => (ApprovalSealDoc::default(), true),
            },
            _ => (ApprovalSealDoc::default(), false),
        };
        Self {
            file_path,
            keys,
            state: Mutex::new(initial),
            issued_this_boot: Mutex::new(BTreeSet::new()),
            tampered: AtomicBool::new(tampered),
        }
    }

    fn is_tampered(&self) -> bool {
        self.tampered.load(Ordering::Acquire)
    }

    fn grant_key(id: &str, nonce: &str) -> String {
        format!("{id}\0{nonce}")
    }

    pub(crate) fn record_issued_this_boot(&self, id: &str, nonce: &str) {
        let mut guard = self
            .issued_this_boot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.insert(Self::grant_key(id, nonce));
    }

    #[must_use]
    pub(crate) fn was_issued_this_boot(&self, id: &str, nonce: &str) -> bool {
        if self.is_tampered() {
            return false;
        }
        let guard = self
            .issued_this_boot
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.contains(&Self::grant_key(id, nonce))
    }

    fn fields_of(row: &ApprovalRow) -> PendingApprovalFields<'_> {
        PendingApprovalFields {
            id: &row.id,
            kind: &row.kind,
            tool: &row.tool,
            env: &row.env,
            summary: &row.summary,
            target_digest: &row.target_digest,
            nonce: row.nonce.as_deref().unwrap_or(""),
            expires_at: row.expires_at,
        }
    }

    pub(crate) fn record_pending(&self, row: &ApprovalRow, now: i64) -> Result<(), String> {
        if self.is_tampered() {
            return Err("approval seal store is tampered or unreadable".to_owned());
        }
        let mac = {
            let keys = self
                .keys
                .read()
                .map_err(|_| "approval key lock poisoned".to_owned())?;
            compute_pending_approval_mac(&keys, &Self::fields_of(row)).map_err(|e| e.to_string())?
        };
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_expired(&mut guard, now);
        guard
            .pending_macs
            .insert(row.id.clone(), (mac, row.expires_at));
        self.persist_locked(&guard)
    }

    #[must_use]
    pub(crate) fn verify_pending(&self, row: &ApprovalRow) -> bool {
        if self.is_tampered() {
            return false;
        }
        let expected_mac = {
            let guard = self
                .state
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.pending_macs.get(&row.id).map(|(mac, _)| mac.clone())
        };
        let Some(expected) = expected_mac else {
            return false;
        };
        let Ok(keys) = self.keys.read() else {
            return false;
        };
        let Ok(actual) = compute_pending_approval_mac(&keys, &Self::fields_of(row)) else {
            return false;
        };
        constant_time_eq(expected.as_bytes(), actual.as_bytes())
    }

    pub(crate) fn clear_pending(&self, id: &str, now: i64) {
        if self.is_tampered() {
            return;
        }
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_expired(&mut guard, now);
        if guard.pending_macs.remove(id).is_some() {
            let _ = self.persist_locked(&guard);
        }
    }

    #[must_use]
    pub(crate) fn is_consumed(&self, id: &str, nonce: &str) -> bool {
        if self.is_tampered() {
            return true;
        }
        let key = Self::grant_key(id, nonce);
        let guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.consumed.contains_key(&key)
    }

    /// Atomically check-and-mark `(id, nonce)` as consumed and durably persist before returning.
    /// Returns `Ok(false)` if already consumed, or `Err(...)` if the seal store is tampered or unwritable.
    pub(crate) fn try_mark_consumed(
        &self,
        id: &str,
        nonce: &str,
        expires_at: i64,
        now: i64,
    ) -> Result<bool, String> {
        if self.is_tampered() {
            return Err("approval seal store is tampered or unreadable".to_owned());
        }
        let key = Self::grant_key(id, nonce);
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        prune_expired(&mut guard, now);
        if guard.consumed.contains_key(&key) {
            return Ok(false);
        }
        guard.consumed.insert(key.clone(), expires_at);
        if let Err(err) = self.persist_locked(&guard) {
            guard.consumed.remove(&key);
            return Err(format!("failed to persist consumed approval seal: {err}"));
        }
        Ok(true)
    }

    /// Reload or re-seal the approval seal store after master-key rotation/import/recovery.
    /// If `approvals.sealed.json` on disk already verifies under the new `keys` (e.g. after
    /// `reseal_local_stores` or `recover_interrupted_rotation`), reloads it and clears `tampered`.
    pub(crate) fn reseal(&self) -> Result<(), String> {
        let mut guard = self
            .state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(path) = self.file_path.as_ref()
            && path.exists()
            && let Some(loaded) = load_sealed(path, &self.keys)
        {
            *guard = loaded;
            self.tampered.store(false, Ordering::Release);
            return Ok(());
        }
        if self.is_tampered() {
            return Err("approval seal store is tampered or unreadable".to_owned());
        }
        guard.pending_macs.clear();
        self.persist_locked(&guard)
    }

    fn persist_locked(&self, doc: &ApprovalSealDoc) -> Result<(), String> {
        let Some(path) = &self.file_path else {
            return Ok(());
        };
        let keys = self
            .keys
            .read()
            .map_err(|_| "approval key lock poisoned".to_owned())?;
        let payload = serde_json::to_vec(doc).map_err(|e| e.to_string())?;
        let mac = seal_bytes(&keys, SEAL_PURPOSE, &payload).map_err(|e| e.to_string())?;
        let env = SealedEnvelope {
            version: 1,
            payload_b64: encode_hex(&payload),
            mac_hex: encode_hex(&mac),
        };
        let encoded = serde_json::to_vec_pretty(&env).map_err(|e| e.to_string())?;
        write_0600_atomic(path, &encoded).map_err(|e| e.to_string())
    }
}

fn prune_expired(doc: &mut ApprovalSealDoc, now: i64) {
    let cutoff = now.saturating_sub(60);
    doc.consumed.retain(|_, exp| *exp >= cutoff);
    doc.pending_macs.retain(|_, (_, exp)| *exp >= cutoff);
}

fn load_sealed(path: &PathBuf, keys: &Arc<RwLock<KeySet>>) -> Option<ApprovalSealDoc> {
    let raw = std::fs::read_to_string(path).ok()?;
    let env: SealedEnvelope = serde_json::from_str(&raw).ok()?;
    let payload = decode_hex(&env.payload_b64)?;
    let mac_bytes = decode_hex(&env.mac_hex)?;
    let guard = keys.read().ok()?;
    if verify_seal(&guard, SEAL_PURPOSE, &payload, &mac_bytes).is_err() {
        return None;
    }
    serde_json::from_slice(&payload).ok()
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn decode_hex(raw: &str) -> Option<Vec<u8>> {
    if !raw.len().is_multiple_of(2) || !raw.is_ascii() {
        return None;
    }
    let mut out = Vec::with_capacity(raw.len() / 2);
    for chunk in raw.as_bytes().chunks(2) {
        let s = std::str::from_utf8(chunk).ok()?;
        out.push(u8::from_str_radix(s, 16).ok()?);
    }
    Some(out)
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}
