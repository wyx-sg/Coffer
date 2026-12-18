//! Machine descriptor listing, self rename and forgetting other machines.

use std::fs;

use coffer_ipc::{SyncMachineRenameRequest, SyncMachineView, SyncMachinesResponse};

use crate::paths::CofferPaths;
use crate::sync::{SyncError, git, state};

pub const MACHINE_STALE_SECONDS: i64 = 14 * 86_400;

fn check_expected_head(paths: &CofferPaths, expected: Option<&str>) -> Result<(), SyncError> {
    if let Some(expected) = expected.filter(|v| !v.trim().is_empty()) {
        let current = git::head_commit(&paths.vault_dir()).unwrap_or_default();
        if current != expected {
            return Err(SyncError::new(
                "sync_head_changed",
                "Something changed — refresh Sync",
                "Reload the Sync page and try again",
            ));
        }
    }
    Ok(())
}

pub fn list(paths: &CofferPaths, local_key_fingerprint: &str) -> SyncMachinesResponse {
    let local_state = state::load_state(paths);
    let vault = paths.vault_dir();
    let now = state::now_epoch();
    let machines = state::list_machines(&vault)
        .into_iter()
        .map(|machine| {
            let is_self = machine.machine_id == local_state.machine_id;
            let last = (machine.last_sync_at > 0).then_some(machine.last_sync_at);
            let stale = !is_self
                && last
                    .map(|ts| now.saturating_sub(ts) > MACHINE_STALE_SECONDS)
                    .unwrap_or(true);
            SyncMachineView {
                machine_id: machine.machine_id,
                name: machine.name,
                platform: machine.platform,
                coffer_version: machine.coffer_version,
                key_fingerprint: machine.key_fingerprint.clone(),
                key_matches: machine.key_fingerprint == local_key_fingerprint,
                last_sync_at: last,
                is_self,
                stale,
            }
        })
        .collect();
    SyncMachinesResponse {
        self_machine_id: local_state.machine_id,
        machines,
    }
}

pub fn rename_self(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
    req: &SyncMachineRenameRequest,
) -> Result<SyncMachinesResponse, SyncError> {
    check_expected_head(paths, req.expected_head.as_deref())?;
    let name = req
        .name
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .chars()
        .take(80)
        .collect::<String>();
    if name.is_empty() {
        return Err(SyncError::new(
            "invalid_machine_name",
            "Machine name must not be empty",
            "Enter a short name like `MacBook Pro`",
        ));
    }
    let mut local_state = state::load_state(paths);
    let mut machine = state::ensure_self_machine(paths, &mut local_state, local_key_fingerprint)
        .map_err(|err| SyncError::new("sync_machine_failed", err, "Check vault permissions"))?;
    machine.name = name;
    state::write_machine(&paths.vault_dir(), &machine)
        .map_err(|err| SyncError::new("sync_machine_failed", err, "Check vault permissions"))?;
    state::save_state(paths, &local_state)
        .map_err(|err| SyncError::new("sync_state_failed", err, "Check local/sync permissions"))?;
    Ok(list(paths, local_key_fingerprint))
}

fn valid_machine_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

pub fn forget(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
    machine_id: &str,
    expected_head: Option<&str>,
) -> Result<SyncMachinesResponse, SyncError> {
    check_expected_head(paths, expected_head)?;
    if !valid_machine_id(machine_id) {
        return Err(SyncError::new(
            "invalid_machine_id",
            "Invalid machine id",
            "Refresh the Sync page",
        ));
    }
    let local_state = state::load_state(paths);
    if local_state.machine_id == machine_id {
        return Err(SyncError::new(
            "cannot_forget_self",
            "You cannot forget this Mac from itself",
            "Use Stop syncing on this Mac instead",
        ));
    }
    let vault = paths.vault_dir();
    let path = state::machine_path(&vault, machine_id);
    if !path.is_file() {
        return Err(SyncError::new(
            "machine_not_found",
            format!("Machine {machine_id} was not found"),
            "Refresh the Sync page",
        ));
    }
    fs::remove_file(&path).map_err(|err| {
        SyncError::new("sync_io_failed", err.to_string(), "Check vault permissions")
    })?;
    let _ = crate::sync::trust::untrust_machine(paths, machine_id);
    Ok(list(paths, local_key_fingerprint))
}
