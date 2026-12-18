//! Conflict listing, detail previews, resolution choices and exporting the other side.

use std::fs;
use std::path::{Component, Path, PathBuf};

use coffer_domain::sync_layout::is_binary_bytes;
use coffer_ipc::{
    SyncConflictDetailResponse, SyncConflictExportResponse, SyncConflictListResponse,
    SyncResolveRequest, SyncResolveResponse,
};

use crate::paths::CofferPaths;
use crate::sync::records::{self, ConflictRecord};
use crate::sync::{SyncError, git};

const MAX_PREVIEW_BYTES: usize = 1_048_576;

fn is_sensitive_conflict(record: &ConflictRecord) -> bool {
    record.kind == "binary"
        || (record.path.starts_with("secrets/") && record.path.ends_with(".enc"))
}

pub fn list(paths: &CofferPaths) -> SyncConflictListResponse {
    let vault = paths.vault_dir();
    SyncConflictListResponse {
        conflicts: records::list_conflicts(&vault)
            .into_iter()
            .map(|record| record.to_view())
            .collect(),
        head: git::head_commit(&vault),
    }
}

fn safe_target(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    let mut out = vault.to_path_buf();
    let mut count = 0usize;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(part) => {
                out.push(part);
                count += 1;
            }
            _ => {
                return Err(SyncError::new(
                    "sync_unsafe_path",
                    format!("Unsafe conflict path: {rel}"),
                    "Inspect ~/.coffer/vault with Git",
                ));
            }
        }
    }
    if count == 0 {
        return Err(SyncError::new(
            "sync_unsafe_path",
            "Empty conflict path",
            "Inspect ~/.coffer/vault with Git",
        ));
    }
    Ok(out)
}

fn blob_info(
    vault: &Path,
    blob: &str,
    deleted: bool,
) -> Result<(Option<String>, u64, bool), SyncError> {
    if deleted || blob.trim().is_empty() {
        return Ok((None, 0, false));
    }
    let bytes = git::cat_blob(vault, blob).map_err(|err| {
        SyncError::new(
            "sync_blob_missing",
            format!("Conflict blob {blob} is unavailable: {}", err.message()),
            "Inspect ~/.coffer/vault with Git",
        )
    })?;
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    let binary = is_binary_bytes(&bytes);
    if binary || bytes.len() > MAX_PREVIEW_BYTES {
        return Ok((None, size, true));
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Ok((Some(text), size, false))
}

pub fn detail(paths: &CofferPaths, id: &str) -> Result<SyncConflictDetailResponse, SyncError> {
    let vault = paths.vault_dir();
    let record = records::read_conflict(&vault, id).ok_or_else(|| {
        SyncError::new(
            "conflict_not_found",
            format!("Conflict {id} was already resolved or removed"),
            "Refresh the Sync page",
        )
    })?;
    let (current_text, size_current, cur_binary) =
        blob_info(&vault, &record.kept.blob, record.kept.deleted)?;
    let (other_text, size_other, other_binary) =
        blob_info(&vault, &record.other.blob, record.other.deleted)?;
    let (base_text, _, base_binary) = if record.base_blob.trim().is_empty() {
        (None, 0, false)
    } else {
        blob_info(&vault, &record.base_blob, false)?
    };
    let binary = record.kind == "binary"
        || record.path.ends_with(".enc")
        || cur_binary
        || other_binary
        || base_binary;
    Ok(SyncConflictDetailResponse {
        conflict: record.to_view(),
        current_text: if binary { None } else { current_text },
        other_text: if binary { None } else { other_text },
        base_text: if binary { None } else { base_text },
        binary,
        size_current,
        size_other,
        resolved: false,
    })
}

fn check_expected_head(paths: &CofferPaths, expected: Option<&str>) -> Result<(), SyncError> {
    if let Some(expected) = expected.filter(|v| !v.trim().is_empty()) {
        let current = git::head_commit(&paths.vault_dir()).unwrap_or_default();
        if current != expected {
            return Err(SyncError::new(
                "sync_head_changed",
                "Something changed — refresh Sync before resolving",
                "Reload the Sync page and try again",
            ));
        }
    }
    Ok(())
}

fn write_target(vault: &Path, rel: &str, blob: &str) -> Result<(), SyncError> {
    let full = safe_target(vault, rel)?;
    let bytes = git::cat_blob(vault, blob).map_err(|err| {
        SyncError::new(
            "sync_blob_missing",
            format!("Conflict blob unavailable: {}", err.message()),
            "Inspect ~/.coffer/vault with Git",
        )
    })?;
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
        })?;
    }
    if fs::symlink_metadata(&full).is_ok() {
        let _ = fs::remove_file(&full);
    }
    fs::write(&full, bytes)
        .map_err(|err| SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions"))
}

fn delete_target(vault: &Path, rel: &str) -> Result<(), SyncError> {
    let full = safe_target(vault, rel)?;
    match fs::remove_file(&full) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(SyncError::new(
            "sync_io_failed",
            err.to_string(),
            "Check vault permissions",
        )),
    }
}

pub fn resolve(
    paths: &CofferPaths,
    id: &str,
    req: &SyncResolveRequest,
) -> Result<SyncResolveResponse, SyncError> {
    check_expected_head(paths, req.expected_head.as_deref())?;
    let vault = paths.vault_dir();
    let record = records::read_conflict(&vault, id).ok_or_else(|| {
        SyncError::new(
            "conflict_not_found",
            format!("Conflict {id} was already resolved or removed"),
            "Refresh the Sync page",
        )
    })?;
    let choice = req.choice.trim().to_ascii_lowercase();
    if is_sensitive_conflict(&record) && matches!(choice.as_str(), "edited" | "delete") {
        return Err(SyncError::new(
            "conflict_choice_unsupported",
            "Encrypted or binary conflicts cannot be edited or deleted here",
            "Use keep or other to resolve this conflict",
        ));
    }
    match choice.as_str() {
        "keep" | "edited" => {}
        "other" => {
            records::save_conflict_undo(paths, id, &record).map_err(|err| {
                SyncError::new(
                    "sync_io_failed",
                    err,
                    "Check ~/.coffer/local/sync permissions",
                )
            })?;
            if record.other.deleted || record.other.blob.trim().is_empty() {
                delete_target(&vault, &record.path)?;
            } else {
                write_target(&vault, &record.path, &record.other.blob)?;
            }
        }
        "delete" => delete_target(&vault, &record.path)?,
        _ => {
            return Err(SyncError::new(
                "invalid_conflict_choice",
                format!("Unknown conflict choice: {}", req.choice),
                "Use keep, other, edited or delete",
            ));
        }
    }
    records::remove_conflict(&vault, id).map_err(|err| {
        SyncError::new("sync_io_failed", err, "Check ~/.coffer/vault permissions")
    })?;
    if choice != "other" {
        let _ = records::remove_conflict_undo(paths, id);
    }
    Ok(SyncResolveResponse {
        ok: true,
        id: id.to_owned(),
        path: record.path,
        choice,
    })
}

/// Undo a recent "Use other version": restore the kept version and reopen the conflict record.
pub fn undo(paths: &CofferPaths, id: &str) -> Result<SyncResolveResponse, SyncError> {
    let vault = paths.vault_dir();
    let record = records::read_conflict_undo(paths, id).ok_or_else(|| {
        SyncError::new(
            "conflict_undo_unavailable",
            format!("No recent Undo is available for conflict {id}"),
            "Refresh the Sync page",
        )
    })?;
    let full = safe_target(&vault, &record.path)?;
    let stale = || {
        SyncError::new(
            "conflict_undo_stale",
            "The file changed since this conflict was resolved",
            "Review the current file and reopen the conflict manually",
        )
    };
    if record.other.deleted || record.other.blob.trim().is_empty() {
        if fs::symlink_metadata(&full).is_ok() {
            return Err(stale());
        }
    } else {
        let expected = git::cat_blob(&vault, &record.other.blob).map_err(|err| {
            SyncError::new(
                "sync_blob_missing",
                format!("Conflict blob unavailable: {}", err.message()),
                "Inspect ~/.coffer/vault with Git",
            )
        })?;
        let meta = fs::symlink_metadata(&full).map_err(|_| stale())?;
        if !meta.is_file() {
            return Err(stale());
        }
        let current = fs::read(&full).map_err(|_| stale())?;
        if current != expected {
            return Err(stale());
        }
    }
    if record.kept.deleted || record.kept.blob.trim().is_empty() {
        delete_target(&vault, &record.path)?;
    } else {
        write_target(&vault, &record.path, &record.kept.blob)?;
    }
    records::write_conflict(&vault, &record).map_err(|err| {
        SyncError::new("sync_io_failed", err, "Check ~/.coffer/vault permissions")
    })?;
    records::remove_conflict_undo(paths, id).map_err(|err| {
        SyncError::new(
            "sync_io_failed",
            err,
            "Check ~/.coffer/local/sync permissions",
        )
    })?;
    Ok(SyncResolveResponse {
        ok: true,
        id: id.to_owned(),
        path: record.path,
        choice: "undo".to_owned(),
    })
}

pub fn export_other(
    paths: &CofferPaths,
    id: &str,
) -> Result<SyncConflictExportResponse, SyncError> {
    let vault = paths.vault_dir();
    let record = records::read_conflict(&vault, id).ok_or_else(|| {
        SyncError::new(
            "conflict_not_found",
            format!("Conflict {id} was already resolved or removed"),
            "Refresh the Sync page",
        )
    })?;
    if is_sensitive_conflict(&record) {
        return Err(SyncError::new(
            "conflict_export_unsupported",
            "Encrypted or binary conflicts cannot be exported as text",
            "Use keep or other to resolve this conflict",
        ));
    }
    let dir = paths.sync_conflict_export_dir().join(id);
    fs::create_dir_all(&dir).map_err(|err| {
        SyncError::new(
            "sync_io_failed",
            err.to_string(),
            "Check local/sync permissions",
        )
    })?;
    let ext = Path::new(&record.path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let out_path = if record.other.deleted || record.other.blob.trim().is_empty() {
        dir.join("other.deleted.txt")
    } else {
        dir.join(format!("other{ext}"))
    };
    let bytes = if record.other.deleted {
        b"This side deleted the file.\n".to_vec()
    } else {
        git::cat_blob(&vault, &record.other.blob).map_err(|err| {
            SyncError::new(
                "sync_blob_missing",
                format!("Conflict blob unavailable: {}", err.message()),
                "Inspect ~/.coffer/vault with Git",
            )
        })?
    };
    fs::write(&out_path, bytes).map_err(|err| {
        SyncError::new(
            "sync_io_failed",
            err.to_string(),
            "Check local/sync permissions",
        )
    })?;
    let target = safe_target(&vault, &record.path)?;
    Ok(SyncConflictExportResponse {
        path: out_path.display().to_string(),
        target_path: target.display().to_string(),
    })
}

pub fn conflict_prompt(paths: &CofferPaths, id: &str) -> Result<String, SyncError> {
    let vault = paths.vault_dir();
    let record = records::read_conflict(&vault, id).ok_or_else(|| {
        SyncError::new(
            "conflict_not_found",
            "Conflict not found",
            "Refresh the Sync page",
        )
    })?;
    if is_sensitive_conflict(&record) {
        return Err(SyncError::new(
            "conflict_prompt_unsupported",
            "Encrypted or binary conflicts do not expose a text merge prompt",
            "Use keep or other to resolve this conflict",
        ));
    }
    Ok(format!(
        "Two machines changed `{}` since they last synced. The current file at ~/.coffer/vault/{} keeps the temporarily-newer version; the other version is saved as Git blob `{}` (commit `{}`). Inspect both versions, merge any desired changes into the current file, do not run git commands or touch `secrets/`, then mark the conflict resolved in Coffer Sync.",
        record.path, record.path, record.other.blob, record.other.commit
    ))
}
