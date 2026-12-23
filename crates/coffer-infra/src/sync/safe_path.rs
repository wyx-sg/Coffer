//! Symlink-safe worktree path helpers for sync apply/join/restore.

use std::fs;
use std::path::{Component, Path, PathBuf};

use coffer_domain::sync_layout::validate_sync_rel_path;

use crate::sync::SyncError;

pub fn safe_join(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    validate_sync_rel_path(rel).map_err(|detail| {
        SyncError::new(
            "sync_unsafe_path",
            format!("Unsafe path in Git tree: {detail}"),
            "Inspect ~/.coffer/vault with Git",
        )
    })?;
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

/// Verify on disk that a symlink at `link_rel` -> `target` traverses zero
/// intermediate symlinks, does not point to another symlink, and (when its
/// target exists) resolves strictly inside the canonical vault root.
pub fn validate_symlink_chain_in_vault(
    vault: &Path,
    link_rel: &str,
    target: &str,
) -> Result<(), SyncError> {
    let mut stack: Vec<String> = Vec::new();
    if let Some(parent) = Path::new(link_rel).parent() {
        for comp in parent.components() {
            if let Component::Normal(part) = comp {
                stack.push(part.to_string_lossy().into_owned());
            }
        }
    }
    for comp in Path::new(target).components() {
        match comp {
            Component::Normal(part) => stack.push(part.to_string_lossy().into_owned()),
            Component::CurDir => {}
            Component::ParentDir => {
                if stack.pop().is_none() {
                    return Err(SyncError::new(
                        "sync_unsafe_symlink",
                        format!("Unsafe symlink {link_rel}: target escapes vault"),
                        "Inspect the remote vault history",
                    ));
                }
            }
            _ => {
                return Err(SyncError::new(
                    "sync_unsafe_symlink",
                    format!("Unsafe symlink {link_rel}: target must be relative"),
                    "Inspect the remote vault history",
                ));
            }
        }
    }
    let mut cur = vault.to_path_buf();
    for (idx, part) in stack.iter().enumerate() {
        cur.push(part);
        let is_last = idx + 1 == stack.len();
        match fs::symlink_metadata(&cur) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let kind = if is_last {
                    "points to another symlink"
                } else {
                    "traverses an intermediate symlink"
                };
                return Err(SyncError::new(
                    "sync_unsafe_symlink",
                    format!("Unsafe symlink {link_rel}: {kind}"),
                    "Remove chained symlinks from the vault repository",
                ));
            }
            Ok(_) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) => {
                return Err(SyncError::new(
                    "sync_io_failed",
                    err.to_string(),
                    "Check vault permissions",
                ));
            }
        }
    }
    if cur.exists()
        && let (Ok(canon_vault), Ok(canon_target)) =
            (fs::canonicalize(vault), fs::canonicalize(&cur))
        && (!canon_target.starts_with(&canon_vault) || canon_target == canon_vault)
    {
        return Err(SyncError::new(
            "sync_unsafe_symlink",
            format!("Unsafe symlink {link_rel}: canonical target escapes vault"),
            "Remove escaping symlinks from the vault repository",
        ));
    }
    Ok(())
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
