//! Git CLI wrapper for `~/.axrel/vault/` backup and machine migration
//! (`axrel vault push`, `axrel vault pull`, `axrel init --from <git-url>`).

use std::path::Path;
use std::process::Command;

use thiserror::Error;

use crate::env_hardening::STRIPPED_PROXY_ENV_VARS;

#[derive(Debug, Error)]
pub enum VaultGitError {
    #[error("failed to execute git: {0}")]
    Io(#[from] std::io::Error),
    #[error("git command failed ({code}): {stderr}")]
    GitFailed { code: i32, stderr: String },
    #[error("vault_git_uninitialized: vault is not a git repository")]
    Uninitialized,
    #[error("invalid_revision: {0}")]
    InvalidRevision(String),
    #[error("commit_not_found: {0}")]
    CommitNotFound(String),
    #[error("skill_not_in_revision: {0}")]
    SkillNotInRevision(String),
    #[error("skill_worktree_dirty: {0}")]
    WorktreeDirty(String),
    #[error("vault_index_dirty: {0}")]
    IndexDirty(String),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SkillRollbackResponse {
    pub name: String,
    pub rev: String,
    pub short_rev: String,
    pub changed: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultGitOutcome {
    pub changed: bool,
    pub detail: String,
}

fn git_cmd(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_SSH_COMMAND", "/usr/bin/false")
        .env("LC_ALL", "C");
    for var in STRIPPED_PROXY_ENV_VARS {
        cmd.env_remove(var);
    }
    let dot_git = cwd.join(".git");
    if dot_git.is_dir() {
        cmd.arg("--git-dir")
            .arg(&dot_git)
            .arg("--work-tree")
            .arg(cwd);
    }
    cmd.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.attributesFile=/dev/null",
        "-c",
        "core.symlinks=false",
        "-c",
        "core.pager=cat",
        "-c",
        "submodule.recurse=false",
        "-c",
        "credential.helper=",
        "-c",
        "diff.external=",
        "-c",
        "gpg.program=/usr/bin/false",
        "-c",
        "gpg.openpgp.program=/usr/bin/false",
        "-c",
        "gpg.ssh.program=ssh-keygen",
        "-c",
        "http.proxy=",
        "-c",
        "http.sslCAInfo=",
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "transfer.fsckObjects=true",
        "-c",
        "fetch.fsckObjects=true",
    ]);
    cmd
}

pub(crate) fn run_git(cwd: &Path, args: &[&str]) -> Result<String, VaultGitError> {
    crate::sync::git_guard::validate_repo_config(cwd).map_err(|err| VaultGitError::GitFailed {
        code: -1,
        stderr: err.to_string(),
    })?;
    let output = git_cmd(cwd).args(args).output()?;
    if !output.status.success() {
        return Err(VaultGitError::GitFailed {
            code: output.status.code().unwrap_or(-1),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Initialize `~/.axrel/vault` as a local Git repository if not already initialized.
pub fn init_local(vault_dir: &Path) -> Result<VaultGitOutcome, VaultGitError> {
    if vault_dir.join(".git").exists() {
        return Ok(VaultGitOutcome {
            changed: false,
            detail: "vault git repository already initialized".to_owned(),
        });
    }
    std::fs::create_dir_all(vault_dir)?;
    run_git(vault_dir, &["init", "-b", "main"])?;
    Ok(VaultGitOutcome {
        changed: true,
        detail: "initialized local vault git repository".to_owned(),
    })
}

/// Clone an existing vault repository into `vault_dir` for new-machine migration.
///
/// The daemon creates the empty vault layout (`skills/`, `knowledge/`, ...) on
/// first open, so cloning directly into `vault_dir` would fail ("destination
/// path already exists"). Clone beside it and swap in only when the existing
/// directory is effectively empty.
pub fn init_from_remote(
    vault_dir: &Path,
    remote_url: &str,
) -> Result<VaultGitOutcome, VaultGitError> {
    axrel_domain::sync_layout::validate_remote_url(remote_url).map_err(|msg| {
        VaultGitError::GitFailed {
            code: 2,
            stderr: format!("invalid remote URL: {msg}"),
        }
    })?;
    let parent = vault_dir.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let base_name = vault_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("vault");
    let temp_dir = parent.join(format!("{base_name}.clone-tmp-{}", std::process::id()));
    if temp_dir.exists() {
        std::fs::remove_dir_all(&temp_dir)?;
    }
    let temp_str = temp_dir.to_string_lossy().into_owned();
    if let Err(err) = run_git(parent, &["clone", "--", remote_url, temp_str.as_str()]) {
        let _ = std::fs::remove_dir_all(&temp_dir);
        return Err(err);
    }
    if vault_dir.exists() {
        if !dir_is_effectively_empty(vault_dir)? {
            let _ = std::fs::remove_dir_all(&temp_dir);
            return Err(VaultGitError::GitFailed {
                code: 128,
                stderr: format!(
                    "destination path '{}' exists and is not empty",
                    vault_dir.display()
                ),
            });
        }
        std::fs::remove_dir_all(vault_dir)?;
    }
    std::fs::rename(&temp_dir, vault_dir)?;
    Ok(VaultGitOutcome {
        changed: true,
        detail: format!("cloned vault from {remote_url}"),
    })
}

/// True when `dir` holds nothing but (recursively) empty subdirectories.
fn dir_is_effectively_empty(dir: &Path) -> Result<bool, VaultGitError> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_dir() || !dir_is_effectively_empty(&path)? {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Stage local vault changes, commit if dirty, and push to `origin` if configured.
pub fn vault_push(vault_dir: &Path) -> Result<VaultGitOutcome, VaultGitError> {
    init_local(vault_dir)?;
    run_git(vault_dir, &["add", "-A"])?;
    let status = run_git(vault_dir, &["status", "--porcelain"])?;
    let mut committed = false;
    if !status.is_empty() {
        run_git(
            vault_dir,
            &[
                "-c",
                "user.name=Axrel",
                "-c",
                "user.email=axrel@local",
                "commit",
                "-m",
                "chore(vault): backup snapshot",
            ],
        )?;
        committed = true;
    }

    let remotes = run_git(vault_dir, &["remote"])?;
    if remotes.lines().any(|r| r.trim() == "origin") {
        run_git(vault_dir, &["push", "-u", "origin", "HEAD"])?;
        Ok(VaultGitOutcome {
            changed: committed,
            detail: "pushed vault snapshot to origin".to_owned(),
        })
    } else {
        Ok(VaultGitOutcome {
            changed: committed,
            detail: if committed {
                "committed local vault snapshot (no origin remote configured)".to_owned()
            } else {
                "vault clean (no origin remote configured)".to_owned()
            },
        })
    }
}

/// Fast-forward pull updates from `origin`.
pub fn vault_pull(vault_dir: &Path) -> Result<VaultGitOutcome, VaultGitError> {
    let out = run_git(vault_dir, &["pull", "--ff-only"])?;
    let changed = !out.contains("Already up to date");
    Ok(VaultGitOutcome {
        changed,
        detail: out,
    })
}

/// Read the configured `origin` remote URL (if initialized and present).
pub fn get_remote_url(vault_dir: &Path) -> Option<String> {
    if !vault_dir.join(".git").exists() {
        return None;
    }
    run_git(vault_dir, &["remote", "get-url", "origin"])
        .ok()
        .filter(|s| !s.is_empty())
}

/// Set or update the `origin` remote URL for the vault Git repository.
pub fn set_remote_url(vault_dir: &Path, url: &str) -> Result<VaultGitOutcome, VaultGitError> {
    init_local(vault_dir)?;
    let trimmed = url.trim();
    let remotes = run_git(vault_dir, &["remote"])?;
    let has_origin = remotes.lines().any(|r| r.trim() == "origin");
    if trimmed.is_empty() {
        if has_origin {
            run_git(vault_dir, &["remote", "remove", "origin"])?;
        }
        return Ok(VaultGitOutcome {
            changed: has_origin,
            detail: "cleared origin remote".to_owned(),
        });
    }
    axrel_domain::sync_layout::validate_remote_url(trimmed).map_err(|msg| {
        VaultGitError::GitFailed {
            code: 2,
            stderr: format!("invalid remote URL: {msg}"),
        }
    })?;
    if has_origin {
        run_git(vault_dir, &["remote", "set-url", "origin", "--", trimmed])?;
    } else {
        run_git(vault_dir, &["remote", "add", "origin", "--", trimmed])?;
    }
    Ok(VaultGitOutcome {
        changed: true,
        detail: format!("configured origin remote: {trimmed}"),
    })
}

pub use crate::skill_history::{SkillHistory, SkillHistoryEntry, skill_history, skill_rollback};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_local_and_push_commits_snapshot() {
        let dir = std::env::temp_dir().join(format!("axrel-git-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("README.md"), "vault\n").unwrap();

        let init = init_local(&dir).unwrap();
        assert!(init.changed);
        let push = vault_push(&dir).unwrap();
        assert!(push.changed);
        let push2 = vault_push(&dir).unwrap();
        assert!(!push2.changed);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
