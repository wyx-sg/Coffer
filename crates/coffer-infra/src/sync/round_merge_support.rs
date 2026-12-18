//! Support helpers for merge conflict side metadata and invalid-TOML resolution.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use coffer_domain::sync_conflict::{SyncSide, pick_newer};
use coffer_domain::sync_layout::is_binary_bytes;
use coffer_ipc::SyncConflictSide;

use crate::sync::SyncError;
use crate::sync::git::{self, TreeEntry};
use crate::sync::records::{self, ConflictRecord};
use crate::sync::round_settle::git_err;

pub(super) fn side_info(
    vault: &Path,
    rev: &str,
    path: &str,
    entry: Option<&TreeEntry>,
) -> SyncConflictSide {
    let (at, machine, commit) = match git::last_change(vault, rev, path) {
        Some((at, machine, commit)) => (at, machine, commit),
        None => (0, String::new(), rev.to_owned()),
    };
    SyncConflictSide {
        machine,
        commit,
        blob: entry.map(|e| e.sha.clone()).unwrap_or_default(),
        at,
        deleted: entry.is_none(),
    }
}

pub(super) fn blobs_look_binary(
    vault: &Path,
    left: Option<&TreeEntry>,
    right: Option<&TreeEntry>,
) -> bool {
    for entry in [left, right].into_iter().flatten() {
        if let Ok(bytes) = git::cat_blob(vault, &entry.sha) {
            if is_binary_bytes(&bytes) {
                return true;
            }
        }
    }
    false
}

pub(super) fn conflict_file_override(
    vault: &Path,
    record: &ConflictRecord,
    overrides: &mut BTreeMap<String, Option<TreeEntry>>,
) -> Result<(), SyncError> {
    let content = toml::to_string(record).map_err(|err| {
        SyncError::new("sync_conflict_record_failed", err.to_string(), "Retry sync")
    })?;
    let sha = git::hash_object(vault, content.as_bytes()).map_err(git_err)?;
    let path = format!(".coffer/conflicts/{}.toml", record.id);
    overrides.insert(
        path.clone(),
        Some(TreeEntry {
            mode: "100644".to_owned(),
            sha,
            path,
        }),
    );
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_invalid_toml(
    vault: &Path,
    left: &str,
    right: &str,
    path: &str,
    round_id: &str,
    overrides: &mut BTreeMap<String, Option<TreeEntry>>,
    conflicts: &mut Vec<ConflictRecord>,
) -> Result<(), SyncError> {
    let left_entry = git::ls_tree_path(vault, left, path).map_err(git_err)?;
    let right_entry = git::ls_tree_path(vault, right, path).map_err(git_err)?;
    let left_side = side_info(vault, left, path, left_entry.as_ref());
    let right_side = side_info(vault, right, path, right_entry.as_ref());
    let valid_entry = |entry: &Option<TreeEntry>| -> bool {
        match entry {
            None => true,
            Some(entry) => git::cat_blob(vault, &entry.sha).is_ok_and(|bytes| {
                toml::from_str::<toml::Value>(&String::from_utf8_lossy(&bytes)).is_ok()
            }),
        }
    };
    let left_valid = valid_entry(&left_entry);
    let right_valid = valid_entry(&right_entry);
    let left_wins = if left_valid != right_valid {
        left_valid
    } else {
        pick_newer(
            left_side.at,
            &left_side.machine,
            &left_side.commit,
            right_side.at,
            &right_side.machine,
            &right_side.commit,
        ) == SyncSide::Left
    };
    let (kept_side, other_side, kept_entry) = if left_wins {
        (left_side, right_side, left_entry)
    } else {
        (right_side, left_side, right_entry)
    };
    overrides.insert(path.to_owned(), kept_entry);
    let record = records::create_conflict_record(
        path,
        "invalid_merge",
        kept_side,
        other_side,
        None,
        round_id,
    );
    conflict_file_override(vault, &record, overrides)?;
    conflicts.push(record);
    Ok(())
}

pub(super) fn find_invalid_toml(
    vault: &Path,
    tree: &str,
    protected: &BTreeSet<String>,
    modified_toml: &BTreeSet<String>,
) -> Result<Option<String>, SyncError> {
    let entries = git::ls_tree(vault, tree).map_err(git_err)?;
    for entry in entries {
        if !entry.path.ends_with(".toml")
            || protected.contains(&entry.path)
            || !modified_toml.contains(&entry.path)
        {
            continue;
        }
        let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
        let text = String::from_utf8_lossy(&bytes);
        if toml::from_str::<toml::Value>(&text).is_err() {
            return Ok(Some(entry.path));
        }
    }
    Ok(None)
}
