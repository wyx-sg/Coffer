//! Join an existing Coffer vault from a Git remote: preview, backup and fast-forward join.

use coffer_domain::sync_layout::{display_remote_url, validate_remote_url};
use coffer_ipc::{
    SyncJoinPreviewRequest, SyncJoinPreviewResponse, SyncJoinRequest, SyncJoinResponse,
    SyncLastRound, SyncStatusResponse,
};
use std::collections::{BTreeMap, BTreeSet};

use crate::paths::CofferPaths;
use crate::secret_store::SecretStore;
use crate::sync::join_local::{
    fetch_branch, local_hashes, read_remote_meta, remote_config, walk_local_files,
    write_remote_entry,
};
use crate::sync::records::{JoinPlan, load_join_plan, save_join_plan};
use crate::sync::round_remote::classify_failure;
use crate::sync::state;
use crate::sync::{SyncError, backup, git, round_settle::git_err, scan, status};

fn validate(url: &str) -> Result<String, SyncError> {
    let trimmed = url.trim();
    validate_remote_url(trimmed).map_err(|msg| {
        SyncError::new(
            "invalid_remote_url",
            msg,
            "Use an SSH URL or an HTTPS URL without embedded credentials",
        )
    })?;
    Ok(trimmed.to_owned())
}

pub fn preview(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
    req: &SyncJoinPreviewRequest,
) -> Result<SyncJoinPreviewResponse, SyncError> {
    let url = validate(&req.url)?;
    let branch = {
        let checked = crate::sync::remote::check_remote(paths, &url)?;
        if !checked.ok {
            let info = &checked.remote;
            return Err(SyncError::new(
                "sync_remote_unreachable",
                info.detail
                    .clone()
                    .unwrap_or_else(|| "Remote is not reachable".to_owned()),
                info.next_action
                    .as_deref()
                    .unwrap_or("Check the URL and Git credentials"),
            ));
        }
        match checked.remote.repo_kind.as_deref().unwrap_or("not_coffer") {
            "coffer_vault" | "same_vault" => {}
            "empty" => {
                return Err(SyncError::new(
                    "remote_empty",
                    "This repository is empty",
                    "Use Start syncing from this Mac instead",
                ));
            }
            "other_vault" => {
                return Err(SyncError::new(
                    "vault_id_mismatch",
                    "This repository belongs to a different Coffer vault",
                    "Use the repository created for this vault",
                ));
            }
            "v1_repo" => {
                return Err(SyncError::new(
                    "v1_sync_unsupported",
                    "This repository uses the v1 Coffer sync format",
                    "Stop v1 sync on all machines, then join again with v2",
                ));
            }
            _ => {
                return Err(SyncError::new(
                    "not_coffer_vault",
                    "This repository is not a Coffer vault",
                    "Use an empty repository to start syncing from this Mac",
                ));
            }
        }
        checked.remote.branch.unwrap_or_else(|| "main".to_owned())
    };
    let (rev, entries) = fetch_branch(paths, &url, &branch)?;
    let vault = paths.vault_dir();
    let meta = read_remote_meta(&vault, &entries)?;
    if let Some(local) = state::read_vault_meta(&vault) {
        if local.vault_id != meta.vault_id {
            return Err(SyncError::new(
                "vault_id_mismatch",
                "This local vault belongs to a different Coffer vault",
                "Use the repository created for this vault",
            ));
        }
    }
    let key_state = if local_key_fingerprint == meta.key_fingerprint {
        "same"
    } else {
        "differs"
    }
    .to_owned();
    let config = remote_config(paths, &entries);
    let not_synced =
        scan::list_large_files(&vault, config.max_file_size_bytes(), &config.allow_large)?;
    let large_set: BTreeSet<String> = not_synced.iter().map(|f| f.path.clone()).collect();
    let remote_map: BTreeMap<String, &git::TreeEntry> = entries
        .iter()
        .map(|entry| (entry.path.clone(), entry))
        .collect();
    let local_files = walk_local_files(&vault)?;
    let hashes = local_hashes(&vault, &local_files)?;
    let mut will_download = 0usize;
    let mut differ = 0usize;
    for entry in &entries {
        if entry.path == ".gitignore" {
            continue;
        }
        match hashes.get(&entry.path) {
            None => {
                if !local_files.iter().any(|f| f.rel == entry.path) {
                    will_download += 1;
                }
            }
            Some(hash) if hash != &entry.sha => differ += 1,
            Some(_) => {}
        }
    }
    let will_upload = local_files
        .iter()
        .filter(|file| !large_set.contains(&file.rel) && !remote_map.contains_key(&file.rel))
        .count();
    let machine_count = entries
        .iter()
        .filter(|e| e.path.starts_with(".coffer/machines/") && e.path.ends_with(".toml"))
        .count();
    let plan = JoinPlan {
        plan_id: state::random_id("j"),
        url: url.clone(),
        display_url: display_remote_url(&url),
        branch: branch.clone(),
        remote_tip: rev.clone(),
        vault_id: meta.vault_id.clone(),
        key_state: key_state.clone(),
        machine_count,
        created_at: state::now_epoch(),
    };
    save_join_plan(paths, &plan)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    Ok(SyncJoinPreviewResponse {
        plan_id: plan.plan_id,
        url,
        display_url: plan.display_url,
        branch,
        remote_tip: rev,
        vault_id: meta.vault_id,
        will_download,
        will_upload,
        differ,
        not_synced,
        key_state,
        machine_count,
        detail: Some("A backup of this Mac's vault is saved before joining.".to_owned()),
    })
}

fn choose_local(req: &SyncJoinRequest, path: &str) -> bool {
    match req.overrides.get(path).map(String::as_str) {
        Some("local") | Some("keep_local") => true,
        Some("synced") | Some("remote") => false,
        _ => req.default_choice == "local" || req.default_choice == "keep_local",
    }
}

fn forced_remote(path: &str) -> bool {
    path == ".coffer/vault.toml"
        || path.starts_with(".coffer/machines/")
        || path.starts_with(".coffer/conflicts/")
        || path == ".coffer/sync.toml"
}

pub fn join(
    paths: &CofferPaths,
    _secrets: &SecretStore,
    local_key_fingerprint: &str,
    req: &SyncJoinRequest,
    actor: &str,
) -> Result<SyncJoinResponse, SyncError> {
    let url = validate(&req.url)?;
    let plan = load_join_plan(paths).ok_or_else(|| {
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
    if let Some(local) = state::read_vault_meta(&vault) {
        if local.vault_id != meta.vault_id {
            return Err(SyncError::new(
                "vault_id_mismatch",
                "This local vault belongs to a different Coffer vault",
                "Use the repository created for this vault",
            ));
        }
    }
    let config = remote_config(paths, &entries);
    let not_synced =
        scan::list_large_files(&vault, config.max_file_size_bytes(), &config.allow_large)?;
    let large_set: BTreeSet<String> = not_synced.iter().map(|f| f.path.clone()).collect();
    let local_files = walk_local_files(&vault)?;
    let hashes = local_hashes(&vault, &local_files)?;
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
        if !forced_remote(&entry.path) && choose_local(req, &entry.path) {
            kept_local += 1;
        } else {
            write_remote_entry(&vault, entry)?;
            downloaded += 1;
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
    for remote_machine in state::list_machines(&vault) {
        if remote_machine.machine_id != machine.machine_id
            && !remote_machine.device_pubkey.trim().is_empty()
        {
            let _ = crate::sync::trust::trust_machine(
                paths,
                &remote_machine.machine_id,
                &remote_machine.device_pubkey,
            );
        }
    }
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
    crate::sync::remote::ensure_origin_url(&vault, &url)?;
    let round_id = state::random_id("r");
    let message = format!(
        "chore(sync): join vault\n\nCoffer-Machine: {}\nCoffer-Round: {round_id}\nCoffer-Actor: {actor}",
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
    local_state.remote_check = Some(coffer_ipc::SyncRemoteInfo {
        display_url: plan.display_url.clone(),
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
