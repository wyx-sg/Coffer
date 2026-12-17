//! Byte-preserving copy helpers for migration (skills, knowledge, whitelist, .git).

use std::fs;
use std::io;
use std::path::Path;

pub struct CopyStats {
    pub files: u64,
    pub dirs: u64,
}

fn copy_file_exact(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::copy(from, to)?;
    Ok(())
}

fn copy_tree_inner(
    from: &Path,
    to: &Path,
    skip_names: &[&str],
    ignore_ds_store: bool,
    stats: &mut CopyStats,
) -> io::Result<()> {
    fs::create_dir_all(to)?;
    stats.dirs += 1;
    let mut entries: Vec<_> = fs::read_dir(from)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if ignore_ds_store && name == ".DS_Store" {
            continue;
        }
        if skip_names.iter().any(|skip| *skip == name) {
            continue;
        }
        let source_path = entry.path();
        let target_path = to.join(&name);
        let meta = fs::symlink_metadata(&source_path)?;
        if meta.is_dir() {
            copy_tree_inner(
                &source_path,
                &target_path,
                skip_names,
                ignore_ds_store,
                stats,
            )?;
        } else if meta.is_file() {
            copy_file_exact(&source_path, &target_path)?;
            stats.files += 1;
        }
    }
    Ok(())
}

/// Copy a tree while ignoring `.DS_Store` and Python cache directories.
pub fn copy_tree_clean(from: &Path, to: &Path) -> io::Result<CopyStats> {
    let mut stats = CopyStats { files: 0, dirs: 0 };
    if from.exists() {
        copy_tree_inner(from, to, &["__pycache__"], true, &mut stats)?;
    }
    Ok(stats)
}

/// Copy a tree byte-for-byte without filtering (used for W1–W3 whitelist and `.git`).
pub fn copy_tree_exact(from: &Path, to: &Path) -> io::Result<CopyStats> {
    let mut stats = CopyStats { files: 0, dirs: 0 };
    if from.is_file() {
        copy_file_exact(from, to)?;
        stats.files = 1;
        return Ok(stats);
    }
    if from.is_dir() {
        copy_tree_inner(from, to, &[], false, &mut stats)?;
    }
    Ok(stats)
}

/// Copy a list of relative vault entries exactly, returning those actually copied.
pub fn copy_whitelist(
    source_vault: &Path,
    target_vault: &Path,
    entries: &[&str],
) -> io::Result<Vec<String>> {
    let mut copied = Vec::new();
    for name in entries {
        let from = source_vault.join(name);
        if !from.exists() {
            continue;
        }
        let to = target_vault.join(name);
        copy_tree_exact(&from, &to)?;
        copied.push((*name).to_owned());
    }
    Ok(copied)
}
