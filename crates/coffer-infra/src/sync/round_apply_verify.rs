//! Symlink/ancestor validation helpers for CAS worktree application.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use coffer_domain::sync_layout::validate_symlink_target;

use crate::sync::SyncError;
use crate::sync::git::TreeEntry;
use crate::sync::safe_path::safe_join;

pub(super) fn validate_entry_bytes(
    path: &str,
    entry: &TreeEntry,
    bytes: &[u8],
) -> Result<(), SyncError> {
    if entry.mode != "120000" {
        return Ok(());
    }
    let target = String::from_utf8(bytes.to_vec()).map_err(|_| {
        SyncError::new(
            "sync_unsafe_symlink",
            format!("Symlink target is not UTF-8: {path}"),
            "Inspect the remote vault history",
        )
    })?;
    validate_symlink_target(path, &target).map_err(|detail| {
        SyncError::new(
            "sync_unsafe_symlink",
            format!("Unsafe symlink {path}: {detail}"),
            "Inspect the remote vault history",
        )
    })
}

pub(super) fn check_ancestors_for_new(
    vault: &Path,
    path: &str,
    from_entries: &BTreeMap<String, TreeEntry>,
    to_entries: &BTreeMap<String, TreeEntry>,
) -> Result<Result<(), String>, SyncError> {
    let mut prefix = String::new();
    let mut parts = path.split('/').peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            break;
        }
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(part);
        let full = safe_join(vault, &prefix)?;
        let meta = match fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => break,
            Err(_) => {
                return Ok(Err(format!(
                    "worktree ancestor is unreadable during sync: {prefix}"
                )));
            }
        };
        if meta.is_dir() {
            continue;
        }
        let scheduled_removal =
            from_entries.contains_key(&prefix) && !to_entries.contains_key(&prefix);
        if scheduled_removal {
            continue;
        }
        return Ok(Err(format!(
            "worktree ancestor is not a directory: {prefix}"
        )));
    }
    Ok(Ok(()))
}

pub(super) fn dir_contains_unexpected(
    vault: &Path,
    rel_dir: &str,
    from_entries: &BTreeMap<String, TreeEntry>,
) -> bool {
    let Ok(full) = safe_join(vault, rel_dir) else {
        return true;
    };
    fn visit(root: &Path, rel: &str, from_entries: &BTreeMap<String, TreeEntry>) -> bool {
        let Ok(entries) = fs::read_dir(root) else {
            return true;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let child_rel = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            let Ok(file_type) = entry.file_type() else {
                return true;
            };
            if file_type.is_dir() {
                if visit(&entry.path(), &child_rel, from_entries) {
                    return true;
                }
            } else if !from_entries.contains_key(&child_rel) {
                return true;
            }
        }
        false
    }
    visit(&full, rel_dir, from_entries)
}
