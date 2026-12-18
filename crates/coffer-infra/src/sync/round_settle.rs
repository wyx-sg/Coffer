//! Round preflight, staging settle, plaintext holds, deletion breaker and local commit.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use coffer_domain::sync_breaker::{FileBlob, evaluate_deletions, trip_paths};
use coffer_domain::sync_layout::validate_remote_url;
use coffer_ipc::SyncHoldView;

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::SyncError;
use crate::sync::git::{self, GitError, TreeEntry};
use crate::sync::records;
use crate::sync::scan;
use crate::sync::state::{
    MachineFile, SyncLocalState, VaultMeta, VaultSyncConfig, ensure_managed_gitignore,
    ensure_self_machine, ensure_vault_meta, read_sync_config,
};

pub struct Preflight {
    pub meta: VaultMeta,
    pub config: VaultSyncConfig,
    pub machine: MachineFile,
    pub key_state: String,
    pub branch: String,
    pub remote: String,
}

pub fn git_err(err: GitError) -> SyncError {
    SyncError::new(
        "sync_git_failed",
        err.message(),
        "Check git is installed (2.40+) and ~/.coffer/vault is a valid Git repository",
    )
}

fn cloud_folder(vault: &Path) -> bool {
    let Ok(canonical) = vault.canonicalize() else {
        return false;
    };
    let text = canonical.to_string_lossy().to_ascii_lowercase();
    text.contains("/library/mobile documents/")
        || text.contains("/dropbox/")
        || text.contains("/onedrive")
        || text.contains("/google drive/")
}

fn ensure_origin(vault: &Path, remote: &str) -> Result<(), SyncError> {
    let current = git::run_allow_fail(vault, &["remote", "get-url", "origin"]).map_err(git_err)?;
    if current.success && current.stdout.trim() == remote {
        return Ok(());
    }
    let result = if current.success {
        git::run_allow_fail(vault, &["remote", "set-url", "origin", remote])
    } else {
        git::run_allow_fail(vault, &["remote", "add", "origin", remote])
    }
    .map_err(git_err)?;
    if result.success {
        Ok(())
    } else {
        Err(SyncError::new(
            "sync_remote_config_failed",
            result.stderr,
            "Check the vault git remote configuration",
        ))
    }
}

pub fn preflight(
    paths: &CofferPaths,
    state: &mut SyncLocalState,
    local_key_fingerprint: &str,
) -> Result<Preflight, SyncError> {
    let remote = state.remote.clone().unwrap_or_default();
    validate_remote_url(&remote).map_err(|msg| {
        SyncError::new(
            "invalid_remote_url",
            msg,
            "Set an SSH or HTTPS remote without embedded credentials",
        )
    })?;
    if !git::version_ok() {
        return Err(SyncError::new(
            "sync_git_missing",
            "Sync needs Git 2.40+",
            "Install or upgrade Git, then retry",
        ));
    }
    let vault = paths.vault_dir();
    if cloud_folder(&vault) {
        return Err(SyncError::new(
            "vault_in_cloud_folder",
            "Your vault is inside iCloud Drive or another cloud-synced folder. Two sync tools on one folder corrupt each other.",
            "Move ~/.coffer/vault outside cloud-synced folders",
        ));
    }
    if !git::is_repo(&vault) {
        git::init_repo(&vault).map_err(git_err)?;
    }
    let config = read_sync_config(&vault);
    ensure_managed_gitignore(&vault, &config.exclude).map_err(|err| {
        SyncError::new(
            "sync_gitignore_failed",
            err,
            "Check permissions on ~/.coffer/vault/.gitignore",
        )
    })?;
    let (meta, _) = ensure_vault_meta(&vault, local_key_fingerprint).map_err(|err| {
        SyncError::new(
            "sync_vault_meta_failed",
            err,
            "Check permissions on ~/.coffer/vault/.coffer",
        )
    })?;
    let machine = ensure_self_machine(paths, state, local_key_fingerprint).map_err(|err| {
        SyncError::new(
            "sync_machine_failed",
            err,
            "Check permissions on ~/.coffer/vault/.coffer/machines",
        )
    })?;
    crate::sync::identity::prepare_signing(paths, &vault, &machine.machine_id)?;
    let key_state = if local_key_fingerprint == meta.key_fingerprint {
        "same"
    } else {
        "differs"
    }
    .to_owned();
    if state.branch.trim().is_empty() {
        state.branch = "main".to_owned();
    }
    let branch = state.branch.clone();
    ensure_origin(&vault, &remote)?;
    Ok(Preflight {
        meta,
        config,
        machine,
        key_state,
        branch,
        remote,
    })
}

pub struct SettleOutcome {
    pub local_commit: String,
    pub files_out: usize,
    pub holds_created: usize,
}

fn file_blobs(entries: &BTreeMap<String, TreeEntry>) -> Vec<FileBlob> {
    entries
        .values()
        .map(|entry| FileBlob {
            path: entry.path.clone(),
            blob: entry.sha.clone(),
        })
        .collect()
}

fn upsert_round_hold(
    paths: &CofferPaths,
    hold: SyncHoldView,
    hold_ids: &mut Vec<String>,
    created: &mut usize,
) -> Result<(), SyncError> {
    let existed = records::read_hold(
        paths,
        &records::stable_hold_id(&hold.kind, &hold.paths, hold.line, hold.blob.as_deref()),
    )
    .is_some();
    let saved = records::upsert_hold(paths, hold).map_err(|err| {
        SyncError::new(
            "sync_hold_failed",
            err,
            "Check ~/.coffer/local/sync permissions",
        )
    })?;
    if !existed {
        *created += 1;
    }
    hold_ids.push(saved.id);
    Ok(())
}

fn unstage_secret_changes(
    vault: &Path,
    base: &BTreeMap<String, TreeEntry>,
    staged: &BTreeMap<String, TreeEntry>,
) -> Result<(), SyncError> {
    let mut paths = Vec::new();
    for (path, entry) in staged {
        if !path.starts_with("secrets/") {
            continue;
        }
        let unchanged = base
            .get(path)
            .map(|old| old.sha == entry.sha)
            .unwrap_or(false);
        if !unchanged {
            paths.push(path.clone());
        }
    }
    git::unstage_paths(vault, &paths).map_err(git_err)
}

/// Stage changes, enforce plaintext and deletion protections, then commit L.
pub fn settle_and_commit(
    paths: &CofferPaths,
    secrets: &SecretStore,
    state: &mut SyncLocalState,
    pre: &Preflight,
    round_id: &str,
    actor: &str,
) -> Result<SettleOutcome, SyncError> {
    let vault = paths.vault_dir();
    let local_before = git::head_commit(&vault);
    let base_entries: BTreeMap<String, TreeEntry> = match &local_before {
        Some(head) => git::ls_tree(&vault, head)
            .map_err(git_err)?
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect(),
        None => BTreeMap::new(),
    };
    let large = scan::list_large_files(
        &vault,
        pre.config.max_file_size_bytes(),
        &pre.config.allow_large,
    )
    .map_err(|err| SyncError::new("sync_scan_failed", err, "Check vault file permissions"))?;
    let large_paths: Vec<String> = large.into_iter().map(|item| item.path).collect();
    git::add_all_excluding(&vault, &large_paths).map_err(git_err)?;
    let mut staged = git::staged_entries(&vault).map_err(git_err)?;
    if pre.key_state == "differs" {
        unstage_secret_changes(&vault, &base_entries, &staged)?;
        staged = git::staged_entries(&vault).map_err(git_err)?;
    }
    let mut holds_created = 0usize;
    let scan_outcome = scan::scan_staged(
        &vault,
        secrets,
        &state.plaintext_allow_hashes,
        &staged,
        &base_entries,
    )
    .map_err(|err| SyncError::new("sync_scan_failed", err, "Check vault file permissions"))?;
    let mut plaintext_ids = Vec::new();
    let mut unstage = Vec::new();
    for finding in &scan_outcome.findings {
        unstage.push(finding.path.clone());
        upsert_round_hold(
            paths,
            SyncHoldView {
                id: String::new(),
                kind: "plaintext".to_owned(),
                paths: vec![finding.path.clone()],
                message: format!(
                    "{} holds a plaintext secret (line {})",
                    finding.path, finding.line
                ),
                detail: format!("Detected pattern: {}", finding.kind),
                created_at: 0,
                line: Some(finding.line),
                blob: Some(finding.blob_hash.clone()),
                area: None,
                count: 1,
            },
            &mut plaintext_ids,
            &mut holds_created,
        )?;
    }
    git::unstage_paths(&vault, &unstage).map_err(git_err)?;
    records::prune_holds(paths, &["plaintext"], &plaintext_ids).map_err(|err| {
        SyncError::new(
            "sync_hold_failed",
            err,
            "Check ~/.coffer/local/sync permissions",
        )
    })?;
    let staged = git::staged_entries(&vault).map_err(git_err)?;
    let mut allowed_out: BTreeSet<String> = state
        .deletion_allow_outbound
        .iter()
        .filter(|path| base_entries.contains_key(*path) && !staged.contains_key(*path))
        .cloned()
        .collect();
    let trips = evaluate_deletions(
        &file_blobs(&base_entries),
        &file_blobs(&staged),
        &allowed_out,
    );
    let mut delete_hold_ids = Vec::new();
    let mut unstage_deletes = Vec::new();
    for trip in &trips {
        unstage_deletes.extend(trip.lost_paths.iter().cloned());
        upsert_round_hold(
            paths,
            SyncHoldView {
                id: String::new(),
                kind: "outbound_deletion".to_owned(),
                paths: trip.lost_paths.clone(),
                message: format!(
                    "This Mac deleted {} file(s) in {}",
                    trip.lost_count, trip.area
                ),
                detail: format!(
                    "Deletion breaker threshold reached ({} of {} files); deletions are held while other changes sync",
                    trip.lost_count, trip.original_count
                ),
                created_at: 0,
                line: None,
                blob: None,
                area: Some(trip.area.clone()),
                count: trip.lost_count,
            },
            &mut delete_hold_ids,
            &mut holds_created,
        )?;
    }
    let _ = trip_paths(&trips);
    git::unstage_paths(&vault, &unstage_deletes).map_err(git_err)?;
    records::prune_holds(paths, &["outbound_deletion"], &delete_hold_ids).map_err(|err| {
        SyncError::new(
            "sync_hold_failed",
            err,
            "Check ~/.coffer/local/sync permissions",
        )
    })?;
    allowed_out.clear();
    let _ = allowed_out;
    let message = format!(
        "chore(sync): local changes\n\nCoffer-Machine: {}\nCoffer-Round: {round_id}\nCoffer-Actor: {actor}",
        pre.machine.machine_id
    );
    let local_commit = match git::commit_staged(&vault, &message).map_err(git_err)? {
        Some(commit) => commit,
        None => git::head_commit(&vault).ok_or_else(|| {
            SyncError::new(
                "sync_commit_failed",
                "Could not create the local sync commit",
                "Check ~/.coffer/vault git permissions",
            )
        })?,
    };
    let files_out = match &local_before {
        Some(before) if before != &local_commit => {
            git::diff_names_between(&vault, before, &local_commit)
                .map_err(git_err)?
                .into_iter()
                .filter(|path| !path.starts_with(".coffer/machines/"))
                .count()
        }
        Some(_) => 0,
        None => git::ls_tree(&vault, &local_commit)
            .map_err(git_err)?
            .into_iter()
            .filter(|entry| !entry.path.starts_with(".coffer/"))
            .count(),
    };
    Ok(SettleOutcome {
        local_commit,
        files_out,
        holds_created,
    })
}
