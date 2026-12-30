//! Platform security primitives (strictly isolated inside `axrel-infra`):
//! - Hardened Unix home resolution via `getpwuid_r(getuid())` (never trusts `$HOME` in release)
//! - Honest macOS Keychain / Touch ID presence boundary
//! - Zero silent fallback to plaintext `~/.axrel/master.key`.

use std::path::PathBuf;

use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PlatformSecurityError {
    #[error("unable to resolve passwd home directory for current uid")]
    PasswdLookupFailed,
    #[error("human presence check denied by user")]
    PresenceDenied,
    #[error("human presence unavailable in current session: {0}")]
    PresenceUnavailable(String),
    #[error("keychain operation failed: {0}")]
    KeychainFailed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PresenceOutcome {
    Approved,
    Denied,
    TimedOut,
    Unavailable(String),
}

/// Resolve the true OS user home directory via `getpwuid_r(getuid())` on Unix,
/// ignoring untrusted `$HOME` environment overrides in hardened builds.
// SAFETY: Calls re-entrant `getpwuid_r` with a valid 4 KiB buffer and checks `rc == 0` and non-null pointers.
#[allow(unsafe_code)]
pub fn hardened_user_home() -> Result<PathBuf, PlatformSecurityError> {
    #[cfg(unix)]
    {
        use std::ffi::CStr;
        use std::mem::MaybeUninit;

        let mut pwd = MaybeUninit::<libc::passwd>::uninit();
        let mut buf = vec![0u8; 4096];
        let mut result: *mut libc::passwd = std::ptr::null_mut();

        let path_str = unsafe {
            let uid = libc::getuid();
            let rc = libc::getpwuid_r(
                uid,
                pwd.as_mut_ptr(),
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
                &mut result,
            );
            if rc != 0 || result.is_null() {
                return Err(PlatformSecurityError::PasswdLookupFailed);
            }
            let pwd_ref = pwd.assume_init();
            if pwd_ref.pw_dir.is_null() {
                return Err(PlatformSecurityError::PasswdLookupFailed);
            }
            CStr::from_ptr(pwd_ref.pw_dir)
                .to_str()
                .map_err(|_| PlatformSecurityError::PasswdLookupFailed)?
                .to_owned()
        };
        Ok(PathBuf::from(path_str))
    }

    #[cfg(not(unix))]
    {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .ok_or(PlatformSecurityError::PasswdLookupFailed)
    }
}

/// Resolve the true OS user login shell via `getpwuid_r(getuid())` on Unix,
/// never trusting mutable `$SHELL`.
// SAFETY: Calls re-entrant `getpwuid_r` with a valid 4 KiB buffer and checks `rc == 0` and non-null pointers.
#[allow(unsafe_code)]
#[must_use]
pub fn hardened_user_shell() -> Option<String> {
    #[cfg(unix)]
    {
        use std::ffi::CStr;
        use std::mem::MaybeUninit;

        let mut pwd = MaybeUninit::<libc::passwd>::uninit();
        let mut buf = vec![0u8; 4096];
        let mut result: *mut libc::passwd = std::ptr::null_mut();
        unsafe {
            let uid = libc::getuid();
            let rc = libc::getpwuid_r(
                uid,
                pwd.as_mut_ptr(),
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
                &mut result,
            );
            if rc != 0 || result.is_null() {
                return None;
            }
            let pwd_ref = pwd.assume_init();
            if pwd_ref.pw_shell.is_null() {
                return None;
            }
            let shell = CStr::from_ptr(pwd_ref.pw_shell).to_str().ok()?.trim();
            (!shell.is_empty()).then(|| shell.to_owned())
        }
    }
    #[cfg(not(unix))]
    {
        None
    }
}

/// Canonical Keychain service identifier (dev builds isolate from release).
#[must_use]
pub const fn keychain_service_name() -> &'static str {
    if cfg!(debug_assertions) {
        "dev.axrel.v2-dev.master-key"
    } else {
        "dev.axrel.v2.master-key"
    }
}

/// Feature-gated hardware presence verification (Touch ID on macOS privileged builds).
#[must_use]
pub fn evaluate_hardware_presence(reason: &str) -> PresenceOutcome {
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        crate::macos_touchid::evaluate_presence(reason)
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        evaluate_presence_capability(reason)
    }
}

/// Request human presence confirmation for high-risk actions on Apple Silicon macOS.
/// Only a signed `Axrel.app` Aqua GUI session (`LAContext` Touch ID) can approve;
/// headless/SSH/non-GUI CLI calls fail closed.
#[must_use]
pub fn evaluate_presence_capability(reason: &str) -> PresenceOutcome {
    #[cfg(target_os = "macos")]
    {
        let _ = reason;
        // Signed `Axrel.app` dispatches LAContext in Aqua GUI session;
        // headless/SSH/non-GUI CLI calls fail closed rather than falling back to stdin y/N.
        PresenceOutcome::Unavailable(
            "Touch ID approval must be completed in Axrel.app (Aqua GUI session)".to_owned(),
        )
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = reason;
        PresenceOutcome::Unavailable("unsupported platform".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardened_user_home_resolves_via_passwd() {
        let home = hardened_user_home().unwrap();
        assert!(home.is_absolute());
        assert!(home.exists());
    }

    #[test]
    fn dev_builds_use_isolated_keychain_service_name() {
        assert_eq!(keychain_service_name(), "dev.axrel.v2-dev.master-key");
    }
}
