//! Canonical Coffer three-store layout (`vault/`, `local/`, `runs.db`) and `0700` run dir.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Default Coffer home directory.
/// Debug builds isolate state to `~/.coffer-v2` so they never collide with daily `v0.x`.
/// Release builds resolve the true user home via `getpwuid_r(getuid())` (never trusting `$HOME`).
#[must_use]
pub fn default_coffer_home() -> PathBuf {
    let base = if cfg!(debug_assertions) {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| crate::platform_security::hardened_user_home().ok())
            .unwrap_or_else(|| PathBuf::from("."))
    } else {
        crate::platform_security::hardened_user_home().unwrap_or_else(|_| PathBuf::from("."))
    };
    if cfg!(debug_assertions) {
        base.join(".coffer-v2")
    } else {
        base.join(".coffer")
    }
}

#[derive(Debug, Clone)]
pub struct CofferPaths {
    home: PathBuf,
}

impl CofferPaths {
    #[must_use]
    pub fn new(home: PathBuf) -> Self {
        Self { home }
    }

    #[must_use]
    pub fn default_for_build() -> Self {
        Self::new(default_coffer_home())
    }

    #[must_use]
    pub fn home(&self) -> &Path {
        &self.home
    }

    #[must_use]
    pub fn vault_dir(&self) -> PathBuf {
        self.home.join("vault")
    }

    #[must_use]
    pub fn secrets_dir(&self) -> PathBuf {
        self.vault_dir().join("secrets")
    }

    #[must_use]
    pub fn http_tools_dir(&self) -> PathBuf {
        self.vault_dir().join("http-tools")
    }

    #[must_use]
    pub fn skills_dir(&self) -> PathBuf {
        self.vault_dir().join("skills")
    }

    #[must_use]
    pub fn knowledge_dir(&self) -> PathBuf {
        self.vault_dir().join("knowledge")
    }

    #[must_use]
    pub fn local_dir(&self) -> PathBuf {
        self.home.join("local")
    }

    #[must_use]
    pub fn policy_dir(&self) -> PathBuf {
        self.local_dir().join("policy")
    }

    #[must_use]
    pub fn tool_outputs_dir(&self) -> PathBuf {
        self.local_dir().join("tmp").join("tool-outputs")
    }

    #[must_use]
    pub fn channels_config_path(&self) -> PathBuf {
        self.local_dir().join("channels.toml")
    }

    #[must_use]
    pub fn channel_peers_path(&self) -> PathBuf {
        self.local_dir().join("channel-peers.json")
    }

    #[must_use]
    pub fn media_dir(&self, channel_uid: &str) -> PathBuf {
        self.local_dir().join("media").join(channel_uid)
    }

    #[must_use]
    pub fn vendor_dir(&self) -> PathBuf {
        self.home.join("vendor")
    }

    #[must_use]
    pub fn experiments_path(&self) -> PathBuf {
        self.local_dir().join("experiments.toml")
    }

    #[must_use]
    pub fn run_dir(&self) -> PathBuf {
        self.home.join("run")
    }

    #[must_use]
    pub fn agent_sock(&self) -> PathBuf {
        self.run_dir().join("agent.sock")
    }

    #[must_use]
    pub fn admin_sock(&self) -> PathBuf {
        self.run_dir().join("admin.sock")
    }

    #[must_use]
    pub fn group_sock(&self) -> PathBuf {
        self.run_dir().join("group.sock")
    }

    #[must_use]
    pub fn daemon_sock(&self) -> PathBuf {
        self.run_dir().join("daemon.sock")
    }

    #[must_use]
    pub fn runs_db(&self) -> PathBuf {
        self.home.join("runs.db")
    }

    #[must_use]
    pub fn vault_meta_dir(&self) -> PathBuf {
        self.vault_dir().join(".coffer")
    }

    #[must_use]
    pub fn sync_dir(&self) -> PathBuf {
        self.local_dir().join("sync")
    }

    #[must_use]
    pub fn sync_state_path(&self) -> PathBuf {
        self.sync_dir().join("state.toml")
    }

    #[must_use]
    pub fn sync_trusted_path(&self) -> PathBuf {
        self.sync_dir().join("trusted.toml")
    }

    #[must_use]
    pub fn sync_holds_dir(&self) -> PathBuf {
        self.sync_dir().join("holds")
    }

    #[must_use]
    pub fn sync_stash_dir(&self) -> PathBuf {
        self.sync_dir().join("apply-stash")
    }

    #[must_use]
    pub fn sync_conflict_export_dir(&self) -> PathBuf {
        self.sync_dir().join("conflicts")
    }

    #[must_use]
    pub fn sync_undo_dir(&self) -> PathBuf {
        self.sync_dir().join("undo")
    }

    #[must_use]
    pub fn sync_join_plan_path(&self) -> PathBuf {
        self.sync_dir().join("join-plan.json")
    }

    #[must_use]
    pub fn sync_lock_path(&self) -> PathBuf {
        self.run_dir().join("sync.lock")
    }

    /// Create the core directory layout with strict `0700` permissions on sensitive directories.
    pub fn ensure_layout(&self) -> io::Result<()> {
        for dir in [
            self.home.clone(),
            self.vault_dir(),
            self.secrets_dir(),
            self.http_tools_dir(),
            self.skills_dir(),
            self.knowledge_dir(),
            self.local_dir(),
            self.policy_dir(),
            self.run_dir(),
        ] {
            fs::create_dir_all(&dir)?;
        }
        set_dir_mode_0700(&self.home)?;
        set_dir_mode_0700(&self.local_dir())?;
        set_dir_mode_0700(&self.run_dir())?;
        Ok(())
    }
}

fn set_dir_mode_0700(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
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
