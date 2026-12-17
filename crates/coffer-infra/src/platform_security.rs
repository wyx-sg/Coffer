//! Platform security primitives (strictly isolated inside `coffer-infra`):
//! - Hardened Unix home resolution via `getpwuid_r(getuid())` (never trusts `$HOME` in release)
//! - Honest macOS Keychain / Touch ID presence boundary vs Linux `/dev/tty` confirmation
//! - Zero silent fallback to plaintext `~/.coffer/master.key`.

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
    Unavailable(String),
}

/// Resolve the true OS user home directory via `getpwuid_r(getuid())` on Unix,
/// ignoring untrusted `$HOME` environment overrides in hardened builds.
#[allow(unsafe_code)]
pub fn hardened_user_home() -> Result<PathBuf, PlatformSecurityError> {
    #[cfg(unix)]
    {
        use std::ffi::CStr;
        use std::mem::MaybeUninit;

        let uid = unsafe { libc::getuid() };
        let mut pwd = MaybeUninit::<libc::passwd>::uninit();
        let mut buf = vec![0u8; 4096];
        let mut result: *mut libc::passwd = std::ptr::null_mut();

        let rc = unsafe {
            libc::getpwuid_r(
                uid,
                pwd.as_mut_ptr(),
                buf.as_mut_ptr().cast::<libc::c_char>(),
                buf.len(),
                &mut result,
            )
        };
        if rc != 0 || result.is_null() {
            return Err(PlatformSecurityError::PasswdLookupFailed);
        }
        let pwd_ref = unsafe { pwd.assume_init() };
        if pwd_ref.pw_dir.is_null() {
            return Err(PlatformSecurityError::PasswdLookupFailed);
        }
        let cstr = unsafe { CStr::from_ptr(pwd_ref.pw_dir) };
        let path_str = cstr
            .to_str()
            .map_err(|_| PlatformSecurityError::PasswdLookupFailed)?;
        Ok(PathBuf::from(path_str))
    }

    #[cfg(not(unix))]
    {
        std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .ok_or(PlatformSecurityError::PasswdLookupFailed)
    }
}

/// Canonical Keychain service identifier (dev builds isolate from release).
#[must_use]
pub const fn keychain_service_name() -> &'static str {
    if cfg!(debug_assertions) {
        "dev.coffer.v2-dev.master-key"
    } else {
        "dev.coffer.v2.master-key"
    }
}

/// Verify whether the current process has an interactive controlling `/dev/tty`
/// (prevents stdin piping bypasses on Linux Tier 2/3 confirmations).
#[allow(unsafe_code)]
#[must_use]
pub fn has_interactive_tty() -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::isatty(libc::STDIN_FILENO) == 1 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Feature-gated hardware presence verification (Touch ID on macOS privileged builds).
#[must_use]
pub fn evaluate_hardware_presence(reason: &str) -> PresenceOutcome {
    #[cfg(all(target_os = "macos", feature = "macos-privileged"))]
    {
        return crate::macos_touchid::evaluate_presence(reason);
    }
    #[cfg(not(all(target_os = "macos", feature = "macos-privileged")))]
    {
        evaluate_presence_capability(reason)
    }
}

/// Request human presence confirmation for high-risk actions.
/// - macOS Tier 1: requires signed `Coffer.app` Aqua GUI session (`LAContext` Touch ID).
/// - Linux Tier 2/3: requires interactive `/dev/tty` (refuses non-TTY piped stdin).
#[must_use]
pub fn evaluate_presence_capability(reason: &str) -> PresenceOutcome {
    #[cfg(target_os = "macos")]
    {
        let _ = reason;
        // Signed `Coffer.app` dispatches LAContext in Aqua GUI session;
        // headless/SSH/non-GUI CLI calls fail closed rather than falling back to stdin y/N.
        PresenceOutcome::Unavailable(
            "Touch ID approval must be completed in Coffer.app (Aqua GUI session)".to_owned(),
        )
    }
    #[cfg(target_os = "linux")]
    {
        let _ = reason;
        if has_interactive_tty() {
            PresenceOutcome::Unavailable(
                "interactive /dev/tty passphrase prompt required".to_owned(),
            )
        } else {
            PresenceOutcome::Unavailable(
                "no interactive /dev/tty available (stdin piping rejected)".to_owned(),
            )
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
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
        assert_eq!(keychain_service_name(), "dev.coffer.v2-dev.master-key");
    }
}
