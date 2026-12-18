//! Symlink-safe worktree path helpers for sync apply/join/restore.

use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::sync::SyncError;

pub fn safe_join(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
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

/// Reject any existing parent component that is a symlink or a non-directory.
/// Returns `Ok(false)` when an ancestor is absent (safe to create directories).
pub fn check_parent_components(vault: &Path, rel: &str) -> Result<bool, String> {
    let mut current = vault.to_path_buf();
    let mut parts = Path::new(rel).components();
    let mut prefix = String::new();
    while let Some(Component::Normal(part)) = parts.next() {
        let Some(_next) = parts.clone().next() else {
            break;
        };
        current.push(part);
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(&part.to_string_lossy());
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(err.to_string()),
        };
        if meta.file_type().is_symlink() {
            return Err(format!("parent path is a symlink: {prefix}"));
        }
        if !meta.is_dir() {
            return Err(format!("parent path is not a directory: {prefix}"));
        }
    }
    Ok(true)
}

pub fn check_no_symlink_ancestors(vault: &Path, rel: &str) -> Result<(), String> {
    let mut current = vault.to_path_buf();
    let mut parts = Path::new(rel).components();
    let mut prefix = String::new();
    while let Some(Component::Normal(part)) = parts.next() {
        if parts.clone().next().is_none() {
            break;
        }
        current.push(part);
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(&part.to_string_lossy());
        match fs::symlink_metadata(&current) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(format!("parent path is a symlink: {prefix}"));
                }
                if !meta.is_dir() {
                    return Ok(());
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(())
}
