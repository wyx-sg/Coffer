//! Key-differs guard: keep local wrong-key secret edits out of the outbound commit.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use crate::sync::SyncError;
use crate::sync::git::{self, TreeEntry};
use crate::sync::round_settle::git_err;
use crate::sync::safe_path::check_parent_components;

pub(crate) fn unstage_secret_changes(
    vault: &Path,
    base: &BTreeMap<String, TreeEntry>,
    staged: &BTreeMap<String, TreeEntry>,
) -> Result<(), SyncError> {
    let mut paths = Vec::new();
    for (path, entry) in staged {
        if !path.starts_with("secrets/") {
            continue;
        }
        let unchanged = base
            .get(path)
            .map(|old| old.sha == entry.sha)
            .unwrap_or(false);
        if !unchanged {
            paths.push(path.clone());
        }
    }
    for (path, base_entry) in base {
        if !path.starts_with("secrets/") {
            continue;
        }
        let unchanged = staged
            .get(path)
            .is_some_and(|entry| entry.sha == base_entry.sha);
        if !unchanged && !paths.contains(path) {
            paths.push(path.clone());
        }
    }
    paths.sort();
    paths.dedup();
    git::unstage_paths(vault, &paths).map_err(git_err)?;
    for (path, entry) in base {
        if !path.starts_with("secrets/") {
            continue;
        }
        let full = crate::sync::safe_path::safe_join(vault, path)?;
        if fs::symlink_metadata(&full).is_ok() {
            continue;
        }
        let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
        check_parent_components(vault, path).map_err(|detail| {
            SyncError::new(
                "sync_unsafe_path",
                detail,
                "Inspect ~/.coffer/vault with Git",
            )
        })?;
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        }
        crate::sync::fs_util::atomic_write_mode(&full, &bytes, Some(0o600)).map_err(|err| {
            SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
        })?;
    }
    Ok(())
}
