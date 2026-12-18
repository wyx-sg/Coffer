//! Read-only sync status assembly for UI, CLI and doctor checks.

use coffer_domain::sync_layout::display_remote_url;
use coffer_ipc::{SyncNeedsYouItem, SyncRemoteInfo, SyncStatusResponse};

use crate::paths::CofferPaths;
use crate::sync::{SyncError, git, records, scan, state};

fn build_remote_info(state: &state::SyncLocalState) -> Option<SyncRemoteInfo> {
    let remote = state.remote.as_deref()?;
    let mut info = state.remote_check.clone().unwrap_or_default();
    info.display_url = display_remote_url(remote);
    match state.last_error_code.as_deref() {
        Some("sync_auth_failed") => {
            info.auth_ok = Some(false);
            info.reachable = Some(false);
            info.error_code = Some("sync_auth_failed".to_owned());
        }
        Some("sync_offline") => {
            info.reachable = Some(false);
            info.error_code = Some("sync_offline".to_owned());
        }
        Some("remote_rewritten") => {
            info.error_code = Some("remote_rewritten".to_owned());
        }
        _ => {}
    }
    Some(info)
}

fn conflict_items(vault: &std::path::Path) -> (Vec<SyncNeedsYouItem>, usize) {
    let conflicts = records::list_conflicts(vault);
    let count = conflicts.len();
    let items = conflicts
        .into_iter()
        .map(|record| {
            let kept_by = if record.kept.machine.trim().is_empty() {
                "this Mac".to_owned()
            } else {
                record.kept.machine.clone()
            };
            let detail = if record.kind == "edit_vs_delete" {
                "One side deleted this file while the other changed it. The modified version was kept.".to_owned()
            } else if record.kind == "binary" {
                "Both sides changed this file; the newer version was kept temporarily.".to_owned()
            } else if record.kind == "invalid_merge" {
                "The merged file was invalid, so the newer whole-file version was kept temporarily.".to_owned()
            } else {
                "Both sides changed it. The newer version was kept temporarily; the other version is saved in history.".to_owned()
            };
            SyncNeedsYouItem {
                id: record.id.clone(),
                kind: "conflict".to_owned(),
                severity: "warn".to_owned(),
                title: format!("Conflict · {}", record.path),
                detail: format!("Kept {kept_by}'s version. {detail}"),
                path: Some(record.path),
                paths: Vec::new(),
                line: None,
                actions: vec!["review".to_owned()],
            }
        })
        .collect();
    (items, count)
}

fn hold_item(hold: &coffer_ipc::SyncHoldView) -> SyncNeedsYouItem {
    match hold.kind.as_str() {
        "plaintext" => SyncNeedsYouItem {
            id: hold.id.clone(),
            kind: "plaintext_hold".to_owned(),
            severity: "error".to_owned(),
            title: format!("Not synced · {}", hold.message),
            detail: hold.detail.clone(),
            path: hold.paths.first().cloned(),
            paths: hold.paths.clone(),
            line: hold.line,
            actions: vec!["open".to_owned(), "allow".to_owned()],
        },
        "outbound_deletion" => SyncNeedsYouItem {
            id: hold.id.clone(),
            kind: "outbound_deletion_hold".to_owned(),
            severity: "warn".to_owned(),
            title: format!("Held · {}", hold.message),
            detail: "Other changes synced. Deletions wait for you.".to_owned(),
            path: None,
            paths: hold.paths.clone(),
            line: None,
            actions: vec!["restore".to_owned(), "apply".to_owned()],
        },
        "inbound_deletion" => SyncNeedsYouItem {
            id: hold.id.clone(),
            kind: "inbound_deletion_hold".to_owned(),
            severity: "warn".to_owned(),
            title: format!("Held · {}", hold.message),
            detail: "Incoming deletions pause this round until you decide.".to_owned(),
            path: None,
            paths: hold.paths.clone(),
            line: None,
            actions: vec!["apply".to_owned(), "restore".to_owned()],
        },
        _ => SyncNeedsYouItem {
            id: hold.id.clone(),
            kind: hold.kind.clone(),
            severity: "warn".to_owned(),
            title: hold.message.clone(),
            detail: hold.detail.clone(),
            path: hold.paths.first().cloned(),
            paths: hold.paths.clone(),
            line: hold.line,
            actions: vec!["review".to_owned()],
        },
    }
}

/// Compute current sync status from local state, working tree and synced records.
pub fn compute_status(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
) -> Result<SyncStatusResponse, SyncError> {
    let state = state::load_state(paths);
    let vault = paths.vault_dir();
    let git_ok = git::version_ok();
    let configured = state
        .remote
        .as_deref()
        .is_some_and(|r| !r.trim().is_empty());
    let head = git::head_commit(&vault);
    let branch = if state.branch.trim().is_empty() {
        git::current_branch(&vault)
    } else {
        state.branch.clone()
    };
    let meta = state::read_vault_meta(&vault);
    let key_state = match &meta {
        Some(meta) if local_key_fingerprint == meta.key_fingerprint => "same",
        Some(_) => "differs",
        None => "unknown",
    }
    .to_owned();
    let config = state::read_sync_config(&vault);
    let local_only = crate::sync::config::local_only_paths(&vault);
    let not_synced =
        scan::list_large_files(&vault, config.max_file_size_bytes(), &config.allow_large)
            .unwrap_or_default()
            .into_iter()
            .filter(|file| !local_only.contains(&file.path))
            .collect::<Vec<_>>();
    let unsynced_changes = if git::is_repo(&vault) {
        git::run_allow_fail(&vault, &["status", "--porcelain"])
            .map(|out| out.stdout.lines().filter(|l| !l.trim().is_empty()).count())
            .unwrap_or(0)
    } else {
        0
    };
    let (mut needs_you, conflicts_count) = conflict_items(&vault);
    let holds = records::list_holds(paths);
    let holds_count = holds.len();
    for hold in &holds {
        needs_you.push(hold_item(hold));
    }
    if key_state == "differs" {
        needs_you.push(SyncNeedsYouItem {
            id: "key_differs".to_owned(),
            kind: "key_differs".to_owned(),
            severity: "warn".to_owned(),
            title: "Key differs — secrets stay locked here".to_owned(),
            detail: "Secrets from your other Macs can't be read here. Other files keep syncing."
                .to_owned(),
            path: None,
            paths: Vec::new(),
            line: None,
            actions: vec!["import_key".to_owned()],
        });
    }
    if let Some(code) = state.last_error_code.as_deref() {
        if code == "unverified_changes" {
            needs_you.push(SyncNeedsYouItem {
                id: "unverified".to_owned(),
                kind: "unverified".to_owned(),
                severity: "error".to_owned(),
                title: "Unverified changes".to_owned(),
                detail: state.last_error_detail.clone().unwrap_or_else(|| {
                    "Remote commits are not signed by a trusted machine.".to_owned()
                }),
                path: None,
                paths: Vec::new(),
                line: None,
                actions: vec!["diagnostics".to_owned()],
            });
        } else if !matches!(code, "remote_rewritten") {
            needs_you.push(SyncNeedsYouItem {
                id: "last_error".to_owned(),
                kind: "last_error".to_owned(),
                severity: "error".to_owned(),
                title: format!("Sync error · {code}"),
                detail: state.last_error_detail.clone().unwrap_or_default(),
                path: None,
                paths: Vec::new(),
                line: None,
                actions: vec!["retry".to_owned()],
            });
        } else {
            needs_you.push(SyncNeedsYouItem {
                id: "remote_rewritten".to_owned(),
                kind: "remote_rewritten".to_owned(),
                severity: "error".to_owned(),
                title: "The remote's history was rewritten".to_owned(),
                detail: state
                    .last_error_detail
                    .clone()
                    .unwrap_or_else(|| "Coffer stopped syncing so nothing is lost.".to_owned()),
                path: None,
                paths: Vec::new(),
                line: None,
                actions: vec!["diagnostics".to_owned()],
            });
        }
    }
    let now = state::now_epoch();
    let paused_until = state.paused_until.filter(|until| *until > now);
    let paused = state.paused || paused_until.is_some();
    let status_state = if !configured {
        "not_set_up"
    } else if paused {
        "paused"
    } else if state.last_error_code.as_deref() == Some("sync_offline") {
        "offline"
    } else if matches!(
        state.last_error_code.as_deref(),
        Some(
            "sync_auth_failed"
                | "remote_rewritten"
                | "remote_too_new"
                | "vault_id_mismatch"
                | "sync_git_missing"
                | "unverified_changes"
        )
    ) {
        "remote_error"
    } else if !needs_you.is_empty() {
        "needs_attention"
    } else if state.behind > 0 {
        "behind"
    } else {
        "up_to_date"
    };
    let machines_count = state::list_machines(&vault).len();
    Ok(SyncStatusResponse {
        configured,
        state: status_state.to_owned(),
        head,
        branch,
        remote: build_remote_info(&state),
        last_round: state.last_round.clone(),
        last_synced_at: state.last_synced_at,
        unsynced_changes,
        behind: state.behind,
        needs_you,
        machines_count,
        key_state,
        paused,
        paused_until,
        auto_sync: state.auto_sync,
        git_ok,
        git_detail: (!git_ok).then(|| "Sync needs Git 2.40+".to_owned()),
        not_synced,
        conflicts_count,
        holds_count,
    })
}
