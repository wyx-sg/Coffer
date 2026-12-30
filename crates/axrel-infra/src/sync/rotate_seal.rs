//! Approval seal file (`approvals.sealed.json`) resealing during master-key rotation & recovery.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use axrel_domain::{KeySet, seal_bytes, verify_seal};
use serde::{Deserialize, Serialize};

use crate::sync::{SyncError, fs_util};

const APPROVALS_SEAL_PURPOSE: &str = "axrel-approvals-seal/v1";

#[derive(Debug, Serialize, Deserialize)]
struct ApprovalsSealedEnvelope {
    version: u8,
    payload_b64: String,
    mac_hex: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ApprovalsSealDoc {
    #[serde(default)]
    consumed: BTreeMap<String, i64>,
    #[serde(default)]
    pending_macs: BTreeMap<String, (String, i64)>,
}

fn rotate_err(detail: impl Into<String>, next: &str) -> SyncError {
    SyncError::new("rotate_secret_failed", detail.into(), next)
}

fn decode_hex_bytes(raw: &str) -> Option<Vec<u8>> {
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

fn encode_hex_bytes(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

pub(crate) fn reseal_approvals_file(
    path: &Path,
    old_keys: &KeySet,
    new_keys: &KeySet,
) -> Result<(), SyncError> {
    let raw = fs::read_to_string(path).map_err(|err| {
        rotate_err(
            err.to_string(),
            "Check permissions on ~/.axrel/local/policy",
        )
    })?;
    let env: ApprovalsSealedEnvelope = serde_json::from_str(&raw).map_err(|_| {
        rotate_err(
            format!("{} is malformed", path.display()),
            "Restore the local sealed approval file from backup",
        )
    })?;
    let payload = decode_hex_bytes(&env.payload_b64).ok_or_else(|| {
        rotate_err(
            format!("{} payload is malformed", path.display()),
            "Restore the local sealed approval file from backup",
        )
    })?;
    let tag = decode_hex_bytes(&env.mac_hex).ok_or_else(|| {
        rotate_err(
            format!("{} seal is malformed", path.display()),
            "Restore the local sealed approval file from backup",
        )
    })?;
    verify_seal(old_keys, APPROVALS_SEAL_PURPOSE, &payload, &tag).map_err(|_| {
        rotate_err(
            format!("{} failed seal verification", path.display()),
            "Restore the local sealed approval file from backup",
        )
    })?;
    let mut doc: ApprovalsSealDoc = serde_json::from_slice(&payload).map_err(|_| {
        rotate_err(
            format!("{} JSON is malformed", path.display()),
            "Restore the local sealed approval file from backup",
        )
    })?;
    doc.pending_macs.clear();
    let new_payload = serde_json::to_vec(&doc)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
    let new_tag = seal_bytes(new_keys, APPROVALS_SEAL_PURPOSE, &new_payload)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
    let next = ApprovalsSealedEnvelope {
        version: 1,
        payload_b64: encode_hex_bytes(&new_payload),
        mac_hex: encode_hex_bytes(&new_tag),
    };
    let text = serde_json::to_vec_pretty(&next)
        .map_err(|err| rotate_err(err.to_string(), "Retry rotating the vault key"))?;
    fs_util::atomic_write_mode(path, &text, Some(0o600)).map_err(|err| {
        rotate_err(
            err.to_string(),
            "Check permissions on ~/.axrel/local/policy",
        )
    })
}
