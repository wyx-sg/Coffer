//! Sync doctor checks (shared by `/v1/doctor`).

use std::sync::Arc;

use serde_json::{Value, json};

use coffer_infra::sync::{git as sync_git, state as sync_state, status as sync_status};

use crate::DaemonState;
use crate::sync_handlers::key_fingerprint;

fn check(id: &str, severity: &str, message: impl Into<String>, next_action: Option<&str>) -> Value {
    json!({
        "id": id,
        "category": "sync",
        "severity": severity,
        "status": severity,
        "message": message.into(),
        "next_action": next_action,
    })
}

pub(crate) async fn doctor_checks(state: &Arc<DaemonState>) -> Vec<Value> {
    let paths = state.paths.clone();
    let fp = key_fingerprint(state);
    let status = tokio::task::spawn_blocking(move || sync_status::compute_status(&paths, &fp))
        .await
        .ok()
        .and_then(Result::ok);
    let Some(st) = status else {
        return vec![check(
            "sync_check_failed",
            "error",
            "Could not read local sync state",
            Some("Check ~/.coffer/local/sync permissions"),
        )];
    };
    let mut checks = Vec::new();
    if !st.configured {
        checks.push(check(
            "sync_not_set_up",
            "info",
            "Sync is not set up on this Mac",
            Some("Open Sync to start or join a vault"),
        ));
        return checks;
    }
    if !st.git_ok {
        checks.push(check(
            "sync_git_missing",
            "error",
            "Sync needs Git 2.40+",
            Some("Install or upgrade Git"),
        ));
    }
    if st.paused {
        checks.push(check(
            "sync_paused",
            "info",
            "Auto sync is paused",
            Some("Resume auto sync from Sync"),
        ));
    }
    match st.last_round.as_ref().and_then(|r| r.error_code.as_deref()) {
        Some("remote_rewritten") => checks.push(check(
            "sync_remote_rewritten",
            "error",
            "The remote's history was rewritten; Coffer stopped syncing",
            Some("Inspect the remote repository before resuming"),
        )),
        Some("unverified_changes") => checks.push(check(
            "sync_unverified",
            "error",
            "Remote commits are not signed by a trusted machine",
            Some("Inspect the remote history or trust the machine via pairing before syncing"),
        )),
        Some("sync_auth_failed") => checks.push(check(
            "sync_auth_failed",
            "error",
            "Git authentication failed",
            Some("Check SSH key or git credential helper"),
        )),
        Some("sync_offline") => checks.push(check(
            "sync_offline",
            "warn",
            "Remote is unreachable; changes stay local",
            Some("Sync will resume when back online"),
        )),
        _ => {}
    }
    if st.conflicts_count > 0 {
        checks.push(check(
            "sync_conflicts",
            "warn",
            format!("{} sync conflict(s) need review", st.conflicts_count),
            Some("Open Sync → Needs you"),
        ));
    }
    if st.holds_count > 0 {
        let plaintext = st
            .needs_you
            .iter()
            .any(|item| item.kind == "plaintext_hold");
        checks.push(check(
            "sync_hold",
            if plaintext { "error" } else { "warn" },
            format!("{} sync hold(s) need attention", st.holds_count),
            Some("Open Sync → Needs you"),
        ));
    }
    if st.key_state == "differs" {
        checks.push(check(
            "sync_key_differs",
            "warn",
            "Vault key differs; secrets stay locked here",
            Some("Import the key backup (.cfk) from another Mac"),
        ));
    }
    let stale = st.unsynced_changes > 0
        && st
            .last_synced_at
            .map(|ts| crate::notifications::now_epoch().saturating_sub(ts) > 86_400)
            .unwrap_or(true);
    if stale {
        checks.push(check(
            "sync_stale",
            "warn",
            "Unsynced local changes have not synced in over 24 hours",
            Some("Run Sync now"),
        ));
    }
    if !st.not_synced.is_empty() {
        checks.push(check(
            "sync_large_files_skipped",
            "info",
            format!("{} large file(s) are not synced", st.not_synced.len()),
            Some("Open Sync → Not synced for details"),
        ));
    }
    let vault = state.paths.vault_dir();
    if sync_git::is_repo(&vault)
        && sync_git::run_allow_fail(
            &vault,
            &["ls-files", "--error-unmatch", "--", "backup/work.sql"],
        )
        .map(|out| out.success)
        .unwrap_or(false)
    {
        checks.push(check(
            "sync_work_sql_tracked",
            "warn",
            "vault/backup/work.sql is tracked and would sync across Macs",
            Some("Move it outside the vault (for example ~/.local/state/work/backup/) and commit the removal"),
        ));
    }
    if checks.is_empty() {
        checks.push(check("sync_up_to_date", "ok", "Sync is up to date", None));
    }
    checks
}

/// True when this Mac's local master key differs from the synced vault key.
pub(crate) fn vault_key_differs(state: &DaemonState) -> bool {
    let Some(meta) = sync_state::read_vault_meta(&state.paths.vault_dir()) else {
        return false;
    };
    coffer_domain::master_key_fingerprint(&state.master_key_copy()) != meta.key_fingerprint
}
