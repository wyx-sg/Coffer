//! Bidirectional UDS peer authentication:
//! - same-UID check via `getpeereid` on macOS;
//! - macOS signed-app verification via `LOCAL_PEERTOKEN` + `SecCodeCheckValidity`
//!   only when `macos-privileged` and `COFFER_TEAM_ID` are available;
//! - honest fallback to UID-only security tier otherwise.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::extract::connect_info::Connected;
use axum::serve::{IncomingStream, Listener};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{UnixListener, UnixStream};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerIdentity {
    pub uid: u32,
    pub pid: Option<i32>,
    pub is_signed_coffer_app: bool,
}

#[derive(Debug, Error)]
pub enum UdsAuthError {
    #[error("unable to read peer credentials: {0}")]
    PeerCredentials(String),
    #[error("peer uid {peer} does not match daemon uid {expected}")]
    UidMismatch { peer: u32, expected: u32 },
}

/// Bundle identifier of the signed Coffer.app peer (matches `tauri.conf.json`).
pub const COFFER_BUNDLE_ID: &str = "dev.coffer.desktop";

/// Whether this build can verify a signed Coffer.app peer.
#[must_use]
pub fn signed_peer_verification_available() -> bool {
    cfg!(all(target_os = "macos", feature = "macos-privileged"))
        && option_env!("COFFER_TEAM_ID").is_some()
}

// SAFETY: Delegates to `peer_uid_pid` on a live connected UDS file descriptor.
#[allow(unsafe_code)]
pub fn peer_identity_from_fd(fd: i32) -> Result<PeerIdentity, UdsAuthError> {
    #[cfg(unix)]
    {
        let (uid, pid) = peer_uid_pid(fd)?;
        let is_signed =
            signed_peer_verification_available() && verify_signed_peer(fd, COFFER_BUNDLE_ID);
        Ok(PeerIdentity {
            uid,
            pid,
            is_signed_coffer_app: is_signed,
        })
    }
    #[cfg(not(unix))]
    {
        let _ = fd;
        Ok(PeerIdentity {
            uid: 0,
            pid: None,
            is_signed_coffer_app: false,
        })
    }
}

// SAFETY: `getpeereid` and `getsockopt(LOCAL_PEERPID)` read stack-allocated out-params on a valid UDS fd.
#[cfg(unix)]
#[allow(unsafe_code)]
fn peer_uid_pid(fd: i32) -> Result<(u32, Option<i32>), UdsAuthError> {
    #[cfg(target_os = "macos")]
    {
        let mut euid: libc::uid_t = 0;
        let mut egid: libc::gid_t = 0;
        let rc = unsafe { libc::getpeereid(fd, &mut euid, &mut egid) };
        if rc != 0 {
            return Err(UdsAuthError::PeerCredentials(
                std::io::Error::last_os_error().to_string(),
            ));
        }
        // LOCAL_PEERPID = 0x002 on macOS
        let mut pid: libc::pid_t = 0;
        let mut len: libc::socklen_t = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        let pid_rc = unsafe {
            libc::getsockopt(
                fd,
                libc::SOL_LOCAL,
                0x002,
                (&mut pid as *mut libc::pid_t).cast(),
                &mut len,
            )
        };
        let pid_opt = if pid_rc == 0 && pid > 0 {
            Some(pid)
        } else {
            None
        };
        Ok((euid as u32, pid_opt))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = fd;
        Err(UdsAuthError::PeerCredentials(
            "unsupported platform".to_owned(),
        ))
    }
}

fn verify_signed_peer(fd: i32, bundle_id: &str) -> bool {
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        let Some(team_id) = option_env!("COFFER_TEAM_ID") else {
            return false;
        };
        crate::macos_native::uds_verify_peer(fd, team_id, bundle_id)
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        let _ = (fd, bundle_id);
        false
    }
}

/// Current process effective uid.
#[must_use]
pub fn current_euid() -> u32 {
    #[cfg(unix)]
    {
        // SAFETY: `libc::geteuid()` is a pure syscall with no pointer arguments or preconditions.
        #[allow(unsafe_code)]
        unsafe {
            libc::geteuid() as u32
        }
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// Enforce same-UID for an incoming UDS connection.
pub fn require_same_uid(peer_uid: u32) -> Result<(), UdsAuthError> {
    let expected = current_euid();
    if peer_uid != expected {
        return Err(UdsAuthError::UidMismatch {
            peer: peer_uid,
            expected,
        });
    }
    Ok(())
}

/// Client-side mutual authentication for `Coffer.app` connecting to `admin.sock`:
/// enforces same-UID always, and in signed release builds (or when
/// `COFFER_REQUIRE_SIGNED_PEER=1`) verifies the server peer via `LOCAL_PEERTOKEN`
/// + `SecCodeCheckValidity` against `COFFER_TEAM_ID` + `dev.coffer.desktop`.
pub fn verify_daemon_peer(stream: &UnixStream) -> Result<PeerIdentity, UdsAuthError> {
    #[cfg(unix)]
    let peer = {
        use std::os::fd::AsRawFd;
        peer_identity_from_fd(stream.as_raw_fd())?
    };
    #[cfg(not(unix))]
    let peer = {
        let _ = stream;
        PeerIdentity {
            uid: 0,
            pid: None,
            is_signed_coffer_app: false,
        }
    };
    require_same_uid(peer.uid)?;
    let require_signed = !cfg!(any(debug_assertions, feature = "e2e"))
        || std::env::var("COFFER_REQUIRE_SIGNED_PEER").ok().as_deref() == Some("1");
    if require_signed && !peer.is_signed_coffer_app {
        return Err(UdsAuthError::PeerCredentials(
            "daemon UDS peer failed signed Coffer.app attestation".to_owned(),
        ));
    }
    Ok(peer)
}

/// Tokio Unix stream paired with its verified peer identity.
pub struct PeerStream {
    inner: UnixStream,
    peer: PeerIdentity,
}

impl PeerStream {
    #[must_use]
    pub fn peer(&self) -> &PeerIdentity {
        &self.peer
    }

    #[must_use]
    pub fn into_parts(self) -> (UnixStream, PeerIdentity) {
        (self.inner, self.peer)
    }
}

impl AsyncRead for PeerStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for PeerStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Axum listener enforcing same-UID peers and injecting `PeerIdentity` as ConnectInfo.
pub struct PeerListener {
    inner: UnixListener,
}

impl PeerListener {
    pub fn bind(path: &std::path::Path) -> io::Result<Self> {
        let inner = UnixListener::bind(path)?;
        Ok(Self { inner })
    }
}

impl Listener for PeerListener {
    type Io = PeerStream;
    type Addr = PeerIdentity;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.inner.accept().await {
                Ok((stream, _)) => {
                    #[cfg(unix)]
                    let peer = {
                        use std::os::fd::AsRawFd;
                        match peer_identity_from_fd(stream.as_raw_fd()) {
                            Ok(peer) => peer,
                            Err(_) => continue,
                        }
                    };
                    #[cfg(not(unix))]
                    let peer = PeerIdentity {
                        uid: 0,
                        pid: None,
                        is_signed_coffer_app: false,
                    };
                    if require_same_uid(peer.uid).is_err() {
                        continue;
                    }
                    return (
                        PeerStream {
                            inner: stream,
                            peer: peer.clone(),
                        },
                        peer,
                    );
                }
                Err(_) => {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(PeerIdentity {
            uid: current_euid(),
            pid: Some(std::process::id() as i32),
            is_signed_coffer_app: false,
        })
    }
}

impl Connected<IncomingStream<'_, PeerListener>> for PeerIdentity {
    fn connect_info(stream: IncomingStream<'_, PeerListener>) -> Self {
        stream.io().peer().clone()
    }
}
