//! Byte-preserving copy helpers for migration (skills, knowledge, whitelist, .git).

use std::fs;
use std::io;
use std::path::Path;

use coffer_app::skill_governance::{normalize_lexical_path, resolve_link_target};

#[derive(Debug)]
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

#[cfg(unix)]
fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    let target = fs::read_link(from)?;
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    std::os::unix::fs::symlink(target, to)
}

#[cfg(not(unix))]
fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    copy_file_exact(from, to)
}

fn validate_symlink_target(link: &Path, boundary: &Path) -> io::Result<()> {
    let target = fs::read_link(link)?;
    let resolved = resolve_link_target(link, &target);
    let boundary_norm = normalize_lexical_path(boundary);
    let escape = || {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("symlink escapes vault root: {}", link.display()),
        )
    };
    if !resolved.starts_with(&boundary_norm) {
        return Err(escape());
    }
    if let Ok(canonical) = fs::canonicalize(link) {
        let canonical_boundary = fs::canonicalize(boundary).unwrap_or(boundary_norm);
        if !canonical.starts_with(&canonical_boundary) {
            return Err(escape());
        }
    }
    Ok(())
}

fn copy_tree_inner(
    from: &Path,
    to: &Path,
    boundary: &Path,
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
        if meta.file_type().is_symlink() {
            validate_symlink_target(&source_path, boundary)?;
            copy_symlink(&source_path, &target_path)?;
            stats.files += 1;
        } else if meta.is_dir() {
            copy_tree_inner(
                &source_path,
                &target_path,
                boundary,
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
pub fn copy_tree_clean(from: &Path, to: &Path, boundary: &Path) -> io::Result<CopyStats> {
    let mut stats = CopyStats { files: 0, dirs: 0 };
    if from.exists() {
        copy_tree_inner(from, to, boundary, &["__pycache__"], true, &mut stats)?;
    }
    Ok(stats)
}

/// Copy a tree byte-for-byte without filtering (used for W1–W3 whitelist and `.git`).
pub fn copy_tree_exact(from: &Path, to: &Path, boundary: &Path) -> io::Result<CopyStats> {
    let mut stats = CopyStats { files: 0, dirs: 0 };
    if from.is_file() {
        copy_file_exact(from, to)?;
        stats.files = 1;
        return Ok(stats);
    }
    if from.is_dir() {
        copy_tree_inner(from, to, boundary, &[], false, &mut stats)?;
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
        copy_tree_exact(&from, &to, source_vault)?;
        copied.push((*name).to_owned());
    }
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_base(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "coffer-copy-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ))
    }

    #[test]
    fn exact_copy_preserves_symlinks() {
        let base = unique_base("symlink");
        let from = base.join("from");
        let to = base.join("to");
        fs::create_dir_all(from.join("nested")).unwrap();
        fs::write(from.join("nested").join("file.txt"), "hi").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink("nested/file.txt", from.join("link.txt")).unwrap();
        let stats = copy_tree_exact(&from, &to, &from).unwrap();
        assert_eq!(stats.files, 2);
        #[cfg(unix)]
        assert_eq!(
            fs::read_link(to.join("link.txt")).unwrap(),
            std::path::PathBuf::from("nested/file.txt")
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinks_escaping_vault_root() {
        let base = unique_base("escape");
        let from = base.join("from");
        let to = base.join("to");
        fs::create_dir_all(&from).unwrap();
        fs::write(base.join("outside.txt"), "secret").unwrap();
        std::os::unix::fs::symlink("../outside.txt", from.join("rel-escape.txt")).unwrap();
        let err = copy_tree_exact(&from, &to, &from).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        let _ = fs::remove_file(from.join("rel-escape.txt"));
        let abs_target = base.join("outside.txt");
        std::os::unix::fs::symlink(&abs_target, from.join("abs-escape.txt")).unwrap();
        let err = copy_tree_clean(&from, &to, &from).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::PermissionDenied);
        let _ = fs::remove_dir_all(&base);
    }
}
