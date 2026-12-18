//! Small filesystem helpers shared by sync modules (unique temp names, atomic writes).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unique sibling temp path (pid + counter + random) so concurrent writers never collide.
#[must_use]
pub fn unique_temp_path(target: &Path) -> PathBuf {
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let random = rand::random::<u64>();
    let name = target
        .file_name()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_owned());
    target.with_file_name(format!(".{name}.tmp-{pid}-{seq}-{random:016x}"))
}

/// Atomically write bytes through a unique temp file and rename. `mode` sets unix permissions.
pub fn atomic_write_mode(path: &Path, bytes: &[u8], mode: Option<u32>) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = unique_temp_path(path);
    let result = (|| -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if let Some(mode) = mode {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(mode);
        }
        #[cfg(not(unix))]
        let _ = mode;
        let mut file = options.open(&temp)?;
        use std::io::Write as _;
        file.write_all(bytes)?;
        let _ = file.sync_all();
        drop(file);
        fs::rename(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn atomic_write_string(path: &Path, text: &str, mode: Option<u32>) -> io::Result<()> {
    atomic_write_mode(path, text.as_bytes(), mode)
}
