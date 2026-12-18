//! Forward-only restore: write files from a past commit into the worktree, then sync.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use coffer_domain::sync_layout::validate_symlink_target;
use coffer_ipc::{SyncRestoreRequest, SyncRestoreResponse, SyncRunRequest};

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::git::{self, TreeEntry};
use crate::sync::safe_path::check_parent_components;
use crate::sync::{SyncError, round, round_settle::git_err, state, status};

fn safe_join(vault: &Path, rel: &str) -> Result<PathBuf, SyncError> {
    let mut out = vault.to_path_buf();
    let mut count = 0usize;
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(part) => {
                out.push(part);
                count += 1;
            }
            _ => {
                return Err(SyncError::new(
                    "sync_unsafe_path",
                    format!("Unsafe path: {rel}"),
                    "Choose a file from history",
                ));
            }
        }
    }
    if count == 0 {
        return Err(SyncError::new(
            "sync_unsafe_path",
            "Empty path",
            "Choose a file from history",
        ));
    }
    Ok(out)
}

fn write_entry(vault: &Path, rel: &str, entry: &TreeEntry) -> Result<(), SyncError> {
    let full = safe_join(vault, rel)?;
    let bytes = git::cat_blob(vault, &entry.sha).map_err(git_err)?;
    let symlink_target = if entry.mode == "120000" {
        let target = String::from_utf8(bytes.clone()).map_err(|_| {
            SyncError::new(
                "sync_unsafe_symlink",
                format!("Symlink target is not UTF-8: {rel}"),
                "Choose a file from history",
            )
        })?;
        validate_symlink_target(rel, &target).map_err(|detail| {
            SyncError::new(
                "sync_unsafe_symlink",
                format!("Unsafe symlink {rel}: {detail}"),
                "Choose a file from history",
            )
        })?;
        Some(target)
    } else {
        None
    };
    check_parent_components(vault, rel).map_err(|detail| {
        SyncError::new(
            "sync_unsafe_path",
            detail,
            "Remove unsafe parent symlinks in the vault and retry",
        )
    })?;
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|err| {
            SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
        })?;
    }
    if let Ok(meta) = fs::symlink_metadata(&full) {
        if meta.is_dir() {
            fs::remove_dir_all(&full).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        } else {
            fs::remove_file(&full).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        }
    }
    if let Some(target) = symlink_target {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, &full).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        }
        #[cfg(not(unix))]
        {
            fs::write(&full, target.as_bytes()).map_err(|err| {
                SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
            })?;
        }
    } else {
        fs::write(&full, bytes).map_err(|err| {
            SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = if entry.mode == "100755" { 0o755 } else { 0o644 };
            let _ = fs::set_permissions(&full, fs::Permissions::from_mode(perms));
        }
    }
    Ok(())
}

fn delete_entry(vault: &Path, rel: &str) -> Result<(), SyncError> {
    let full = safe_join(vault, rel)?;
    match fs::remove_file(&full) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(SyncError::new(
            "sync_io_failed",
            err.to_string(),
            "Check vault permissions",
        )),
    }
}

fn entries_map(
    vault: &Path,
    commit: Option<&str>,
) -> Result<BTreeMap<String, TreeEntry>, SyncError> {
    let Some(commit) = commit else {
        return Ok(BTreeMap::new());
    };
    Ok(git::ls_tree(vault, commit)
        .map_err(git_err)?
        .into_iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect())
}

fn resolve_commit(vault: &Path, raw: &str) -> Result<String, SyncError> {
    let trimmed = raw.trim();
    let valid = (7..=40).contains(&trimmed.len()) && trimmed.chars().all(|c| c.is_ascii_hexdigit());
    if !valid {
        return Err(SyncError::new(
            "invalid_commit",
            "Commit id must be 7-40 hex characters",
            "Pick a commit from Sync history",
        ));
    }
    git::rev_parse(vault, &format!("{trimmed}^0")).ok_or_else(|| {
        SyncError::new(
            "commit_not_found",
            format!("Commit {trimmed} was not found"),
            "Refresh Sync history",
        )
    })
}

struct RestorePlan {
    writes: Vec<(String, TreeEntry)>,
    deletes: Vec<String>,
    added: usize,
    modified: usize,
    deleted: usize,
}

fn protected_metadata_path(path: &str) -> bool {
    path == ".coffer/vault.toml"
        || path.starts_with(".coffer/machines/")
        || path.starts_with(".coffer/conflicts/")
}

fn build_plan(
    vault: &Path,
    sha: &str,
    from_entries: &BTreeMap<String, TreeEntry>,
    paths: &[String],
) -> Result<RestorePlan, SyncError> {
    let mut target: BTreeMap<String, TreeEntry> = BTreeMap::new();
    let mut relevant: BTreeSet<String> = BTreeSet::new();
    if paths.is_empty() {
        target = entries_map(vault, Some(sha))?
            .into_iter()
            .filter(|(path, _)| !protected_metadata_path(path))
            .collect();
        relevant.extend(
            from_entries
                .keys()
                .filter(|path| !protected_metadata_path(path))
                .cloned(),
        );
        relevant.extend(target.keys().cloned());
    } else {
        for raw in paths {
            let clean = raw.trim().trim_start_matches('/').to_owned();
            if clean.is_empty() {
                return Err(SyncError::new(
                    "invalid_path",
                    "Restore path must not be empty",
                    "Choose a file from history",
                ));
            }
            let _ = safe_join(vault, &clean)?;
            if let Some(entry) = git::ls_tree_path(vault, sha, &clean).map_err(git_err)? {
                target.insert(clean.clone(), entry);
            }
            relevant.insert(clean);
        }
    }
    let mut plan = RestorePlan {
        writes: Vec::new(),
        deletes: Vec::new(),
        added: 0,
        modified: 0,
        deleted: 0,
    };
    for path in relevant {
        let old = from_entries.get(&path);
        let new = target.get(&path);
        if old == new {
            continue;
        }
        match (old, new) {
            (None, Some(entry)) => {
                plan.added += 1;
                plan.writes.push((path, entry.clone()));
            }
            (Some(_), Some(entry)) => {
                plan.modified += 1;
                plan.writes.push((path, entry.clone()));
            }
            (Some(_), None) => {
                plan.deleted += 1;
                plan.deletes.push(path);
            }
            (None, None) => {}
        }
    }
    Ok(plan)
}

pub fn restore(
    paths: &CofferPaths,
    secrets: &SecretStore,
    local_key_fingerprint: &str,
    req: &SyncRestoreRequest,
    actor: &str,
) -> Result<SyncRestoreResponse, SyncError> {
    let vault = paths.vault_dir();
    let sha = resolve_commit(&vault, &req.sha)?;
    let head = git::head_commit(&vault);
    let from_entries = entries_map(&vault, head.as_deref())?;
    let plan = build_plan(&vault, &sha, &from_entries, &req.paths)?;
    let mut preview: Vec<String> = plan
        .writes
        .iter()
        .map(|(path, _)| path.clone())
        .chain(plan.deletes.iter().cloned())
        .collect();
    preview.sort();
    preview.truncate(200);
    if req.dry_run {
        return Ok(SyncRestoreResponse {
            dry_run: true,
            sha,
            modified: plan.modified,
            added: plan.added,
            deleted: plan.deleted,
            paths: preview,
            round: None,
            status: None,
        });
    }
    let status = git::run_allow_fail(&vault, &["status", "--porcelain"]).map_err(git_err)?;
    if !status.success {
        return Err(SyncError::new(
            "sync_git_failed",
            status.stderr,
            "Inspect ~/.coffer/vault with Git and retry restore",
        ));
    }
    if !status.stdout.trim().is_empty() {
        return Err(SyncError::new(
            "worktree_dirty",
            "Uncommitted local changes must be committed or discarded before restoring history",
            "Run Sync now or discard local edits, then retry restore",
        ));
    }
    for (path, entry) in &plan.writes {
        write_entry(&vault, path, entry)?;
    }
    for path in &plan.deletes {
        delete_entry(&vault, path)?;
    }
    let mut local_state = state::load_state(paths);
    if !plan.deletes.is_empty() {
        for path in &plan.deletes {
            if !local_state.deletion_allow_outbound.contains(path) {
                local_state.deletion_allow_outbound.push(path.clone());
            }
        }
        let _ = state::save_state(paths, &local_state);
    }
    let configured = local_state
        .remote
        .as_deref()
        .is_some_and(|r| !r.trim().is_empty());
    if configured {
        let round_req = SyncRunRequest {
            dry_run: false,
            actor: Some(actor.to_owned()),
            trigger: Some("restore".to_owned()),
        };
        let result = round::run_round(paths, secrets, local_key_fingerprint, &round_req)?;
        Ok(SyncRestoreResponse {
            dry_run: false,
            sha,
            modified: plan.modified,
            added: plan.added,
            deleted: plan.deleted,
            paths: preview,
            round: Some(result.round),
            status: Some(result.status),
        })
    } else {
        let current = status::compute_status(paths, local_key_fingerprint)?;
        Ok(SyncRestoreResponse {
            dry_run: false,
            sha,
            modified: plan.modified,
            added: plan.added,
            deleted: plan.deleted,
            paths: preview,
            round: None,
            status: Some(current),
        })
    }
}
