//! Advisory single-instance lock for the daemon home (`run/daemon.lock`).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::paths::CofferPaths;

#[derive(Debug)]
pub enum LockError {
    AlreadyRunning,
    Io(io::Error),
}

impl From<io::Error> for LockError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// Acquire a non-blocking exclusive lock on `run/daemon.lock`; the file stays
/// locked for as long as the returned handle is alive.
pub fn acquire_daemon_lock(paths: &CofferPaths) -> Result<File, LockError> {
    paths.ensure_layout()?;
    let lock_path = paths.run_dir().join("daemon.lock");
    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)?;
    lock_exclusive_nonblocking(&file)?;
    let _ = file.set_len(0);
    let _ = writeln!(&mut file, "{}", std::process::id());
    Ok(file)
}

// SAFETY: `libc::flock` operates only on the valid open file descriptor `file.as_raw_fd()`.
#[cfg(unix)]
#[allow(unsafe_code)]
fn lock_exclusive_nonblocking(file: &File) -> Result<(), LockError> {
    use std::os::unix::io::AsRawFd;
    // SAFETY: `flock` only inspects the valid open file descriptor and takes no pointers.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::EWOULDBLOCK) || err.raw_os_error() == Some(libc::EAGAIN) {
        return Err(LockError::AlreadyRunning);
    }
    Err(LockError::Io(err))
}

#[cfg(not(unix))]
fn lock_exclusive_nonblocking(_file: &File) -> Result<(), LockError> {
    Ok(())
}

/// Open and lock a standalone path (used by tests and tools).
pub fn acquire_path_lock(path: &Path) -> Result<File, LockError> {
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    lock_exclusive_nonblocking(&file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn second_lock_is_rejected_without_removing_the_first() {
        let base = std::env::temp_dir().join(format!(
            "coffer-lock-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&base).unwrap();
        let path = base.join("daemon.lock");
        let first = acquire_path_lock(&path);
        assert!(first.is_ok());
        let second = acquire_path_lock(&path);
        assert!(matches!(second, Err(LockError::AlreadyRunning)));
        drop(first);
        assert!(acquire_path_lock(&path).is_ok());
        let _ = std::fs::remove_dir_all(&base);
    }
}
