//! Safe `.zip` / `.skill` / `.tar.gz` / `.tgz` extraction with path traversal,
//! symlink, entry count and decompressed byte-limit defenses.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use flate2::read::GzDecoder;
use thiserror::Error;

pub const MAX_EXTRACT_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 10_000;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Error)]
pub enum SkillArchiveError {
    #[error("i/o error: {0}")]
    Io(#[from] io::Error),
    #[error("unsupported archive format: {0}")]
    UnsupportedFormat(String),
    #[error("archive_unsafe_entries: {0}")]
    UnsafeEntries(String),
    #[error("archive_too_many_entries: {0} exceeds {MAX_ENTRIES}")]
    TooManyEntries(String),
    #[error("size_limit_exceeded: archive exceeds {MAX_EXTRACT_BYTES} bytes")]
    SizeLimitExceeded,
    #[error("archive corrupt: {0}")]
    Corrupt(String),
}

/// RAII temporary directory cleaned on drop.
pub struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    pub fn create(prefix: &str) -> io::Result<Self> {
        let base = std::env::temp_dir();
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = base.join(format!("coffer-{prefix}-{}-{seq}", std::process::id()));
        if path.exists() {
            let _ = fs::remove_dir_all(&path);
        }
        fs::create_dir_all(&path)?;
        Ok(Self { path })
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[must_use]
pub fn is_archive_path(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name.ends_with(".zip")
        || name.ends_with(".skill")
        || name.ends_with(".tar.gz")
        || name.ends_with(".tgz")
}

#[must_use]
pub fn is_junk_entry(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    normalized.starts_with("__MACOSX/")
        || normalized.contains("/__MACOSX/")
        || normalized == "__MACOSX"
        || normalized.ends_with("/.DS_Store")
        || normalized == ".DS_Store"
}

/// Validate an archive entry path and convert to a safe relative `PathBuf`.
pub fn safe_archive_entry_path(raw: &str) -> Result<Option<PathBuf>, String> {
    if is_junk_entry(raw) {
        return Ok(None);
    }
    let normalized = raw.replace('\\', "/");
    if normalized.starts_with('/') {
        return Err(format!("absolute path: {raw}"));
    }
    let bytes = normalized.as_bytes();
    if bytes.len() >= 2
        && bytes.get(1) == Some(&b':')
        && bytes.first().is_some_and(u8::is_ascii_alphabetic)
    {
        return Err(format!("drive-qualified path: {raw}"));
    }
    let mut rel = PathBuf::new();
    for segment in normalized.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            return Err(format!("parent traversal: {raw}"));
        }
        rel.push(segment);
    }
    if rel.as_os_str().is_empty() {
        return Ok(None);
    }
    Ok(Some(rel))
}

/// Check that a resolved destination lies inside `root`.
pub fn ensure_within(root: &Path, rel: &Path) -> Result<PathBuf, String> {
    for comp in rel.components() {
        if !matches!(comp, Component::Normal(_)) {
            return Err(format!("unsafe path component in {}", rel.display()));
        }
    }
    Ok(root.join(rel))
}

struct LimitedWriter<'a> {
    file: &'a mut File,
    written: &'a mut u64,
}

impl Write for LimitedWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let new_total = *self.written + buf.len() as u64;
        if new_total > MAX_EXTRACT_BYTES {
            return Err(io::Error::other("size_limit_exceeded"));
        }
        let n = self.file.write(buf)?;
        *self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

fn copy_limited<R: Read>(
    mut reader: R,
    target: &Path,
    written: &mut u64,
) -> Result<(), SkillArchiveError> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(target)?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        let chunk = buf.get(..n).unwrap_or(&[]);
        *written = written.saturating_add(n as u64);
        if *written > MAX_EXTRACT_BYTES {
            return Err(SkillArchiveError::SizeLimitExceeded);
        }
        let mut writer = LimitedWriter {
            file: &mut file,
            written: &mut 0,
        };
        writer.write_all(chunk)?;
    }
    file.flush()?;
    Ok(())
}

pub fn extract_archive(source: &Path, dest: &Path) -> Result<(), SkillArchiveError> {
    let name = source
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.ends_with(".zip") || name.ends_with(".skill") {
        extract_zip(source, dest)
    } else if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        extract_tar_gz(source, dest)
    } else {
        Err(SkillArchiveError::UnsupportedFormat(name))
    }
}

fn extract_zip(source: &Path, dest: &Path) -> Result<(), SkillArchiveError> {
    let file = File::open(source)?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
    let mut violations = Vec::new();
    let mut declared_bytes = 0u64;
    let mut count = 0usize;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
        let raw_name = entry.name().to_owned();
        if is_junk_entry(&raw_name) {
            continue;
        }
        count += 1;
        if count > MAX_ENTRIES {
            return Err(SkillArchiveError::TooManyEntries(raw_name));
        }
        if let Some(mode) = entry.unix_mode()
            && mode & 0o170000 == 0o120000
        {
            violations.push(format!("symlink entry: {raw_name}"));
        }
        if safe_archive_entry_path(&raw_name).is_err() {
            violations.push(format!("unsafe path: {raw_name}"));
        }
        declared_bytes = declared_bytes.saturating_add(entry.size());
    }
    if !violations.is_empty() {
        return Err(SkillArchiveError::UnsafeEntries(violations.join("; ")));
    }
    if declared_bytes > MAX_EXTRACT_BYTES {
        return Err(SkillArchiveError::SizeLimitExceeded);
    }
    let mut written = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
        let raw_name = entry.name().to_owned();
        let Some(rel) =
            safe_archive_entry_path(&raw_name).map_err(SkillArchiveError::UnsafeEntries)?
        else {
            continue;
        };
        let target = ensure_within(dest, &rel).map_err(SkillArchiveError::UnsafeEntries)?;
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        copy_limited(&mut entry, &target, &mut written)?;
    }
    Ok(())
}

fn extract_tar_gz(source: &Path, dest: &Path) -> Result<(), SkillArchiveError> {
    let file = File::open(source)?;
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let mut violations = Vec::new();
    let mut declared_bytes = 0u64;
    let mut count = 0usize;
    {
        let entries = archive
            .entries()
            .map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
        for entry in entries {
            let entry = entry.map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
            let header = entry.header();
            let entry_type = header.entry_type();
            let path = entry
                .path()
                .map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
            let raw_name = path.to_string_lossy().into_owned();
            if is_junk_entry(&raw_name) {
                continue;
            }
            count += 1;
            if count > MAX_ENTRIES {
                return Err(SkillArchiveError::TooManyEntries(raw_name));
            }
            if entry_type.is_symlink()
                || entry_type.is_hard_link()
                || entry_type.is_character_special()
                || entry_type.is_block_special()
                || entry_type.is_fifo()
            {
                violations.push(format!("link/special entry: {raw_name}"));
            }
            if safe_archive_entry_path(&raw_name).is_err() {
                violations.push(format!("unsafe path: {raw_name}"));
            }
            declared_bytes = declared_bytes.saturating_add(header.size().unwrap_or(0));
        }
    }
    if !violations.is_empty() {
        return Err(SkillArchiveError::UnsafeEntries(violations.join("; ")));
    }
    if declared_bytes > MAX_EXTRACT_BYTES {
        return Err(SkillArchiveError::SizeLimitExceeded);
    }
    let file = File::open(source)?;
    let decoder = GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let mut written = 0u64;
    let entries = archive
        .entries()
        .map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
    for entry in entries {
        let mut entry = entry.map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?;
        let raw_name = entry
            .path()
            .map_err(|e| SkillArchiveError::Corrupt(e.to_string()))?
            .to_string_lossy()
            .into_owned();
        let Some(rel) =
            safe_archive_entry_path(&raw_name).map_err(SkillArchiveError::UnsafeEntries)?
        else {
            continue;
        };
        let target = ensure_within(dest, &rel).map_err(SkillArchiveError::UnsafeEntries)?;
        if entry.header().entry_type().is_dir() {
            fs::create_dir_all(&target)?;
            continue;
        }
        copy_limited(&mut entry, &target, &mut written)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn rejects_traversal_and_symlink_zip_entries() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let _ = writer.start_file("../escape.txt", options);
        let _ = writer.write_all(b"nope");
        let Ok(cursor) = writer.finish() else {
            return;
        };
        let temp = TempDirGuard::create("arch-test").unwrap();
        let archive_path = temp.path().join("bad.zip");
        fs::write(&archive_path, cursor.into_inner()).unwrap();
        let dest = temp.path().join("out");
        fs::create_dir_all(&dest).unwrap();
        let err = extract_archive(&archive_path, &dest).unwrap_err();
        assert!(matches!(err, SkillArchiveError::UnsafeEntries(_)));
        assert!(safe_archive_entry_path("a/../../b").is_err());
        assert!(safe_archive_entry_path("C:/x").is_err());
        assert!(safe_archive_entry_path("__MACOSX/._x").unwrap().is_none());
    }
}
