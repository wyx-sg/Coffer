//! Join an existing Axrel vault from a Git remote: backup, apply, scan and push.

use axrel_domain::sync_layout::display_remote_url;
use axrel_ipc::{SyncJoinRequest, SyncJoinResponse, SyncLastRound, SyncStatusResponse};
use std::collections::{BTreeMap, BTreeSet};

use crate::paths::AxrelPaths;
use crate::secret_store::SecretStore;
use crate::sync::join_local::{
    fetch_branch, local_hashes, read_remote_meta, remote_config, validate_join_url,
    walk_local_files, write_remote_entry,
};
use crate::sync::join_scan::scan_and_unstage;
use crate::sync::records::{JoinPlan, load_join_plan};
use crate::sync::round_remote::classify_failure;
use crate::sync::state;
use crate::sync::{SyncError, backup, git, round_settle::git_err, scan, status};

pub use crate::sync::join_preview::preview;

fn choose_local(req: &SyncJoinRequest, path: &str) -> bool {
    match req.overrides.get(path).map(String::as_str) {
        Some("local") | Some("keep_local") => true,
        Some("synced") | Some("remote") => false,
        _ => req.default_choice == "local" || req.default_choice == "keep_local",
    }
}

fn forced_remote(path: &str) -> bool {
    path == ".axrel/vault.toml"
        || path.starts_with(".axrel/machines/")
        || path.starts_with(".axrel/conflicts/")
        || path == ".axrel/sync.toml"
}

pub fn join(
    paths: &AxrelPaths,
    secrets: &SecretStore,
    local_key_fingerprint: &str,
    req: &SyncJoinRequest,
    actor: &str,
) -> Result<SyncJoinResponse, SyncError> {
    let url = validate_join_url(&req.url)?;
    let plan: JoinPlan = load_join_plan(paths).ok_or_else(|| {
        SyncError::new(
            "join_plan_missing",
            "No join preview was found",
            "Run Join preview again",
        )
    })?;
    if plan.plan_id != req.plan_id || plan.url != url {
        return Err(SyncError::new(
            "join_plan_mismatch",
            "Join preview does not match this remote",
            "Run Join preview again",
        ));
    }
    if state::now_epoch().saturating_sub(plan.created_at) > 3600 {
        return Err(SyncError::new(
            "join_plan_expired",
            "Join preview expired",
            "Run Join preview again",
        ));
    }
    let backup_path = backup::backup_vault_before_join(paths)?;
    let (rev, entries) = fetch_branch(paths, &url, &plan.branch)?;
    if rev != plan.remote_tip {
        return Err(SyncError::new(
            "remote_moved",
            "The remote changed since the preview",
            "Run Join preview again",
        ));
    }
    let vault = paths.vault_dir();
    let meta = read_remote_meta(&vault, &entries)?;
    if meta.vault_id != plan.vault_id {
        return Err(SyncError::new(
            "vault_id_mismatch",
            "The remote vault changed identity",
            "Run Join preview again",
        ));
    }
    if let Some(local) = state::read_vault_meta(&vault)
        && local.vault_id != meta.vault_id
    {
        return Err(SyncError::new(
            "vault_id_mismatch",
            "This local vault belongs to a different Axrel vault",
            "Use the repository created for this vault",
        ));
    }
    let config = remote_config(paths, &entries);
    let not_synced =
        scan::list_large_files(&vault, config.max_file_size_bytes(), &config.allow_large)?;
    let large_set: BTreeSet<String> = not_synced.iter().map(|f| f.path.clone()).collect();
    let local_files = walk_local_files(&vault)?;
    let hashes = local_hashes(&vault, &local_files)?;
    let base_entries: BTreeMap<String, git::TreeEntry> = entries
        .iter()
        .map(|entry| (entry.path.clone(), entry.clone()))
        .collect();
    let remote_map: BTreeMap<String, &git::TreeEntry> = entries
        .iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    let mut downloaded = 0usize;
    let mut kept_local = 0usize;
    for entry in &entries {
        let local_exists =
            hashes.contains_key(&entry.path) || local_files.iter().any(|f| f.rel == entry.path);
        if entry.path == ".gitignore" && local_exists {
            continue;
        }
        if !local_exists {
            write_remote_entry(&vault, entry)?;
            downloaded += 1;
            continue;
        }
        let same = hashes.get(&entry.path).is_some_and(|h| h == &entry.sha);
        if same {
            continue;
        }
        let force_remote = forced_remote(&entry.path)
            || (plan.key_state == "differs" && entry.path.starts_with("secrets/"));
        if !force_remote && choose_local(req, &entry.path) {
            kept_local += 1;
        } else {
            write_remote_entry(&vault, entry)?;
            downloaded += 1;
        }
    }
    // Second-pass chained symlink verification once all remote entries are materialized.
    for entry in &entries {
        if entry.mode == "120000" {
            let full = crate::sync::safe_path::safe_join(&vault, &entry.path)?;
            if let Ok(target) = std::fs::read_link(&full) {
                let target_str = target.to_string_lossy();
                if let Err(err) = crate::sync::safe_path::validate_symlink_chain_in_vault(
                    &vault,
                    &entry.path,
                    &target_str,
                ) {
                    let _ = std::fs::remove_file(&full);
                    return Err(err);
                }
            }
        }
    }
    let uploaded = local_files
        .iter()
        .filter(|file| {
            !large_set.contains(&file.rel)
                && !remote_map.contains_key(&file.rel)
                && file.rel != ".gitignore"
        })
        .count();
    git::set_head_branch_to_commit(&vault, &plan.branch, &rev).map_err(git_err)?;
    let mut local_state = state::load_state(paths);
    let machine = state::ensure_self_machine(paths, &mut local_state, local_key_fingerprint)
        .map_err(|err| SyncError::new("sync_machine_failed", err, "Check vault permissions"))?;
    crate::sync::identity::prepare_signing(paths, &vault, &machine.machine_id)?;
    // Never blind-trust peer descriptors from an unverified remote tree on join.
    // Peers are trusted only after explicit Touch ID + SAS pairing confirmation.
    crate::sync::state::ensure_managed_gitignore(&vault, &config.exclude)
        .map_err(|err| SyncError::new("sync_gitignore_failed", err, "Check vault permissions"))?;
    let mut large_paths: Vec<String> = not_synced.iter().map(|f| f.path.clone()).collect();
    if plan.key_state == "differs" {
        for file in &local_files {
            if file.rel.starts_with("secrets/") && !remote_map.contains_key(&file.rel) {
                large_paths.push(file.rel.clone());
            }
        }
    }
    git::add_all_excluding(&vault, &large_paths).map_err(git_err)?;
    scan_and_unstage(
        paths,
        &vault,
        secrets,
        &local_state.plaintext_allow_hashes,
        &base_entries,
    )?;
    crate::sync::remote::ensure_origin_url(&vault, &url)?;
    let round_id = state::random_id("r");
    let message = format!(
        "chore(sync): join vault\n\nAxrel-Machine: {}\nAxrel-Round: {round_id}\nAxrel-Actor: {actor}",
        local_state.machine_id
    );
    let join_commit = match git::commit_staged(&vault, &message).map_err(git_err)? {
        Some(commit) => commit,
        None => rev.clone(),
    };
    let mut pushed = false;
    if join_commit != rev {
        let push = git::run_push(&vault, &join_commit, &plan.branch).map_err(git_err)?;
        if !push.success {
            return Err(classify_failure(&format!(
                "{}\n{}",
                push.stderr, push.stdout
            )));
        }
        pushed = true;
    }
    local_state.remote = Some(url.clone());
    local_state.branch = plan.branch.clone();
    local_state.last_seen_remote_tip = Some(join_commit.clone());
    local_state.auto_sync = true;
    local_state.paused = false;
    local_state.paused_until = None;
    local_state.consecutive_failures = 0;
    local_state.last_error_code = None;
    local_state.last_error_detail = None;
    local_state.last_synced_at = Some(state::now_epoch());
    local_state.behind = 0;
    local_state.last_round = Some(SyncLastRound {
        id: round_id,
        status: "ok".to_owned(),
        started_at: plan.created_at,
        ended_at: state::now_epoch(),
        trigger: "join".to_owned(),
        actor: actor.to_owned(),
        local_before: plan.remote_tip.clone(),
        remote_before: Some(plan.remote_tip.clone()),
        result_commit: Some(join_commit.clone()),
        pushed,
        files_in: downloaded,
        files_out: uploaded,
        conflicts_new: 0,
        holds_created: 0,
        error_code: None,
        detail: format!("Joined vault: {downloaded} downloaded, {uploaded} uploaded"),
    });
    local_state.remote_check = Some(axrel_ipc::SyncRemoteInfo {
        display_url: display_remote_url(&url),
        reachable: Some(true),
        auth_ok: Some(true),
        repo_kind: Some("same_vault".to_owned()),
        branch: Some(plan.branch.clone()),
        vault_id: Some(plan.vault_id.clone()),
        machines: Some(plan.machine_count),
        detail: None,
        error_code: None,
        next_action: None,
    });
    state::save_state(paths, &local_state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    let current: SyncStatusResponse = status::compute_status(paths, local_key_fingerprint)?;
    Ok(SyncJoinResponse {
        ok: true,
        backup_path,
        downloaded,
        uploaded,
        differed_kept_local: kept_local,
        status: current,
    })
}
