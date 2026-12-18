//! Join preview: inspect the remote vault, compute upload/download plan and save it.

use coffer_domain::sync_layout::display_remote_url;
use coffer_ipc::{SyncJoinPreviewRequest, SyncJoinPreviewResponse};
use std::collections::{BTreeMap, BTreeSet};

use crate::paths::CofferPaths;
use crate::sync::join_local::{
    fetch_branch, local_hashes, read_remote_meta, remote_config, validate_join_url,
    walk_local_files,
};
use crate::sync::records::{JoinPlan, save_join_plan};
use crate::sync::{SyncError, git, scan, state};

pub fn preview(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
    req: &SyncJoinPreviewRequest,
) -> Result<SyncJoinPreviewResponse, SyncError> {
    let url = validate_join_url(&req.url)?;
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
