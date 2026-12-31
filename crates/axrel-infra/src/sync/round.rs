//! One sync round: preflight → settle/commit → fetch/guard → merge → push → apply → record.

use axrel_ipc::{SyncLastRound, SyncRoundFile, SyncRunRequest, SyncRunResponse};

use crate::paths::AxrelPaths;
use crate::secret_store::SecretStore;
use crate::sync::round_remote::{AttemptResult, merge_and_push_attempt};
use crate::sync::{SyncError, git, round_files, round_settle, state, status};
fn update_machine_timestamp(
    paths: &AxrelPaths,
    state: &state::SyncLocalState,
    pre: &round_settle::Preflight,
) {
    let vault = paths.vault_dir();
    let mut machine =
        state::read_machine(&vault, &state.machine_id).unwrap_or_else(|| pre.machine.clone());
    machine.last_sync_at = state::now_epoch();
    let _ = state::write_machine(&vault, &machine);
}

fn finish_round(
    paths: &AxrelPaths,
    state: &mut state::SyncLocalState,
    local_key_fingerprint: &str,
    mut round: SyncLastRound,
    files: Vec<SyncRoundFile>,
    ok: bool,
) -> Result<SyncRunResponse, SyncError> {
    round.ended_at = state::now_epoch();
    state.last_round = Some(round.clone());
    state::save_state(paths, state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    let status = status::compute_status(paths, local_key_fingerprint)?;
    Ok(SyncRunResponse {
        ok,
        round,
        status,
        files,
    })
}

fn fail_round(
    paths: &AxrelPaths,
    state: &mut state::SyncLocalState,
    local_key_fingerprint: &str,
    mut round: SyncLastRound,
    files: Vec<SyncRoundFile>,
    err: &SyncError,
) -> SyncRunResponse {
    round.status = "error".to_owned();
    round.ended_at = state::now_epoch();
    round.error_code = Some(err.code.to_owned());
    round.detail = err.message.clone();
    state.last_error_code = Some(err.code.to_owned());
    state.last_error_detail = Some(err.message.clone());
    state.consecutive_failures = state.consecutive_failures.saturating_add(1);
    let _ = state::save_state(paths, state);
    let status = status::compute_status(paths, local_key_fingerprint).unwrap_or_default();
    SyncRunResponse {
        ok: false,
        round,
        status,
        files,
    }
}

/// Execute one sync round. Returns structured status for operational stops;
/// only unconfigured sync returns a hard error.
pub fn run_round(
    paths: &AxrelPaths,
    secrets: &SecretStore,
    local_key_fingerprint: &str,
    request: &SyncRunRequest,
) -> Result<SyncRunResponse, SyncError> {
    if crate::sync::rotate::rotation_marker_path(paths).exists() {
        return Err(SyncError::new(
            "rotation_in_progress",
            "A vault master-key rotation or recovery is still in progress",
            "Open Axrel.app → Settings → Security and confirm Recover rotation before syncing",
        ));
    }
    let _ = crate::sync::records::recover_aborted_apply_stash(paths);
    let mut state = state::load_state(paths);
    if state
        .remote
        .as_deref()
        .is_none_or(|remote| remote.trim().is_empty())
    {
        return Err(SyncError::new(
            "sync_not_configured",
            "Sync is not set up on this Mac",
            "Open Sync → Start syncing, or run `axrel sync join <url>`",
        ));
    }
    let started = state::now_epoch();
    let round_id = state::random_id("r");
    let actor = request
        .actor
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "cli".to_owned());
    let trigger = request
        .trigger
        .clone()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "manual".to_owned());
    let initial_head = git::head_commit(&paths.vault_dir()).unwrap_or_default();
    let mut round = SyncLastRound {
        id: round_id.clone(),
        status: "running".to_owned(),
        started_at: started,
        ended_at: 0,
        trigger,
        actor: actor.clone(),
        local_before: initial_head.clone(),
        remote_before: None,
        result_commit: None,
        pushed: false,
        files_in: 0,
        files_out: 0,
        conflicts_new: 0,
        holds_created: 0,
        error_code: None,
        detail: String::new(),
    };
    if request.dry_run {
        let status = status::compute_status(paths, local_key_fingerprint)?;
        round.status = "ok".to_owned();
        round.ended_at = state::now_epoch();
        round.detail = format!(
            "Dry run: {} unsynced change(s), {} item(s) need attention",
            status.unsynced_changes,
            status.needs_you.len()
        );
        return Ok(SyncRunResponse {
            ok: true,
            round,
            status,
            files: Vec::new(),
        });
    }
    let _ = std::fs::create_dir_all(paths.run_dir());
    let _sync_lock = crate::instance_lock::acquire_path_lock(&paths.sync_lock_path()).map_err(
        |err| match err {
            crate::instance_lock::LockError::AlreadyRunning => SyncError::new(
                "sync_already_running",
                "Another sync round is already in progress",
                "Wait a moment for the active sync round to finish and retry",
            ),
            crate::instance_lock::LockError::Io(io) => SyncError::new(
                "sync_lock_failed",
                io.to_string(),
                "Check permissions on ~/.axrel/run",
            ),
        },
    )?;
    let pre = match round_settle::preflight(paths, &mut state, local_key_fingerprint) {
        Ok(pre) => pre,
        Err(err) => {
            return Ok(fail_round(
                paths,
                &mut state,
                local_key_fingerprint,
                round,
                Vec::new(),
                &err,
            ));
        }
    };
    round.local_before =
        git::head_commit(&paths.vault_dir()).unwrap_or_else(|| initial_head.clone());
    let settle = match round_settle::settle_and_commit(
        paths, secrets, &mut state, &pre, &round_id, &actor,
    ) {
        Ok(settle) => settle,
        Err(err) => {
            return Ok(fail_round(
                paths,
                &mut state,
                local_key_fingerprint,
                round,
                Vec::new(),
                &err,
            ));
        }
    };
    round.files_out = settle.files_out;
    round.holds_created = settle.holds_created;
    round.remote_before = state.last_seen_remote_tip.clone();
    let local_commit = settle.local_commit;
    let mut round_files =
        round_files::outbound(&paths.vault_dir(), &round.local_before, &local_commit);
    let mut final_result: Option<crate::sync::round_remote::PushedRound> = None;
    let mut last_error: Option<SyncError> = None;
    for _attempt in 0..3 {
        match merge_and_push_attempt(paths, &mut state, &pre, &local_commit, &round_id, &actor) {
            Ok(AttemptResult::Retry) => continue,
            Ok(AttemptResult::Held { created, detail }) => {
                round.status = "held".to_owned();
                round.holds_created += created;
                round.detail = detail;
                let _ = last_error.take();
                return finish_round(
                    paths,
                    &mut state,
                    local_key_fingerprint,
                    round,
                    round_files,
                    false,
                );
            }
            Ok(AttemptResult::Pushed(result)) => {
                final_result = Some(result);
                break;
            }
            Err(err) => {
                last_error = Some(err);
                break;
            }
        }
    }
    let Some(result) = final_result else {
        let err = last_error.unwrap_or_else(|| {
            SyncError::new(
                "sync_push_rejected",
                "Remote kept rejecting the push after 3 retries",
                "Retry sync in a moment",
            )
        });
        return Ok(fail_round(
            paths,
            &mut state,
            local_key_fingerprint,
            round,
            round_files,
            &err,
        ));
    };
    round_files.extend(round_files::inbound(
        &paths.vault_dir(),
        &local_commit,
        &result.result_commit,
    ));
    let files_in = if result.result_commit != local_commit {
        git::diff_names_between(&paths.vault_dir(), &local_commit, &result.result_commit)
            .map(|paths| {
                paths
                    .into_iter()
                    .filter(|path| !path.starts_with(".axrel/machines/"))
                    .count()
            })
            .unwrap_or(0)
    } else {
        0
    };
    round.files_in = files_in;
    round.conflicts_new = result.conflicts_new;
    round.result_commit = Some(result.result_commit.clone());
    round.pushed = result.pushed;
    let apply_deferred = result.apply_deferred;
    if !apply_deferred {
        state.last_seen_remote_tip = Some(result.result_commit.clone());
        state.last_synced_at = Some(state::now_epoch());
        state.consecutive_failures = 0;
        state.last_error_code = None;
        state.last_error_detail = None;
        state.behind = 0;
        state.deletion_allow_outbound.clear();
        state.deletion_allow_inbound.clear();
        state.keep_local_inbound.clear();
    }
    if files_in > 0 || round.files_out > 0 {
        update_machine_timestamp(paths, &state, &pre);
    }
    round.status = if apply_deferred {
        "deferred".to_owned()
    } else {
        "ok".to_owned()
    };
    let mut detail = if files_in == 0 && round.files_out == 0 && !result.pushed {
        "Already up to date".to_owned()
    } else {
        format!(
            "Synced: {} in, {} out{}",
            files_in,
            round.files_out,
            if result.pushed { ", pushed" } else { "" }
        )
    };
    if let Some(apply_detail) = result.apply_deferred_detail {
        detail.push_str("; ");
        detail.push_str(&apply_detail);
    }
    round.detail = detail;
    let ok = !apply_deferred;
    finish_round(
        paths,
        &mut state,
        local_key_fingerprint,
        round,
        round_files,
        ok,
    )
}
