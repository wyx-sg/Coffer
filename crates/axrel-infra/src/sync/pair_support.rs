//! Pairing request parsing, self persistence and descriptor verification helpers.

use std::fs;
use std::path::Path;

use axrel_ipc::SyncPairCode;

use crate::paths::AxrelPaths;
use crate::sync::pair_codec::{PairRequestFile, request_path, sas_code};
use crate::sync::pair_remote;
use crate::sync::state::{self, MachineFile};
use crate::sync::{SyncError, identity, trust};

pub(crate) fn read_request(vault: &Path, request_id: &str) -> Result<PairRequestFile, SyncError> {
    let path = request_path(vault, request_id).ok_or_else(|| {
        SyncError::new(
            "invalid_machine_id",
            "Invalid pairing request id",
            "Refresh the Sync page",
        )
    })?;
    match fs::read_to_string(&path) {
        Ok(raw) => serde_json::from_str::<PairRequestFile>(&raw).map_err(|err| {
            SyncError::new(
                "pair_request_invalid",
                format!("Pairing request is malformed: {err}"),
                "Ask the other Mac to create a new pairing request",
            )
        }),
        Err(_) => pair_remote::read_remote_request(vault, request_id).ok_or_else(|| {
            SyncError::new(
                "pair_request_not_found",
                format!("Pairing request {request_id} was not found"),
                "Run Sync now to fetch the latest pairing request",
            )
        }),
    }
}

pub(crate) fn ensure_self_persisted(
    paths: &AxrelPaths,
    local_state: &mut state::SyncLocalState,
    local_key_fingerprint: &str,
) -> Result<MachineFile, SyncError> {
    let before = local_state.machine_id.clone();
    let machine = identity::ensure_self_machine(paths, local_state, local_key_fingerprint)
        .map_err(|err| SyncError::new("sync_machine_failed", err, "Check vault permissions"))?;
    if local_state.machine_id != before {
        state::save_state(paths, local_state).map_err(|err| {
            SyncError::new(
                "sync_state_failed",
                err,
                "Check ~/.axrel/local/sync permissions",
            )
        })?;
    }
    Ok(machine)
}

pub(crate) fn codes_for(
    vault: &Path,
    vault_id: &str,
    self_machine: &MachineFile,
    self_pairing_pubkey: &str,
) -> Vec<SyncPairCode> {
    let mut codes = Vec::new();
    for machine in state::list_machines(vault) {
        if machine.machine_id == self_machine.machine_id
            || machine.pairing_pubkey.trim().is_empty()
            || machine.device_pubkey.trim().is_empty()
        {
            continue;
        }
        let code = sas_code(
            vault_id,
            &self_machine.machine_id,
            &self_machine.device_pubkey,
            self_pairing_pubkey,
            &machine.machine_id,
            &machine.device_pubkey,
            &machine.pairing_pubkey,
        );
        codes.push(SyncPairCode {
            machine_id: machine.machine_id,
            name: machine.name,
            code,
        });
    }
    codes.sort_by(|a, b| a.machine_id.cmp(&b.machine_id));
    codes
}

pub(crate) fn resolve_request_descriptor(
    vault: &Path,
    request_id: &str,
) -> Result<MachineFile, SyncError> {
    state::read_machine(vault, request_id)
        .or_else(|| pair_remote::read_remote_machine(vault, request_id))
        .ok_or_else(|| {
            SyncError::new(
                "pair_machine_missing",
                "The requesting machine descriptor is missing from the vault",
                "Run Sync now on both Macs and retry pairing",
            )
        })
}

pub(crate) fn verify_request_descriptor(
    vault: &Path,
    request_id: &str,
    request: &PairRequestFile,
) -> Result<(), SyncError> {
    if request.machine_id != request_id {
        return Err(SyncError::new(
            "pair_request_mismatch",
            "Pairing request id does not match its machine id",
            "Refresh the Sync page and create a new pairing request",
        ));
    }
    if request.device_pubkey.trim().is_empty() || request.pairing_pubkey.trim().is_empty() {
        return Err(SyncError::new(
            "invalid_device_pubkey",
            "Pairing request is missing device or pairing public keys",
            "Ask the other Mac to refresh its pairing request",
        ));
    }
    let descriptor = resolve_request_descriptor(vault, &request.machine_id)?;
    if descriptor.machine_id != request.machine_id
        || descriptor.device_pubkey.trim() != request.device_pubkey.trim()
        || descriptor.pairing_pubkey.trim() != request.pairing_pubkey.trim()
    {
        return Err(SyncError::new(
            "pair_request_mismatch",
            "Pairing request keys do not match the machine descriptor",
            "Ask the other Mac to create a new pairing request",
        ));
    }
    Ok(())
}

pub(crate) fn verified_sender(
    vault: &Path,
    paths: &AxrelPaths,
    from_machine: &str,
) -> Result<MachineFile, SyncError> {
    if !crate::sync::pair_codec::valid_id(from_machine) {
        return Err(SyncError::new(
            "pair_keyshare_invalid",
            "Vault keyshare sender machine id is invalid",
            "Ask the other Mac to approve pairing again",
        ));
    }
    let Some(sender) = state::read_machine(vault, from_machine) else {
        return Err(SyncError::new(
            "pair_keyshare_invalid",
            "Vault keyshare sender machine descriptor is missing",
            "Run Sync now and ask the other Mac to approve pairing again",
        ));
    };
    if sender.device_pubkey.trim().is_empty() || sender.pairing_pubkey.trim().is_empty() {
        return Err(SyncError::new(
            "pair_keyshare_invalid",
            "Vault keyshare sender descriptor is incomplete",
            "Ask the other Mac to approve pairing again",
        ));
    }
    let trusted = trust::load_machines_verified(paths)?;
    let Some(trusted_key) = trusted.get(from_machine) else {
        return Err(SyncError::new(
            "pair_keyshare_untrusted",
            format!("Machine {from_machine} is not trusted on this Mac"),
            "Approve pairing on the other Mac or refresh its machine descriptor",
        ));
    };
    if trusted_key.trim() != sender.device_pubkey.trim() {
        return Err(SyncError::new(
            "pair_keyshare_untrusted",
            format!("Machine {from_machine} device key does not match trusted.toml"),
            "Trust the updated machine descriptor before consuming the pairing keyshare",
        ));
    }
    let sealed_pairing = trust::load_pairing_keys_verified(paths)?;
    let Some(trusted_pairing_key) = sealed_pairing.get(from_machine) else {
        return Err(SyncError::new(
            "pair_keyshare_untrusted",
            format!("Machine {from_machine} pairing key is not sealed in trusted.toml"),
            "Re-pair or consume explicitly with Touch ID to pin the peer pairing key",
        ));
    };
    if trusted_pairing_key.trim() != sender.pairing_pubkey.trim() {
        return Err(SyncError::new(
            "pair_keyshare_untrusted",
            format!("Machine {from_machine} pairing key does not match trusted.toml"),
            "Inspect ~/.axrel/vault/.axrel/machines and re-pair devices",
        ));
    }
    Ok(sender)
}
