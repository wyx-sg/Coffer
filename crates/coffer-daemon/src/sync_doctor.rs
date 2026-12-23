//! Sync doctor checks (shared by `/v1/doctor`).

use std::sync::Arc;

use coffer_infra::sync::{git as sync_git, state as sync_state, status as sync_status};
use serde_json::{Value, json};

use crate::DaemonState;
use crate::sync_handlers::key_fingerprint;

pub(crate) async fn doctor_checks(state: &Arc<DaemonState>) -> Vec<Value> {
    let paths = state.paths.clone();
    let fp = key_fingerprint(state);
    let status = tokio::task::spawn_blocking(move || sync_status::compute_status(&paths, &fp))
        .await
        .ok()
        .and_then(Result::ok);
    let Some(st) = status else {
        return vec![json!({
            "id": "sync_check_failed",
            "category": "sync",
            "severity": "error",
            "status": "error",
            "message": "Could not read local sync state",
            "next_action": "Check ~/.coffer/local/sync permissions",
        })];
    };
    let paths = state.paths.clone();
    let sql_backups_tracked = tokio::task::spawn_blocking(move || {
        let vault = paths.vault_dir();
        if !sync_git::is_repo(&vault) {
            return false;
        }
        sync_git::run_allow_fail(&vault, &["ls-files", "--", "backup"])
            .map(|out| out.success && out.stdout.lines().any(|line| line.trim().ends_with(".sql")))
            .unwrap_or(false)
    })
    .await
    .unwrap_or(false);
    coffer_app::sync_doctor::sync_checks(
        &st,
        crate::notifications::now_epoch(),
        sql_backups_tracked,
    )
}

/// True when this Mac's local master key differs from the synced vault key.
pub(crate) fn vault_key_differs(state: &DaemonState) -> bool {
    let Some(meta) = sync_state::read_vault_meta(&state.paths.vault_dir()) else {
        return false;
    };
    coffer_domain::master_key_fingerprint(state.master_key_copy().as_slice())
        != meta.key_fingerprint
}
