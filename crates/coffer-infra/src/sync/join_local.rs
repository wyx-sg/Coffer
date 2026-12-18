//! Local vault file walking, hashing and materializing remote entries for join.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use coffer_domain::sync_layout::{
    SUPPORTED_VAULT_FORMAT, validate_remote_url, validate_symlink_target,
};

use crate::paths::CofferPaths;
use crate::sync::git::{self, TreeEntry};
use crate::sync::safe_path::check_parent_components;
use crate::sync::state::{VaultMeta, VaultSyncConfig};
use crate::sync::{SyncError, round_settle::git_err};

#[derive(Debug, Clone)]
pub struct LocalFile {
    pub rel: String,
    pub size: u64,
    pub symlink: bool,
}

fn skip_name(name: &str) -> bool {
    name == ".DS_Store"
        || name == "__pycache__"
        || name.ends_with(".tmp")
        || name.ends_with(".bak")
        || name.contains(".db")
}

fn walk_dir(vault: &Path, dir: &Path, out: &mut Vec<LocalFile>) -> Result<(), SyncError> {
    let entries = fs::read_dir(dir).map_err(|err| {
        SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
    })?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || name == ".trash" || skip_name(&name) {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(vault)
            .map_err(|err| SyncError::new("sync_io_failed", err.to_string(), "Check vault paths"))?
            .to_string_lossy()
            .replace('\\', "/");
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            out.push(LocalFile {
                rel,
                size: 0,
                symlink: true,
            });
        } else if meta.is_dir() {
            walk_dir(vault, &path, out)?;
        } else if meta.is_file() {
            out.push(LocalFile {
                rel,
                size: meta.len(),
                symlink: false,
            });
        }
    }
    Ok(())
}

pub fn walk_local_files(vault: &Path) -> Result<Vec<LocalFile>, SyncError> {
    let mut out = Vec::new();
    if vault.is_dir() {
        walk_dir(vault, vault, &mut out)?;
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

pub fn local_hashes(
    vault: &Path,
    files: &[LocalFile],
) -> Result<BTreeMap<String, String>, SyncError> {
    let regular: Vec<String> = files
        .iter()
        .filter(|file| !file.symlink)
        .map(|file| file.rel.clone())
        .collect();
    let hashes = git::hash_paths(vault, &regular).map_err(git_err)?;
    let mut map = BTreeMap::new();
    for (path, hash) in regular.into_iter().zip(hashes) {
        map.insert(path, hash);
    }
    for file in files.iter().filter(|file| file.symlink) {
        let full = vault.join(&file.rel);
        if let Ok(target) = fs::read_link(&full) {
            let bytes = target.to_string_lossy().into_owned().into_bytes();
            if let Ok(hash) = git::hash_object(vault, &bytes) {
                map.insert(file.rel.clone(), hash);
            }
        }
    }
    Ok(map)
}

pub fn remote_config(paths: &CofferPaths, entries: &[TreeEntry]) -> VaultSyncConfig {
    let _ = paths;
    let vault = paths.vault_dir();
    if let Some(entry) = entries.iter().find(|e| e.path == ".coffer/sync.toml") {
        if let Ok(bytes) = git::cat_blob(&vault, &entry.sha) {
            if let Ok(mut cfg) = toml::from_str::<VaultSyncConfig>(&String::from_utf8_lossy(&bytes))
            {
                if cfg.max_file_size.trim().is_empty() {
                    cfg.max_file_size = "10MB".to_owned();
                }
                return cfg;
            }
        }
    }
    crate::sync::state::read_sync_config(&vault)
}

fn safe_join(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    let mut out = vault.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            std::path::Component::Normal(part) => out.push(part),
            _ => {
                return Err(SyncError::new(
                    "sync_unsafe_path",
                    format!("Unsafe path in remote tree: {rel}"),
                    "Inspect the remote repository",
                ));
            }
        }
    }
    Ok(out)
}

pub fn write_remote_entry(vault: &Path, entry: &TreeEntry) -> Result<(), SyncError> {
    let full = safe_join(vault, &entry.path)?;
    let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
    let symlink_target = if entry.mode == "120000" {
        let target = String::from_utf8(bytes.clone()).map_err(|_| {
            SyncError::new(
                "sync_unsafe_path",
                format!("Symlink target is not UTF-8: {}", entry.path),
                "Inspect the remote repository",
            )
        })?;
        validate_symlink_target(&entry.path, &target).map_err(|detail| {
            SyncError::new(
                "sync_unsafe_symlink",
                format!("Unsafe symlink {}: {detail}", entry.path),
                "Inspect the remote repository",
            )
        })?;
        Some(target)
    } else {
        None
    };
    check_parent_components(vault, &entry.path).map_err(|err| {
        SyncError::new(
            "sync_io_failed",
            err,
            "Check vault permissions and remove unsafe parent symlinks",
        )
    })?;
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
        })?;
    }
    if let Ok(meta) = fs::symlink_metadata(&full) {
        if meta.is_dir() {
            fs::remove_dir_all(&full).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        } else {
            fs::remove_file(&full).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        }
    }
    if let Some(target) = symlink_target {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, &full).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        }
        #[cfg(not(unix))]
        {
            fs::write(&full, target.as_bytes()).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        }
    } else {
        fs::write(&full, bytes).map_err(|err| {
            SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = if entry.mode == "100755" { 0o755 } else { 0o644 };
            let _ = fs::set_permissions(&full, fs::Permissions::from_mode(perms));
        }
    }
    Ok(())
}

pub fn read_remote_meta(vault: &Path, entries: &[git::TreeEntry]) -> Result<VaultMeta, SyncError> {
    let entry = entries
        .iter()
        .find(|e| e.path == ".coffer/vault.toml")
        .ok_or_else(|| {
            SyncError::new(
                "not_coffer_vault",
                "This repository is not a Coffer vault",
                "Use an empty repository to start syncing from this Mac",
            )
        })?;
    let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
    let meta = toml::from_str::<VaultMeta>(&String::from_utf8_lossy(&bytes)).map_err(|_| {
        SyncError::new(
            "remote_vault_meta_invalid",
            "Remote .coffer/vault.toml is malformed",
            "Inspect the remote vault repository",
        )
    })?;
    if meta.format > SUPPORTED_VAULT_FORMAT {
        return Err(SyncError::new(
            "remote_too_new",
            "Another Mac uses a newer Coffer. Update Coffer to keep syncing.",
            "Update Coffer on this Mac, then retry sync",
        ));
    }
    Ok(meta)
}

pub fn fetch_branch(
    paths: &CofferPaths,
    url: &str,
    branch: &str,
) -> Result<(String, Vec<git::TreeEntry>), SyncError> {
    let vault = paths.vault_dir();
    if !git::is_repo(&vault) {
        git::init_repo(&vault).map_err(git_err)?;
    }
    match git::run_fetch_preview(&vault, url, branch).map_err(git_err)? {
        git::GitFetchOutcome::BranchMissing => {
            return Err(SyncError::new(
                "remote_branch_missing",
                format!("Remote branch `{branch}` was not found"),
                "Re-check the remote URL",
            ));
        }
        git::GitFetchOutcome::Fetched => {}
    }
    let rev = git::rev_parse(&vault, "refs/coffer/join-preview").ok_or_else(|| {
        SyncError::new(
            "sync_fetch_failed",
            "Could not resolve fetched remote commit",
            "Retry sync",
        )
    })?;
    let entries = git::ls_tree(&vault, &rev).map_err(git_err)?;
    Ok((rev, entries))
}

pub(crate) fn validate_join_url(url: &str) -> Result<String, SyncError> {
    let trimmed = url.trim();
    validate_remote_url(trimmed).map_err(|msg| {
        SyncError::new(
            "invalid_remote_url",
            msg,
            "Use an SSH URL or an HTTPS URL without embedded credentials",
        )
    })?;
    Ok(trimmed.to_owned())
}
