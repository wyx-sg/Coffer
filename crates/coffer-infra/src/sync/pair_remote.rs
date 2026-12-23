//! Read-only pairing request and machine descriptor readers from `FETCH_HEAD`.
//!
//! These helpers let an already-synced Mac inspect a pending pairing request
//! fetched from the remote without merging untrusted commits or writing trust.

use std::path::Path;

use crate::sync::git;
use crate::sync::pair_codec::{PairRequestFile, valid_id};
use crate::sync::state::MachineFile;

const KEYSHARES_PREFIX: &str = ".coffer/keyshares/";
const REQUEST_SUFFIX: &str = ".request.json";

fn parse_request(entry_id: &str, raw: &[u8]) -> Option<PairRequestFile> {
    let text = String::from_utf8_lossy(raw);
    let request = serde_json::from_str::<PairRequestFile>(&text).ok()?;
    if request.machine_id != entry_id
        || request.device_pubkey.trim().is_empty()
        || request.pairing_pubkey.trim().is_empty()
    {
        return None;
    }
    Some(request)
}

#[must_use]
pub fn list_remote_requests(vault: &Path) -> Vec<PairRequestFile> {
    let Ok(entries) = git::ls_tree(vault, "FETCH_HEAD") else {
        return Vec::new();
    };
    let mut requests = Vec::new();
    for entry in entries {
        let Some(rest) = entry.path.strip_prefix(KEYSHARES_PREFIX) else {
            continue;
        };
        let Some(entry_id) = rest.strip_suffix(REQUEST_SUFFIX) else {
            continue;
        };
        if !valid_id(entry_id) {
            continue;
        }
        let Ok(raw) = git::cat_blob(vault, &entry.sha) else {
            continue;
        };
        if let Some(request) = parse_request(entry_id, &raw) {
            requests.push(request);
        }
    }
    requests
}

#[must_use]
pub fn read_remote_request(vault: &Path, request_id: &str) -> Option<PairRequestFile> {
    if !valid_id(request_id) {
        return None;
    }
    let entries = git::ls_tree(vault, "FETCH_HEAD").ok()?;
    let target = format!("{KEYSHARES_PREFIX}{request_id}{REQUEST_SUFFIX}");
    let entry = entries.into_iter().find(|entry| entry.path == target)?;
    let raw = git::cat_blob(vault, &entry.sha).ok()?;
    parse_request(request_id, &raw)
}

#[must_use]
pub fn read_remote_machine(vault: &Path, machine_id: &str) -> Option<MachineFile> {
    if !valid_id(machine_id) {
        return None;
    }
    let entries = git::ls_tree(vault, "FETCH_HEAD").ok()?;
    let target = format!(".coffer/machines/{machine_id}.toml");
    let entry = entries.into_iter().find(|entry| entry.path == target)?;
    let raw = git::cat_blob(vault, &entry.sha).ok()?;
    let text = String::from_utf8_lossy(&raw);
    toml::from_str::<MachineFile>(&text).ok()
}

#[must_use]
pub fn read_remote_keyshare(vault: &Path, machine_id: &str) -> Option<String> {
    if !valid_id(machine_id) {
        return None;
    }
    let entries = git::ls_tree(vault, "FETCH_HEAD").ok()?;
    let target = format!("{KEYSHARES_PREFIX}{machine_id}.bin");
    let entry = entries.into_iter().find(|entry| entry.path == target)?;
    let raw = git::cat_blob(vault, &entry.sha).ok()?;
    String::from_utf8(raw).ok()
}
