//! Remote fetch, rollback/format guards, merge, push retry classification.

use std::path::Path;

use coffer_domain::sync_breaker::{FileBlob, evaluate_deletions, trip_paths};
use coffer_domain::sync_layout::SUPPORTED_VAULT_FORMAT;
use coffer_domain::sync_plaintext::sanitize_git_text;
use coffer_ipc::SyncHoldView;

use crate::paths::CofferPaths;
use crate::sync::{SyncError, git, records, round_apply, round_merge, round_settle, state};

pub(crate) fn classify_failure(text: &str) -> SyncError {
    let clean = sanitize_git_text(text.trim());
    let lower = text.to_ascii_lowercase();
    let auth = [
        "authentication failed",
        "permission denied",
        "could not read username",
        "could not read password",
        "repository not found",
        "access denied",
        "403",
        "401",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    if auth {
        SyncError::new(
            "sync_auth_failed",
            format!("Git authentication failed: {clean}"),
            "Check your SSH key or git credential helper; Coffer does not store remote tokens",
        )
    } else if lower.contains("could not resolve host")
        || lower.contains("network is unreachable")
        || lower.contains("connection timed out")
        || lower.contains("could not read from remote repository")
    {
        SyncError::new(
            "sync_offline",
            format!("Remote is unreachable: {clean}"),
            "Changes stay saved locally and sync when you are back online",
        )
    } else {
        SyncError::new(
            "sync_git_failed",
            format!("Git failed: {clean}"),
            "Inspect the remote URL and retry",
        )
    }
}

pub fn is_non_fast_forward(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("remote contains work")
        || lower.contains("stale info")
        || (lower.contains("failed to push") && lower.contains("rejected"))
}

pub fn fetch_remote(
    paths: &CofferPaths,
    state: &mut state::SyncLocalState,
    pre: &round_settle::Preflight,
    local_commit: &str,
) -> Result<Option<String>, SyncError> {
    let vault = paths.vault_dir();
    match git::run_fetch(&vault, "origin", &pre.branch).map_err(round_settle::git_err)? {
        git::GitFetchOutcome::BranchMissing => {
            if state.last_seen_remote_tip.is_some() {
                return Err(SyncError::new(
                    "remote_rewritten",
                    "The remote branch was deleted or rewritten. Coffer stopped syncing so nothing is lost.",
                    "Inspect the remote or recreate the branch from this Mac after verifying",
                ));
            }
            return Ok(None);
        }
        git::GitFetchOutcome::Fetched => {}
    }
    let Some(remote_tip) = git::rev_parse(&vault, "FETCH_HEAD") else {
        return Err(SyncError::new(
            "sync_fetch_failed",
            "Could not resolve fetched remote commit",
            "Retry sync",
        ));
    };
    if let Some(last) = state.last_seen_remote_tip.as_deref() {
        if last != remote_tip
            && !git::is_ancestor(&vault, last, &remote_tip).map_err(round_settle::git_err)?
        {
            return Err(SyncError::new(
                "remote_rewritten",
                "The remote's history was rewritten. Coffer stopped syncing so nothing is lost.",
                "Inspect the remote or use `Keep syncing from this Mac` (L3) after verifying",
            ));
        }
    }
    crate::sync::verify::verify_remote_commits(
        paths,
        state.last_seen_remote_tip.as_deref(),
        &remote_tip,
    )?;
    match git::ls_tree_path(&vault, &remote_tip, ".coffer/vault.toml")
        .map_err(round_settle::git_err)?
    {
        Some(entry) => {
            let bytes = git::cat_blob(&vault, &entry.sha).map_err(round_settle::git_err)?;
            let meta: state::VaultMeta =
                toml::from_str(&String::from_utf8_lossy(&bytes)).map_err(|_| {
                    SyncError::new(
                        "remote_vault_meta_invalid",
                        "Remote .coffer/vault.toml is malformed",
                        "Inspect the remote vault repository",
                    )
                })?;
            if meta.format > SUPPORTED_VAULT_FORMAT {
                return Err(SyncError::new(
                    "remote_too_new",
                    "Another Mac uses a newer Coffer. Update Coffer to keep syncing.",
                    "Update Coffer on this Mac, then retry sync",
                ));
            }
            if meta.vault_id != pre.meta.vault_id {
                return Err(SyncError::new(
                    "vault_id_mismatch",
                    "The remote belongs to a different Coffer vault",
                    "Point origin at the vault repository created for this vault",
                ));
            }
        }
        None if state.last_seen_remote_tip.is_some() => {
            return Err(SyncError::new(
                "remote_vault_meta_missing",
                "Remote .coffer/vault.toml is missing from a previously synced vault",
                "Inspect the remote vault repository before syncing again",
            ));
        }
        None => {}
    }
    state.behind = git::rev_list_count(&vault, &format!("{local_commit}..{remote_tip}"));
    Ok(Some(remote_tip))
}

pub fn l_entries(vault: &Path, commit: &str) -> Result<Vec<FileBlob>, SyncError> {
    let entries = git::ls_tree(vault, commit).map_err(round_settle::git_err)?;
    Ok(entries
        .into_iter()
        .map(|entry| FileBlob {
            path: entry.path,
            blob: entry.sha,
        })
        .collect())
}

pub fn check_inbound_deletions(
    paths: &CofferPaths,
    state: &mut state::SyncLocalState,
    local_commit: &str,
    result_commit: &str,
    apply_needed: bool,
    round_id: &str,
) -> Result<Option<(usize, String)>, SyncError> {
    if !apply_needed || result_commit == local_commit {
        return Ok(None);
    }
    let vault = paths.vault_dir();
    let base_files = l_entries(&vault, local_commit)?;
    let target_files = l_entries(&vault, result_commit)?;
    let base_paths: std::collections::BTreeSet<String> =
        base_files.iter().map(|f| f.path.clone()).collect();
    state
        .deletion_allow_inbound
        .retain(|path| base_paths.contains(path));
    let allowed_in: std::collections::BTreeSet<String> =
        state.deletion_allow_inbound.iter().cloned().collect();
    let trips = evaluate_deletions(&base_files, &target_files, &allowed_in);
    if trips.is_empty() {
        return Ok(None);
    }
    let mut hold_ids = Vec::new();
    let mut created = 0usize;
    let mut areas = Vec::new();
    for trip in &trips {
        areas.push(format!("{} in {}", trip.lost_count, trip.area));
        let existed = records::read_hold(
            paths,
            &records::stable_hold_id("inbound_deletion", &trip.lost_paths, None, None),
        )
        .is_some();
        let saved = records::upsert_hold(
            paths,
            SyncHoldView {
                id: String::new(),
                kind: "inbound_deletion".to_owned(),
                paths: trip.lost_paths.clone(),
                message: format!(
                    "Incoming sync deletes {} file(s) in {}",
                    trip.lost_count, trip.area
                ),
                detail: "The whole round is held until you confirm the remote deletions".to_owned(),
                created_at: 0,
                line: None,
                blob: None,
                area: Some(trip.area.clone()),
                count: trip.lost_count,
            },
        )
        .map_err(|err| SyncError::new("sync_hold_failed", err, "Check local/sync permissions"))?;
        if !existed {
            created += 1;
        }
        hold_ids.push(saved.id);
    }
    records::prune_holds(paths, &["inbound_deletion"], &hold_ids)
        .map_err(|err| SyncError::new("sync_hold_failed", err, "Check local/sync permissions"))?;
    let _ = (trip_paths(&trips), round_id);
    Ok(Some((
        created,
        format!("Held incoming deletions: {}", areas.join(", ")),
    )))
}

pub struct PushedRound {
    pub result_commit: String,
    pub pushed: bool,
    pub apply_needed: bool,
    pub conflicts_new: usize,
    pub apply_deferred: bool,
    pub apply_deferred_detail: Option<String>,
}

pub fn merge_and_push_attempt(
    paths: &CofferPaths,
    state: &mut state::SyncLocalState,
    pre: &round_settle::Preflight,
    local_commit: &str,
    round_id: &str,
    actor: &str,
) -> Result<AttemptResult, SyncError> {
    let vault = paths.vault_dir();
    let remote_tip = fetch_remote(paths, state, pre, local_commit)?;
    let outcome = match remote_tip.as_deref() {
        None => round_merge::MergeOutcome {
            result_commit: local_commit.to_owned(),
            need_push: true,
            apply_needed: false,
            conflicts: Vec::new(),
        },
        Some(remote) => round_merge::merge_with_remote(
            &vault,
            local_commit,
            remote,
            round_id,
            &pre.machine.machine_id,
            actor,
        )?,
    };
    let outcome =
        apply_keep_local_overrides(&vault, pre, state, local_commit, round_id, actor, outcome)?;
    if let Some((created, detail)) = check_inbound_deletions(
        paths,
        state,
        local_commit,
        &outcome.result_commit,
        outcome.apply_needed,
        round_id,
    )? {
        return Ok(AttemptResult::Held { created, detail });
    }
    let mut pushed = false;
    if outcome.need_push {
        let push = git::run_push(&vault, &outcome.result_commit, &pre.branch)
            .map_err(round_settle::git_err)?;
        if !push.success {
            let combined = format!("{}\n{}", push.stderr, push.stdout);
            if is_non_fast_forward(&combined) {
                return Ok(AttemptResult::Retry);
            }
            return Err(classify_failure(&combined));
        }
        pushed = true;
    }
    let mut apply_deferred = false;
    let mut apply_deferred_detail = None;
    if outcome.apply_needed && outcome.result_commit != local_commit {
        let apply =
            round_apply::apply_to_worktree(paths, round_id, local_commit, &outcome.result_commit)?;
        if apply.deferred {
            apply_deferred = true;
            apply_deferred_detail = apply.detail;
        }
    }
    Ok(AttemptResult::Pushed(PushedRound {
        result_commit: outcome.result_commit,
        pushed,
        apply_needed: outcome.apply_needed,
        conflicts_new: outcome.conflicts.len(),
        apply_deferred,
        apply_deferred_detail,
    }))
}

fn apply_keep_local_overrides(
    vault: &Path,
    pre: &round_settle::Preflight,
    state: &state::SyncLocalState,
    local_commit: &str,
    round_id: &str,
    actor: &str,
    mut outcome: round_merge::MergeOutcome,
) -> Result<round_merge::MergeOutcome, SyncError> {
    if state.keep_local_inbound.is_empty() || !outcome.apply_needed {
        return Ok(outcome);
    }
    let local_entries: std::collections::BTreeMap<String, git::TreeEntry> =
        git::ls_tree(vault, local_commit)
            .map_err(round_settle::git_err)?
            .into_iter()
            .map(|entry| (entry.path.clone(), entry))
            .collect();
    let result_entries: std::collections::BTreeSet<String> =
        git::ls_tree(vault, &outcome.result_commit)
            .map_err(round_settle::git_err)?
            .into_iter()
            .map(|entry| entry.path)
            .collect();
    let mut overrides: std::collections::BTreeMap<String, Option<git::TreeEntry>> =
        std::collections::BTreeMap::new();
    for path in &state.keep_local_inbound {
        if let Some(entry) = local_entries.get(path) {
            if !result_entries.contains(path) {
                overrides.insert(path.clone(), Some(entry.clone()));
            }
        }
    }
    if overrides.is_empty() {
        return Ok(outcome);
    }
    let result_tree = git::tree_of(vault, &outcome.result_commit).map_err(round_settle::git_err)?;
    let tree = git::write_tree_with_overrides(vault, &result_tree, &overrides)
        .map_err(round_settle::git_err)?;
    let message = format!(
        "chore(sync): merge remote changes\n\nCoffer-Machine: {}\nCoffer-Round: {round_id}\nCoffer-Actor: {actor}",
        pre.machine.machine_id
    );
    let commit = git::commit_tree(
        vault,
        &tree,
        &[local_commit.to_owned(), outcome.result_commit.clone()],
        &message,
    )
    .map_err(round_settle::git_err)?;
    outcome.result_commit = commit;
    outcome.need_push = true;
    outcome.apply_needed = true;
    Ok(outcome)
}

pub enum AttemptResult {
    Retry,
    Held { created: usize, detail: String },
    Pushed(PushedRound),
}
