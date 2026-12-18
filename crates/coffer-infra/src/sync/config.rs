//! `.coffer/sync.toml` writes and per-Mac local-only excludes (`.git/info/exclude`).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::sync::state::{self, VaultSyncConfig, ensure_managed_gitignore, read_sync_config};
use crate::sync::{SyncError, git};

const LOCAL_ONLY_START: &str = "# >>> coffer local-only";
const LOCAL_ONLY_END: &str = "# <<< coffer local-only";

fn io_err(err: impl std::fmt::Display, next: &str) -> SyncError {
    SyncError::new("sync_io_failed", err.to_string(), next)
}

pub fn normalize_rel(rel: &str) -> Result<String, SyncError> {
    let trimmed = rel.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        return Err(SyncError::new(
            "sync_unsafe_path",
            "Empty path",
            "Refresh the Sync page",
        ));
    }
    let mut parts = Vec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(part) => parts.push(part.to_string_lossy().into_owned()),
            _ => {
                return Err(SyncError::new(
                    "sync_unsafe_path",
                    format!("Unsafe vault path: {rel}"),
                    "Refresh the Sync page",
                ));
            }
        }
    }
    Ok(parts.join("/"))
}

fn vault_file(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    let mut out = vault.to_path_buf();
    for part in rel.split('/') {
        out.push(part);
    }
    Ok(out)
}

fn validate_existing_file(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    let full = vault_file(vault, rel)?;
    let meta = fs::symlink_metadata(&full).map_err(|err| {
        SyncError::new(
            "sync_file_missing",
            format!("{rel}: {err}"),
            "Refresh the Sync page; the file may have moved",
        )
    })?;
    if !meta.is_file() {
        return Err(SyncError::new(
            "sync_not_a_file",
            format!("{rel} is not a regular file"),
            "Choose a file listed under Not synced",
        ));
    }
    Ok(full)
}

pub fn write_sync_config(vault: &Path, config: &VaultSyncConfig) -> Result<(), SyncError> {
    let path = vault.join(".coffer").join("sync.toml");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| io_err(err, "Check permissions on ~/.coffer/vault/.coffer"))?;
    }
    let mut normalized = config.clone();
    if normalized.max_file_size.trim().is_empty() {
        normalized.max_file_size = "10MB".to_owned();
    }
    let text = toml::to_string(&normalized)
        .map_err(|err| SyncError::new("sync_state_failed", err.to_string(), "Retry sync"))?;
    fs::write(&path, text)
        .map_err(|err| io_err(err, "Check permissions on ~/.coffer/vault/.coffer"))?;
    ensure_managed_gitignore(vault, &normalized.exclude)
        .map_err(|err| SyncError::new("sync_gitignore_failed", err, "Check vault permissions"))
}

pub fn local_only_paths(vault: &Path) -> BTreeSet<String> {
    let raw =
        fs::read_to_string(vault.join(".git").join("info").join("exclude")).unwrap_or_default();
    let mut out = BTreeSet::new();
    let mut inside = false;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == LOCAL_ONLY_START {
            inside = true;
            continue;
        }
        if trimmed == LOCAL_ONLY_END {
            inside = false;
            continue;
        }
        if inside && !trimmed.is_empty() && !trimmed.starts_with('#') {
            out.insert(trimmed.to_owned());
        }
    }
    out
}

fn write_local_only_entries(vault: &Path, entries: &BTreeSet<String>) -> Result<(), SyncError> {
    let exclude_path = vault.join(".git").join("info").join("exclude");
    if let Some(parent) = exclude_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|err| io_err(err, "Check permissions on ~/.coffer/vault/.git/info"))?;
    }
    let existing = fs::read_to_string(&exclude_path).unwrap_or_default();
    let lines: Vec<&str> = existing.lines().collect();
    let start = lines.iter().position(|l| l.trim() == LOCAL_ONLY_START);
    let end = lines.iter().position(|l| l.trim() == LOCAL_ONLY_END);
    let mut found_block = false;
    let mut output = String::new();
    if let (Some(start), Some(end)) = (start, end) {
        if start < end {
            found_block = true;
            for line in lines.get(..start).unwrap_or(&[]) {
                output.push_str(line);
                output.push('\n');
            }
            if !entries.is_empty() {
                output.push_str(LOCAL_ONLY_START);
                output.push('\n');
                for entry in entries {
                    output.push_str(entry);
                    output.push('\n');
                }
                output.push_str(LOCAL_ONLY_END);
                output.push('\n');
            }
            for line in lines.get(end + 1..).unwrap_or(&[]) {
                output.push_str(line);
                output.push('\n');
            }
        }
    }
    if !found_block {
        output = existing.clone();
        if !output.is_empty() && !output.ends_with('\n') {
            output.push('\n');
        }
        if !entries.is_empty() {
            output.push_str(LOCAL_ONLY_START);
            output.push('\n');
            for entry in entries {
                output.push_str(entry);
                output.push('\n');
            }
            output.push_str(LOCAL_ONLY_END);
            output.push('\n');
        }
    }
    if output != existing || !exclude_path.exists() {
        fs::write(&exclude_path, output)
            .map_err(|err| io_err(err, "Check permissions on ~/.coffer/vault/.git/info"))?;
    }
    Ok(())
}

fn is_tracked(vault: &Path, rel: &str) -> bool {
    if !git::is_repo(vault) {
        return false;
    }
    git::run_allow_fail(vault, &["ls-files", "--error-unmatch", "--", rel])
        .map(|out| out.success)
        .unwrap_or(false)
}

/// Add `rel` to `.coffer/sync.toml` `allow_large` and clear any local-only exclude.
pub fn allow_large(vault: &Path, rel: &str) -> Result<String, SyncError> {
    let rel = normalize_rel(rel)?;
    validate_existing_file(vault, &rel)?;
    let mut config = read_sync_config(vault);
    if !config.allow_large.iter().any(|item| item == &rel) {
        config.allow_large.push(rel.clone());
    }
    config.exclude.retain(|item| item != &rel);
    write_sync_config(vault, &config)?;
    let mut local = local_only_paths(vault);
    if local.remove(&rel) {
        write_local_only_entries(vault, &local)?;
    }
    Ok(rel)
}

/// Exclude `rel` only on this Mac via `.git/info/exclude`; tracked paths are refused.
pub fn keep_local_only(vault: &Path, rel: &str) -> Result<String, SyncError> {
    let rel = normalize_rel(rel)?;
    validate_existing_file(vault, &rel)?;
    if is_tracked(vault, &rel) {
        return Err(SyncError::new(
            "sync_path_tracked",
            format!("{rel} is already tracked in Git history and syncs on every Mac"),
            "Removing a tracked file everywhere needs a deletion review; keep this Mac's file outside the vault instead",
        ));
    }
    let mut entries = local_only_paths(vault);
    entries.insert(rel.clone());
    write_local_only_entries(vault, &entries)?;
    let mut config = read_sync_config(vault);
    if config.allow_large.iter().any(|item| item == &rel) {
        config.allow_large.retain(|item| item != &rel);
        write_sync_config(vault, &config)?;
    }
    Ok(rel)
}

/// Re-export for callers that want to reason about the default config location.
pub fn sync_config_path(vault: &Path) -> PathBuf {
    state::vault_meta_path(vault).with_file_name("sync.toml")
}
