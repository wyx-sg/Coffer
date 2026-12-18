//! Pure sync doctor policy checks (shared by `/v1/doctor`).

use coffer_ipc::SyncStatusResponse;
use serde_json::{Value, json};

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

/// Build sync doctor checks from the computed status snapshot.
#[must_use]
pub fn sync_checks(st: &SyncStatusResponse, now_epoch: i64, work_sql_tracked: bool) -> Vec<Value> {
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
            .map(|ts| now_epoch.saturating_sub(ts) > 86_400)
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
    if work_sql_tracked {
        checks.push(check(
            "sync_work_sql_tracked",
            "warn",
            "vault/backup/work.sql is tracked and would sync across Macs",
            Some(
                "Move it outside the vault (for example ~/.local/state/work/backup/) and commit the removal",
            ),
        ));
    }
    if checks.is_empty() {
        checks.push(check("sync_up_to_date", "ok", "Sync is up to date", None));
    }
    checks
}

#[cfg(test)]
mod tests {
    use super::*;
    use coffer_ipc::SyncLastRound;

    #[test]
    fn reports_not_configured_and_healthy() {
        let mut st = SyncStatusResponse::default();
        let checks = sync_checks(&st, 1000, false);
        assert_eq!(checks[0]["id"], "sync_not_set_up");
        st.configured = true;
        st.git_ok = true;
        st.key_state = "same".to_owned();
        let checks = sync_checks(&st, 1000, false);
        assert_eq!(checks.len(), 1);
        assert_eq!(checks[0]["id"], "sync_up_to_date");
    }

    #[test]
    fn reports_unverified_conflicts_holds_and_work_sql() {
        let mut st = SyncStatusResponse {
            configured: true,
            git_ok: true,
            key_state: "same".to_owned(),
            conflicts_count: 2,
            holds_count: 1,
            unsynced_changes: 3,
            last_synced_at: Some(100),
            ..Default::default()
        };
        st.last_round = Some(SyncLastRound {
            error_code: Some("unverified_changes".to_owned()),
            ..Default::default()
        });
        let checks = sync_checks(&st, 100_000, true);
        let ids: Vec<&str> = checks
            .iter()
            .filter_map(|c| c.get("id").and_then(Value::as_str))
            .collect();
        assert!(ids.contains(&"sync_unverified"));
        assert!(ids.contains(&"sync_conflicts"));
        assert!(ids.contains(&"sync_hold"));
        assert!(ids.contains(&"sync_stale"));
        assert!(ids.contains(&"sync_work_sql_tracked"));
    }
}
