//! Pre-join local vault backup (tar.gz) and pre-join Git ref preservation.

use std::fs::{self, File};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;

use crate::paths::CofferPaths;
use crate::sync::{SyncError, git, state};

fn add_dir(
    builder: &mut tar::Builder<GzEncoder<File>>,
    root: &Path,
    dir: &Path,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == ".git" || name == ".trash" || name == ".DS_Store" {
            continue;
        }
        let path = entry.path();
        let rel = path
            .strip_prefix(root)
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            add_dir(builder, root, &path)?;
        } else if meta.is_file() {
            builder
                .append_path_with_name(&path, Path::new("vault").join(&rel))
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Save `~/.coffer/backups/vault-pre-join-<ts>.tar.gz` (vault minus `.git`).
pub fn backup_vault_before_join(paths: &CofferPaths) -> Result<String, SyncError> {
    let vault = paths.vault_dir();
    let backups = paths.home().join("backups");
    fs::create_dir_all(&backups).map_err(|err| {
        SyncError::new(
            "sync_backup_failed",
            err.to_string(),
            "Check ~/.coffer/backups permissions",
        )
    })?;
    let target: PathBuf = backups.join(format!("vault-pre-join-{}.tar.gz", state::now_epoch()));
    let file = File::create(&target).map_err(|err| {
        SyncError::new(
            "sync_backup_failed",
            err.to_string(),
            "Check ~/.coffer/backups permissions",
        )
    })?;
    let encoder = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(encoder);
    if vault.exists() {
        add_dir(&mut builder, &vault, &vault).map_err(|err| {
            SyncError::new(
                "sync_backup_failed",
                err,
                "Check ~/.coffer/vault permissions",
            )
        })?;
    }
    let encoder = builder.into_inner().map_err(|err| {
        SyncError::new(
            "sync_backup_failed",
            err.to_string(),
            "Check ~/.coffer/backups permissions",
        )
    })?;
    encoder.finish().map_err(|err| {
        SyncError::new(
            "sync_backup_failed",
            err.to_string(),
            "Check ~/.coffer/backups permissions",
        )
    })?;
    if git::is_repo(&vault) {
        if let Some(head) = git::head_commit(&vault) {
            let _ = git::run_ok(&vault, &["update-ref", "refs/coffer/pre-join", &head]);
        }
    }
    Ok(target.display().to_string())
}
