//! Parent-death watch for `coffer-proxy` (zero `#[cfg(target_os)]` leaks outside
//! `coffer-infra`). On macOS it uses `kqueue` `EVFILT_PROC` `NOTE_EXIT`.

use std::time::Duration;

use tokio::sync::watch;

/// Spawn a watcher that flips the channel to `true` as soon as the parent process
/// (`expected_ppid`) exits or the process gets reparented.
// SAFETY: Calls `libc::getppid()` on non-macOS Unix targets to detect parent exit.
#[allow(unsafe_code)]
#[must_use]
pub fn spawn_parent_death_watch(expected_ppid: i32) -> watch::Receiver<bool> {
    let (tx, rx) = watch::channel(false);
    let _ = std::thread::Builder::new()
        .name("coffer-parent-watch".to_owned())
        .spawn(move || {
            #[cfg(target_os = "macos")]
            {
                macos_watch_loop(expected_ppid, &tx);
            }
            #[cfg(not(target_os = "macos"))]
            {
                loop {
                    let ppid = unsafe { libc::getppid() };
                    if ppid != expected_ppid || *tx.borrow() {
                        let _ = tx.send(true);
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        });
    rx
}

// SAFETY: Uses `kqueue`/`kevent` (`EVFILT_PROC`/`NOTE_EXIT`) on the parent PID and closes `kq` before returning.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn macos_watch_loop(expected_ppid: i32, tx: &watch::Sender<bool>) {
    unsafe {
        if libc::getppid() != expected_ppid {
            let _ = tx.send(true);
            return;
        }
        let kq = libc::kqueue();
        if kq < 0 {
            loop {
                if libc::getppid() != expected_ppid {
                    let _ = tx.send(true);
                    return;
                }
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        let change = libc::kevent {
            ident: expected_ppid as libc::uintptr_t,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_EXIT,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        let rc = libc::kevent(kq, &change, 1, std::ptr::null_mut(), 0, std::ptr::null());
        if rc < 0 {
            let _ = tx.send(true);
            libc::close(kq);
            return;
        }
        // Re-check after registering to avoid the fork/exit race.
        if libc::getppid() != expected_ppid {
            let _ = tx.send(true);
            libc::close(kq);
            return;
        }
        loop {
            let mut event: libc::kevent = std::mem::zeroed();
            let timeout = libc::timespec {
                tv_sec: 0,
                tv_nsec: 250_000_000,
            };
            let n = libc::kevent(kq, std::ptr::null(), 0, &mut event, 1, &timeout);
            if n > 0 || libc::getppid() != expected_ppid {
                let _ = tx.send(true);
                break;
            }
            if *tx.borrow() {
                break;
            }
        }
        libc::close(kq);
    }
}

/// Convert an inherited raw fd into a `std::os::unix::net::UnixStream` (proxy side).
// SAFETY: Caller transfers exclusive ownership of an inherited valid Unix stream fd (`fd >= 0`).
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn unix_stream_from_raw_fd(fd: i32) -> std::io::Result<std::os::unix::net::UnixStream> {
    use std::os::unix::io::FromRawFd;
    if fd < 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "invalid control fd",
        ));
    }
    Ok(unsafe { std::os::unix::net::UnixStream::from_raw_fd(fd) })
}

/// Create an anonymous full-duplex `socketpair(AF_UNIX, SOCK_STREAM, 0)` returning
/// `(parent_fd, child_fd)` with `FD_CLOEXEC` set on both ends.
// SAFETY: `socketpair` writes 2 valid fds into `fds`; both are closed on any `fcntl` failure.
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn create_socketpair() -> std::io::Result<(i32, i32)> {
    let mut fds = [0i32; 2];
    let rc = unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, fds.as_mut_ptr()) };
    if rc != 0 {
        return Err(std::io::Error::last_os_error());
    }
    let [parent, child] = fds;
    let apply_cloexec = |fd: i32| -> std::io::Result<()> {
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        if flags < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    };
    if let Err(err) = apply_cloexec(parent).and_then(|()| apply_cloexec(child)) {
        unsafe {
            libc::close(parent);
            libc::close(child);
        }
        return Err(err);
    }
    Ok((parent, child))
}

/// Clear `FD_CLOEXEC` on `fd` (called from `pre_exec` in the child process).
// SAFETY: Async-signal-safe `fcntl(F_GETFD/F_SETFD)` on the inherited socketpair fd in `pre_exec`.
#[cfg(unix)]
#[allow(unsafe_code)]
pub fn clear_cloexec(fd: i32) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFD);
        if flags >= 0 {
            let _ = libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
        }
    }
}
