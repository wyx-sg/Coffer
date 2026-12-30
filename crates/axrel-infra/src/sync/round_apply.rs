//! CAS-verified worktree application of L→M changes with apply-stash safety,
//! atomic replacement, rollback and deferred-apply reporting.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use axrel_domain::sync_layout::validate_symlink_target;

use crate::paths::AxrelPaths;
use crate::sync::SyncError;
use crate::sync::fs_util;
use crate::sync::git::{self, TreeEntry};
use crate::sync::records;
use crate::sync::round_apply_verify::{
    check_ancestors_for_new, dir_contains_unexpected, validate_entry_bytes,
};
use crate::sync::round_settle::git_err;
use crate::sync::safe_path::{
    check_no_symlink_ancestors, check_parent_components, safe_join, validate_symlink_chain_in_vault,
};

pub struct ApplyOutcome {
    pub applied: usize,
    pub deferred: bool,
    pub detail: Option<String>,
}

struct Change {
    path: String,
    old: Option<TreeEntry>,
    new: Option<TreeEntry>,
    old_bytes: Option<Vec<u8>>,
    new_bytes: Option<Vec<u8>>,
}

fn read_worktree_bytes(full: &Path, mode: &str) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(full).ok()?;
    if mode == "120000" {
        if !meta.file_type().is_symlink() {
            return None;
        }
        let target = fs::read_link(full).ok()?;
        Some(target.to_string_lossy().into_owned().into_bytes())
    } else {
        if !meta.is_file() {
            return None;
        }
        fs::read(full).ok()
    }
}

fn verify_change(
    vault: &Path,
    path: &str,
    old: Option<&TreeEntry>,
    new: Option<&TreeEntry>,
    from_entries: &BTreeMap<String, TreeEntry>,
    to_entries: &BTreeMap<String, TreeEntry>,
) -> Result<Result<Change, String>, SyncError> {
    let full = safe_join(vault, path)?;
    if let Err(detail) = check_no_symlink_ancestors(vault, path) {
        return Ok(Err(format!("{detail}: {path}")));
    }
    if new.is_some()
        && let Err(detail) = check_ancestors_for_new(vault, path, from_entries, to_entries)?
    {
        return Ok(Err(detail));
    }
    match old {
        Some(old_entry) => {
            let Some(current) = read_worktree_bytes(&full, &old_entry.mode) else {
                return Ok(Err(format!("worktree file missing or unreadable: {path}")));
            };
            let old_blob = git::cat_blob(vault, &old_entry.sha).map_err(git_err)?;
            if current != old_blob {
                return Ok(Err(format!("worktree file changed during sync: {path}")));
            }
            let new_bytes = match new {
                Some(entry) => {
                    let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
                    validate_entry_bytes(path, entry, &bytes)?;
                    Some(bytes)
                }
                None => None,
            };
            Ok(Ok(Change {
                path: path.to_owned(),
                old: Some(old_entry.clone()),
                new: new.cloned(),
                old_bytes: Some(current),
                new_bytes,
            }))
        }
        None => {
            match fs::symlink_metadata(&full) {
                Ok(meta) if meta.is_dir() => {
                    let prefix = format!("{path}/");
                    let has_removed_child = from_entries
                        .keys()
                        .any(|p| p.starts_with(&prefix) && !to_entries.contains_key(p));
                    let has_to_child = to_entries.keys().any(|p| p.starts_with(&prefix));
                    if !has_removed_child
                        || has_to_child
                        || dir_contains_unexpected(vault, path, from_entries)
                    {
                        return Ok(Err(format!("worktree path appeared during sync: {path}")));
                    }
                }
                Ok(_) => return Ok(Err(format!("worktree path appeared during sync: {path}"))),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Ok(Err(format!("worktree path unreadable during sync: {path}"))),
            }
            let new_bytes = match new {
                Some(entry) => {
                    let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
                    validate_entry_bytes(path, entry, &bytes)?;
                    Some(bytes)
                }
                None => None,
            };
            Ok(Ok(Change {
                path: path.to_owned(),
                old: None,
                new: new.cloned(),
                old_bytes: None,
                new_bytes,
            }))
        }
    }
}

pub(crate) fn write_regular_atomic(
    full: &Path,
    bytes: &[u8],
    mode: &str,
    tmp_dir: &Path,
    private_mode: bool,
) -> Result<(), String> {
    fs::create_dir_all(tmp_dir).map_err(|e| e.to_string())?;
    let temp = fs_util::unique_temp_path(&tmp_dir.join("apply-file"));
    let result = (|| -> Result<(), String> {
        use std::io::Write as _;
        #[cfg(unix)]
        let mut file = {
            use std::os::unix::fs::OpenOptionsExt as _;
            let perms = if private_mode {
                0o600
            } else if mode == "100755" {
                0o755
            } else {
                0o644
            };
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(perms)
                .open(&temp)
                .map_err(|e| e.to_string())?
        };
        #[cfg(not(unix))]
        let mut file = {
            let _ = (mode, private_mode);
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)
                .map_err(|e| e.to_string())?
        };
        file.write_all(bytes).map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        fs::rename(&temp, full).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn write_symlink_atomic(full: &Path, target: &str, tmp_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(tmp_dir).map_err(|e| e.to_string())?;
    let temp = fs_util::unique_temp_path(&tmp_dir.join("apply-link"));
    #[cfg(unix)]
    let result = (|| -> Result<(), String> {
        std::os::unix::fs::symlink(target, &temp).map_err(|e| e.to_string())?;
        fs::rename(&temp, full).map_err(|e| e.to_string())
    })();
    #[cfg(not(unix))]
    let result = (|| -> Result<(), String> {
        fs::write(&temp, target.as_bytes()).map_err(|e| e.to_string())?;
        fs::rename(&temp, full).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn remove_path(full: &Path) -> Result<(), String> {
    match fs::symlink_metadata(full) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(full).map_err(|e| e.to_string()),
        Ok(_) => fs::remove_file(full).map_err(|e| e.to_string()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.to_string()),
    }
}

fn apply_change(change: &Change, vault: &Path, tmp_dir: &Path) -> Result<(), String> {
    let full = safe_join(vault, &change.path).map_err(|e| e.message)?;
    if let Some(new_entry) = &change.new {
        check_parent_components(vault, &change.path)?;
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if let Ok(meta) = fs::symlink_metadata(&full)
            && meta.is_dir()
        {
            fs::remove_dir_all(&full).map_err(|e| e.to_string())?;
        }
        let bytes = change
            .new_bytes
            .as_deref()
            .ok_or_else(|| "missing new blob bytes".to_owned())?;
        if new_entry.mode == "120000" {
            let target = String::from_utf8(bytes.to_vec())
                .map_err(|_| "symlink target is not UTF-8".to_owned())?;
            validate_symlink_target(&change.path, &target)?;
            validate_symlink_chain_in_vault(vault, &change.path, &target)
                .map_err(|err| err.message)?;
            write_symlink_atomic(&full, &target, tmp_dir)?;
        } else {
            let private = change.path.starts_with("secrets/");
            write_regular_atomic(&full, bytes, &new_entry.mode, tmp_dir, private)?;
        }
    } else {
        remove_path(&full)?;
    }
    Ok(())
}

fn rollback_change(change: &Change, vault: &Path, tmp_dir: &Path) -> Result<(), String> {
    let full = safe_join(vault, &change.path).map_err(|e| e.message)?;
    match (&change.old, &change.old_bytes) {
        (Some(old_entry), Some(old_bytes)) => {
            check_parent_components(vault, &change.path)?;
            if let Some(parent) = full.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            if let Ok(meta) = fs::symlink_metadata(&full)
                && meta.is_dir()
            {
                fs::remove_dir_all(&full).map_err(|e| e.to_string())?;
            }
            if old_entry.mode == "120000" {
                let target = String::from_utf8_lossy(old_bytes).into_owned();
                write_symlink_atomic(&full, &target, tmp_dir)?;
            } else {
                let private = change.path.starts_with("secrets/");
                write_regular_atomic(&full, old_bytes, &old_entry.mode, tmp_dir, private)?;
            }
        }
        _ => remove_path(&full)?,
    }
    Ok(())
}

/// Recover pre-images from any leftover `local/sync/apply-stash/<round_id>` left behind
/// by a SIGKILL/crash mid-apply so partially applied remote files are never committed as local edits.
fn rollback_all(applied: &[&Change], vault: &Path, tmp_dir: &Path) {
    for prior in applied.iter().rev() {
        let _ = rollback_change(prior, vault, tmp_dir);
    }
}

/// Apply changes from `from_commit` to `to_commit` only if the worktree still matches `from`.
pub fn apply_to_worktree(
    paths: &AxrelPaths,
    round_id: &str,
    from_commit: &str,
    to_commit: &str,
) -> Result<ApplyOutcome, SyncError> {
    if from_commit == to_commit {
        return Ok(ApplyOutcome {
            applied: 0,
            deferred: false,
            detail: None,
        });
    }
    let vault = paths.vault_dir();
    let from_entries: BTreeMap<String, TreeEntry> = git::ls_tree(&vault, from_commit)
        .map_err(git_err)?
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let to_entries: BTreeMap<String, TreeEntry> = git::ls_tree(&vault, to_commit)
        .map_err(git_err)?
        .into_iter()
        .map(|e| (e.path.clone(), e))
        .collect();
    let mut keys: BTreeSet<String> = from_entries.keys().cloned().collect();
    keys.extend(to_entries.keys().cloned());
    let mut changes: Vec<Change> = Vec::new();
    for path in keys {
        let (old, new) = (from_entries.get(&path), to_entries.get(&path));
        if old == new {
            continue;
        }
        match verify_change(&vault, &path, old, new, &from_entries, &to_entries)? {
            Ok(change) => changes.push(change),
            Err(detail) => {
                return Ok(ApplyOutcome {
                    applied: 0,
                    deferred: true,
                    detail: Some(detail),
                });
            }
        }
    }
    changes.sort_by_key(|a| (a.new.is_some(), a.path.clone()));
    for change in &changes {
        if let Some(old_bytes) = &change.old_bytes {
            records::write_apply_stash(paths, round_id, &change.path, old_bytes).map_err(
                |err| {
                    SyncError::new(
                        "sync_stash_failed",
                        err,
                        "Check ~/.axrel/local/sync permissions",
                    )
                },
            )?;
        }
    }
    let tmp_dir = paths.sync_dir().join("tmp");
    let mut applied: Vec<&Change> = Vec::new();
    for change in &changes {
        applied.push(change);
        if let Err(err) = apply_change(change, &vault, &tmp_dir) {
            rollback_all(&applied, &vault, &tmp_dir);
            return Err(SyncError::new(
                "sync_apply_failed",
                err,
                "Inspect ~/.axrel/vault and retry sync",
            ));
        }
    }
    for change in &changes {
        if let Some(new_entry) = &change.new
            && new_entry.mode == "120000"
            && let Some(bytes) = change.new_bytes.as_deref()
            && let Ok(target) = std::str::from_utf8(bytes)
            && let Err(err) = validate_symlink_chain_in_vault(&vault, &change.path, target)
        {
            rollback_all(&applied, &vault, &tmp_dir);
            return Err(err);
        }
    }
    if let Err(err) = git::update_head(&vault, to_commit, Some(from_commit)) {
        rollback_all(&applied, &vault, &tmp_dir);
        return Err(git_err(err));
    }
    if let Err(err) = git::read_tree(&vault, to_commit) {
        let _ = git::update_head(&vault, from_commit, Some(to_commit));
        rollback_all(&applied, &vault, &tmp_dir);
        return Err(git_err(err));
    }
    let _ = fs::remove_dir_all(paths.sync_dir().join("apply-stash").join(round_id));
    Ok(ApplyOutcome {
        applied: changes.len(),
        deferred: false,
        detail: None,
    })
}
