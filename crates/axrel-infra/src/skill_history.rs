//! Per-skill vault Git history and safe path-scoped rollback.

use std::fs;
use std::path::Path;

use axrel_domain::skill_frontmatter::is_valid_slug;
use thiserror::Error;

use crate::skill_archive::TempDirGuard;
use crate::vault_git::{VaultGitError, run_git};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SkillHistoryEntry {
    pub commit: String,
    pub short_commit: String,
    pub date: String,
    pub author: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SkillHistory {
    pub dirty: bool,
    pub entries: Vec<SkillHistoryEntry>,
}

#[derive(Debug, Error)]
pub enum RollbackError {
    #[error(transparent)]
    Git(#[from] VaultGitError),
    #[error("rollback_failed: {0}")]
    Failed(String),
}

fn ensure_repo(vault_dir: &Path) -> Result<(), VaultGitError> {
    if vault_dir.join(".git").exists() {
        Ok(())
    } else {
        Err(VaultGitError::Uninitialized)
    }
}

fn validate_rev(rev: &str) -> Result<String, VaultGitError> {
    let trimmed = rev.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed
            .chars()
            .any(|c| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '~' | '^' | '/')))
    {
        return Err(VaultGitError::InvalidRevision(rev.to_owned()));
    }
    Ok(trimmed.to_owned())
}

/// Show commit history for one skill directory plus dirty working-tree flag.
pub fn skill_history(
    vault_dir: &Path,
    name: &str,
    limit: usize,
) -> Result<SkillHistory, VaultGitError> {
    if !is_valid_slug(name) {
        return Err(VaultGitError::InvalidRevision(name.to_owned()));
    }
    ensure_repo(vault_dir)?;
    let spec = format!("skills/{name}");
    let max = limit.clamp(1, 200).to_string();
    let out = run_git(
        vault_dir,
        &[
            "log",
            "-n",
            &max,
            "--format=%H%x1f%h%x1f%aI%x1f%an%x1f%s",
            "--",
            &spec,
        ],
    )?;
    let mut entries = Vec::new();
    for line in out.lines() {
        let parts: Vec<&str> = line.split('\u{1f}').collect();
        let commit = parts.first().copied().unwrap_or("").to_owned();
        if commit.is_empty() {
            continue;
        }
        entries.push(SkillHistoryEntry {
            commit,
            short_commit: parts.get(1).copied().unwrap_or("").to_owned(),
            date: parts.get(2).copied().unwrap_or("").to_owned(),
            author: parts.get(3).copied().unwrap_or("").to_owned(),
            subject: parts.get(4).copied().unwrap_or("").to_owned(),
        });
    }
    let dirty = !run_git(vault_dir, &["status", "--porcelain", "--", &spec])?.is_empty();
    Ok(SkillHistory { dirty, entries })
}

fn copy_dir(source: &Path, target: &Path) -> Result<(), RollbackError> {
    fs::create_dir_all(target).map_err(|e| RollbackError::Failed(e.to_string()))?;
    let entries = fs::read_dir(source).map_err(|e| RollbackError::Failed(e.to_string()))?;
    for entry in entries {
        let entry = entry.map_err(|e| RollbackError::Failed(e.to_string()))?;
        let path = entry.path();
        let dest = target.join(entry.file_name());
        let meta = fs::symlink_metadata(&path).map_err(|e| RollbackError::Failed(e.to_string()))?;
        if meta.is_dir() {
            copy_dir(&path, &dest)?;
        } else if meta.file_type().is_symlink() {
            let link = fs::read_link(&path).map_err(|e| RollbackError::Failed(e.to_string()))?;
            #[cfg(unix)]
            std::os::unix::fs::symlink(link, dest)
                .map_err(|e| RollbackError::Failed(e.to_string()))?;
        } else {
            fs::copy(&path, dest).map_err(|e| RollbackError::Failed(e.to_string()))?;
        }
    }
    Ok(())
}

fn sync_signing_machine(vault_dir: &Path) -> Result<Option<String>, RollbackError> {
    let Some(home) = vault_dir.parent() else {
        return Ok(None);
    };
    let paths = crate::paths::AxrelPaths::new(home.to_path_buf());
    let local = crate::sync::state::load_state(&paths);
    let identity_exists = paths.sync_dir().join("device_signing_key").is_file();
    let configured =
        !local.machine_id.trim().is_empty() && (local.remote.is_some() || identity_exists);
    if !configured {
        return Ok(None);
    }
    let identity = crate::sync::identity::ensure_signing_identity(&paths)
        .map_err(|err| RollbackError::Failed(err.message))?;
    crate::sync::identity::configure_git_signing_key_path(vault_dir, &identity.signing_key_path)
        .map_err(|err| RollbackError::Failed(err.message))?;
    Ok(Some(local.machine_id))
}

/// Roll back only `skills/<name>` to `<rev>`, commit a new forward revision and
/// protect dirty worktrees / unrelated staged changes.
pub fn skill_rollback(
    vault_dir: &Path,
    name: &str,
    rev: &str,
    force: bool,
) -> Result<crate::vault_git::SkillRollbackResponse, RollbackError> {
    if !is_valid_slug(name) {
        return Err(RollbackError::Git(VaultGitError::InvalidRevision(
            name.to_owned(),
        )));
    }
    ensure_repo(vault_dir)?;
    let rev = validate_rev(rev)?;
    let spec = format!("skills/{name}");
    let commit = run_git(
        vault_dir,
        &["rev-parse", "--verify", &format!("{rev}^{{commit}}")],
    )
    .map_err(|_| VaultGitError::CommitNotFound(rev.clone()))?;
    let tree =
        run_git(vault_dir, &["ls-tree", "-d", &commit, "--", &spec]).map_err(RollbackError::Git)?;
    if tree.trim().is_empty() {
        return Err(RollbackError::Git(VaultGitError::SkillNotInRevision(
            format!("{spec} not present at {rev}"),
        )));
    }
    let dirty = run_git(vault_dir, &["status", "--porcelain", "--", &spec])?;
    if !dirty.trim().is_empty() && !force {
        return Err(RollbackError::Git(VaultGitError::WorktreeDirty(format!(
            "uncommitted changes in {spec}: {}",
            dirty.trim()
        ))));
    }
    let staged = run_git(vault_dir, &["diff", "--cached", "--name-only"])?;
    let prefix = format!("{spec}/");
    let foreign: Vec<&str> = staged
        .lines()
        .filter(|line| !line.trim().is_empty() && !line.starts_with(&prefix))
        .collect();
    if !foreign.is_empty() {
        return Err(RollbackError::Git(VaultGitError::IndexDirty(format!(
            "unrelated staged paths: {}",
            foreign.join(", ")
        ))));
    }
    let backup =
        TempDirGuard::create("skill-rollback").map_err(|e| RollbackError::Failed(e.to_string()))?;
    let working = vault_dir.join(&spec);
    let backup_dir = backup.path().join(name);
    let had_working = working.exists();
    if had_working {
        copy_dir(&working, &backup_dir)?;
    }
    let restore = || {
        if working.exists() {
            let _ = fs::remove_dir_all(&working);
        }
        if had_working {
            let _ = copy_dir(&backup_dir, &working);
        }
    };
    if had_working && let Err(err) = fs::remove_dir_all(&working) {
        return Err(RollbackError::Failed(err.to_string()));
    }
    if let Err(err) = run_git(vault_dir, &["checkout", &commit, "--", &spec]) {
        restore();
        return Err(RollbackError::Git(err));
    }
    if let Err(err) = run_git(vault_dir, &["add", "-A", "--", &spec]) {
        restore();
        return Err(RollbackError::Git(err));
    }
    // Detect no-op rollback.
    let no_diff = run_git(vault_dir, &["diff", "--cached", "--quiet", "--", &spec]).is_ok();
    let short_rev: String = commit.chars().take(7).collect();
    if no_diff {
        return Ok(crate::vault_git::SkillRollbackResponse {
            name: name.to_owned(),
            rev: commit,
            short_rev,
            changed: false,
            message: "already at target revision".to_owned(),
        });
    }
    let message = format!("revert(skill): rollback {name} to {short_rev}");
    let sync_machine = sync_signing_machine(vault_dir)?;
    let commit_result = if let Some(machine_id) = sync_machine {
        let signed_message = format!("{message}\n\nAxrel-Machine: {machine_id}");
        run_git(
            vault_dir,
            &[
                "-c",
                "user.name=Axrel",
                "-c",
                "user.email=axrel@local",
                "commit",
                "-S",
                "--no-verify",
                "-m",
                &signed_message,
                "--",
                &spec,
            ],
        )
    } else {
        run_git(
            vault_dir,
            &[
                "-c",
                "user.name=Axrel",
                "-c",
                "user.email=axrel@local",
                "commit",
                "--no-verify",
                "-m",
                &message,
                "--",
                &spec,
            ],
        )
    };
    if let Err(err) = commit_result {
        restore();
        return Err(RollbackError::Git(err));
    }
    Ok(crate::vault_git::SkillRollbackResponse {
        name: name.to_owned(),
        rev: commit,
        short_rev,
        changed: true,
        message,
    })
}
