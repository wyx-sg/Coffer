//! Trash-backed knowledge deletion + restore (30-day retention cleanup).

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::paths::CofferPaths;
use coffer_app::knowledge_governance::{KbOpError, validate_relative_md_path};

fn ensure_trash_gitignored(vault_dir: &Path) -> Result<(), KbOpError> {
    let path = vault_dir.join(".gitignore");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    if existing.lines().any(|line| line.trim() == ".trash/") {
        return Ok(());
    }
    let mut updated = existing;
    if !updated.is_empty() && !updated.ends_with('\n') {
        updated.push('\n');
    }
    updated.push_str("\n# Coffer trash\n.trash/\n");
    fs::write(&path, updated).map_err(|err| {
        KbOpError::new(
            "io_error",
            err.to_string(),
            "Check ~/.coffer/vault permissions",
        )
    })
}

fn new_trash_stamp() -> String {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{millis}-{}", std::process::id())
}

/// Move a Markdown document into `vault/.trash/<ts>/<path>`; returns `trash_id`.
pub fn delete_document(paths: &CofferPaths, raw_path: &str) -> Result<String, KbOpError> {
    let rel = validate_relative_md_path(raw_path)?;
    let knowledge = paths.knowledge_dir();
    let full = knowledge.join(&rel);
    if !full.is_file() {
        return Err(KbOpError::new(
            "knowledge_delete_failed",
            format!("document not found: {rel}"),
            "Refresh the knowledge list",
        ));
    }
    let vault = paths.vault_dir();
    ensure_trash_gitignored(&vault)?;
    let stamp = new_trash_stamp();
    let target = vault.join(".trash").join(&stamp).join(&rel);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            KbOpError::new("io_error", err.to_string(), "Check vault permissions")
        })?;
    }
    fs::rename(&full, &target).map_err(|err| {
        KbOpError::new(
            "knowledge_delete_failed",
            err.to_string(),
            "Retry deleting the document",
        )
    })?;
    Ok(format!("{stamp}/{rel}"))
}

/// Restore a trashed document back to its original knowledge path.
pub fn restore_document(paths: &CofferPaths, trash_id: &str) -> Result<String, KbOpError> {
    let (stamp, raw_rel) = trash_id.split_once('/').ok_or_else(|| {
        KbOpError::new(
            "invalid_trash_id",
            "trash_id must be `<stamp>/<path>`".to_owned(),
            "Undo from the delete toast or list trash",
        )
    })?;
    if stamp.is_empty()
        || stamp.starts_with('.')
        || !stamp.chars().all(|c| c.is_ascii_digit() || c == '-')
    {
        return Err(KbOpError::new(
            "invalid_trash_id",
            "trash_id has an invalid stamp".to_owned(),
            "Undo from the delete toast",
        ));
    }
    let rel = validate_relative_md_path(raw_rel)?;
    let vault = paths.vault_dir();
    let source = vault.join(".trash").join(stamp).join(&rel);
    if !source.is_file() {
        return Err(KbOpError::new(
            "knowledge_trash_not_found",
            format!("trashed document not found: {rel}"),
            "It may have been purged after 30 days",
        ));
    }
    let dest = paths.knowledge_dir().join(&rel);
    if dest.exists() {
        return Err(KbOpError::new(
            "knowledge_exists",
            format!("{rel} already exists"),
            "Move or rename the current document first",
        ));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            KbOpError::new("io_error", err.to_string(), "Check vault permissions")
        })?;
    }
    fs::rename(&source, &dest).map_err(|err| {
        KbOpError::new(
            "knowledge_restore_failed",
            err.to_string(),
            "Retry restoring the document",
        )
    })?;
    let _ = fs::remove_dir(vault.join(".trash").join(stamp));
    Ok(rel)
}

/// Remove trash entries older than the retention window (milliseconds timestamp stamp).
pub fn purge_expired_trash(paths: &CofferPaths, retention_days: u64) -> usize {
    let trash = paths.vault_dir().join(".trash");
    let Ok(entries) = fs::read_dir(&trash) else {
        return 0;
    };
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let max_age_ms = i64::try_from(retention_days)
        .unwrap_or(30)
        .saturating_mul(86_400_000);
    let mut removed = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let stamp = name.split('-').next().unwrap_or("");
        let Ok(created_ms) = stamp.parse::<i64>() else {
            continue;
        };
        if now_ms.saturating_sub(created_ms) > max_age_ms
            && fs::remove_dir_all(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    removed
}
