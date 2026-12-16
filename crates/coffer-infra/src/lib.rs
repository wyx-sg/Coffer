//! Infrastructure adapters (filesystem, OS security tier, UDS, SQLite, git CLI).
//! Only `coffer-infra` (and `coffer-desktop`) may contain `#[cfg(target_os = ...)]`.

use std::path::PathBuf;

use coffer_app::EnvironmentPort;
use coffer_domain::SecurityTier;

/// Default Coffer home directory.
/// Debug builds isolate state to `~/.coffer-v2` so they never collide with daily `v0.x`.
#[must_use]
pub fn default_coffer_home() -> PathBuf {
    let base = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    if cfg!(debug_assertions) {
        base.join(".coffer-v2")
    } else {
        base.join(".coffer")
    }
}

/// Detect the honest active security tier for the host platform.
#[must_use]
pub fn detect_security_tier() -> SecurityTier {
    #[cfg(target_os = "macos")]
    {
        SecurityTier::MacosHardened
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            SecurityTier::LinuxSecretService
        } else {
            SecurityTier::HeadlessPassphrase
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        SecurityTier::HeadlessPassphrase
    }
}

pub struct HostEnvironment {
    home: PathBuf,
}

impl HostEnvironment {
    #[must_use]
    pub fn new() -> Self {
        Self {
            home: default_coffer_home(),
        }
    }
}

impl Default for HostEnvironment {
    fn default() -> Self {
        Self::new()
    }
}

impl EnvironmentPort for HostEnvironment {
    fn home_dir(&self) -> String {
        self.home.display().to_string()
    }

    fn security_tier(&self) -> SecurityTier {
        detect_security_tier()
    }

    fn daemon_reachable(&self) -> bool {
        self.home.join("run").join("daemon.sock").exists()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_builds_isolate_home_to_coffer_v2() {
        let home = default_coffer_home();
        assert!(home.ends_with(".coffer-v2"));
    }
}
