//! CAS-verified worktree application of L→M changes with apply-stash safety.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::paths::CofferPaths;
use crate::sync::SyncError;
use crate::sync::git::{self, TreeEntry};
use crate::sync::records;
use crate::sync::round_settle::git_err;

pub struct ApplyOutcome {
    pub applied: usize,
    pub deferred: bool,
    pub detail: Option<String>,
}

struct Change {
    path: String,
    new: Option<TreeEntry>,
    old_bytes: Option<Vec<u8>>,
    new_bytes: Option<Vec<u8>>,
}

fn safe_join(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    let mut out = vault.to_path_buf();
    let mut components = 0usize;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(part) => {
                out.push(part);
                components += 1;
            }
            _ => {
                return Err(SyncError::new(
                    "sync_unsafe_path",
                    format!("Unsafe path in Git tree: {rel}"),
                    "Inspect ~/.coffer/vault with Git",
                ));
            }
        }
    }
    if components == 0 {
        return Err(SyncError::new(
            "sync_unsafe_path",
            "Empty path in Git tree",
            "Inspect ~/.coffer/vault with Git",
        ));
    }
    Ok(out)
}

fn read_worktree_bytes(full: &Path, mode: Option<&str>) -> Option<Vec<u8>> {
    if mode == Some("120000") {
        let target = fs::read_link(full).ok()?;
        Some(target.to_string_lossy().into_owned().into_bytes())
    } else {
        fs::read(full).ok()
    }
}

fn is_symlink_path(full: &Path) -> bool {
    fs::symlink_metadata(full)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false)
}

fn verify_change(
    vault: &Path,
    path: &str,
    old: Option<&TreeEntry>,
    new: Option<&TreeEntry>,
) -> Result<Result<Change, String>, SyncError> {
    let full = safe_join(vault, path)?;
    match old {
        Some(old_entry) => {
            let Some(current) = read_worktree_bytes(&full, Some(&old_entry.mode)) else {
                return Ok(Err(format!("worktree file missing or unreadable: {path}")));
            };
            let old_blob = git::cat_blob(vault, &old_entry.sha).map_err(git_err)?;
            if current != old_blob {
                return Ok(Err(format!("worktree file changed during sync: {path}")));
            }
            let new_bytes = match new {
                Some(entry) => Some(git::cat_blob(vault, &entry.sha).map_err(git_err)?),
                None => None,
            };
            Ok(Ok(Change {
                path: path.to_owned(),
                new: new.cloned(),
                old_bytes: Some(current),
                new_bytes,
            }))
        }
        None => {
            if fs::symlink_metadata(&full).is_ok() {
                return Ok(Err(format!("worktree path appeared during sync: {path}")));
            }
            let new_bytes = match new {
                Some(entry) => Some(git::cat_blob(vault, &entry.sha).map_err(git_err)?),
                None => None,
            };
            Ok(Ok(Change {
                path: path.to_owned(),
                new: new.cloned(),
                old_bytes: None,
                new_bytes,
            }))
        }
    }
}

fn remove_existing(full: &Path) -> Result<(), String> {
    let Ok(meta) = fs::symlink_metadata(full) else {
        return Ok(());
    };
    if meta.is_dir() {
        return Err(format!(
            "cannot replace directory with file: {}",
            full.display()
        ));
    }
    fs::remove_file(full).map_err(|e| e.to_string())
}

fn write_regular(full: &Path, bytes: &[u8], mode: &str) -> Result<(), String> {
    let parent = full
        .parent()
        .ok_or_else(|| "missing parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let name = full
        .file_name()
        .map(|v| v.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_owned());
    let temp = parent.join(format!(".{name}.coffer-tmp-{}", std::process::id()));
    fs::write(&temp, bytes).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = if mode == "100755" { 0o755 } else { 0o644 };
        let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(perms));
    }
    #[cfg(not(unix))]
    {
        let _ = mode;
    }
    fs::rename(&temp, full).map_err(|e| e.to_string())
}

fn write_symlink(full: &Path, bytes: &[u8]) -> Result<(), String> {
    let target = String::from_utf8_lossy(bytes).into_owned();
    let parent = full
        .parent()
        .ok_or_else(|| "missing parent directory".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, full).map_err(|e| e.to_string())
    }
    #[cfg(not(unix))]
    {
        fs::write(full, target.as_bytes()).map_err(|e| e.to_string())
    }
}

fn apply_change(change: &Change, vault: &Path) -> Result<(), String> {
    let full = safe_join(vault, &change.path).map_err(|e| e.message)?;
    if let Some(new_entry) = &change.new {
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        if is_symlink_path(&full) || full.exists() {
            remove_existing(&full)?;
        }
        let bytes = change
            .new_bytes
            .as_deref()
            .ok_or_else(|| "missing new blob bytes".to_owned())?;
        if new_entry.mode == "120000" {
            write_symlink(&full, bytes)?;
        } else {
            write_regular(&full, bytes, &new_entry.mode)?;
        }
    } else {
        remove_existing(&full)?;
    }
    Ok(())
}

/// Apply changes from `from_commit` to `to_commit` only if the worktree still matches `from`.
pub fn apply_to_worktree(
    paths: &CofferPaths,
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
        let old = from_entries.get(&path);
        let new = to_entries.get(&path);
        if old == new {
            continue;
        }
        match verify_change(&vault, &path, old, new)? {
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
    for change in &changes {
        if let Some(old_bytes) = &change.old_bytes {
            records::write_apply_stash(paths, round_id, &change.path, old_bytes).map_err(
                |err| {
                    SyncError::new(
                        "sync_stash_failed",
                        err,
                        "Check ~/.coffer/local/sync permissions",
                    )
                },
            )?;
        }
    }
    for change in &changes {
        apply_change(change, &vault).map_err(|err| {
            SyncError::new(
                "sync_apply_failed",
                err,
                "Inspect ~/.coffer/vault and retry sync",
            )
        })?;
    }
    git::update_head(&vault, to_commit, Some(from_commit)).map_err(git_err)?;
    git::read_tree(&vault, to_commit).map_err(git_err)?;
    Ok(ApplyOutcome {
        applied: changes.len(),
        deferred: false,
        detail: None,
    })
}
