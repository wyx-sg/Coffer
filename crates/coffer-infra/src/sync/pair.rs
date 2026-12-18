//! Six-digit SAS pairing, HPKE vault-key handoff and keyshare consumption.

use std::fs;
use std::path::Path;

use zeroize::Zeroizing;

use coffer_ipc::SyncPairCode;

use crate::paths::CofferPaths;
use crate::sync::pair_codec::{
    KeyshareFile, PairRequestFile, SERVER_INFO_PREFIX, VERSION, io_err, keyshare_path,
    keyshares_dir, meta, open_with, request_path, sas_code, seal_for, valid_id,
};
use crate::sync::state::{self, MachineFile};
use crate::sync::{SyncError, identity, trust};

fn read_request(vault: &Path, request_id: &str) -> Result<PairRequestFile, SyncError> {
    let path = request_path(vault, request_id).ok_or_else(|| {
        SyncError::new(
            "invalid_machine_id",
            "Invalid pairing request id",
            "Refresh the Sync page",
        )
    })?;
    let raw = fs::read_to_string(&path).map_err(|_| {
        SyncError::new(
            "pair_request_not_found",
            format!("Pairing request {request_id} was not found"),
            "Run Sync now to fetch the latest pairing request",
        )
    })?;
    serde_json::from_str::<PairRequestFile>(&raw).map_err(|err| {
        SyncError::new(
            "pair_request_invalid",
            format!("Pairing request is malformed: {err}"),
            "Ask the other Mac to create a new pairing request",
        )
    })
}

#[derive(Debug, Clone)]
pub struct PairRequestResult {
    pub request_id: String,
    pub machine_id: String,
    pub codes: Vec<SyncPairCode>,
}

pub fn request(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
) -> Result<PairRequestResult, SyncError> {
    let vault = paths.vault_dir();
    let identity = identity::ensure_identity(paths)?;
    let mut local_state = state::load_state(paths);
    let machine = identity::ensure_self_machine(paths, &mut local_state, local_key_fingerprint)
        .map_err(|err| SyncError::new("sync_machine_failed", err, "Check vault permissions"))?;
    identity::prepare_signing(paths, &vault, &machine.machine_id)?;
    let meta = meta(paths, local_key_fingerprint)?;
    let request = PairRequestFile {
        version: VERSION,
        machine_id: machine.machine_id.clone(),
        name: machine.name.clone(),
        pairing_pubkey: identity.pairing_pubkey_b64.clone(),
        vault_id: meta.vault_id.clone(),
        created_at: state::now_epoch(),
    };
    let path = request_path(&vault, &machine.machine_id).ok_or_else(|| {
        SyncError::new(
            "invalid_machine_id",
            "Invalid machine id",
            "Refresh the Sync page",
        )
    })?;
    fs::create_dir_all(keyshares_dir(&vault)).map_err(io_err)?;
    let text = serde_json::to_string_pretty(&request).map_err(io_err)?;
    fs::write(&path, text).map_err(io_err)?;
    let codes = codes_for(
        &vault,
        &meta.vault_id,
        &machine,
        &identity.pairing_pubkey_b64,
    );
    Ok(PairRequestResult {
        request_id: machine.machine_id.clone(),
        machine_id: machine.machine_id,
        codes,
    })
}

fn codes_for(
    vault: &Path,
    vault_id: &str,
    self_machine: &MachineFile,
    self_pairing_pubkey: &str,
) -> Vec<SyncPairCode> {
    let mut codes = Vec::new();
    for machine in state::list_machines(vault) {
        if machine.machine_id == self_machine.machine_id || machine.pairing_pubkey.trim().is_empty()
        {
            continue;
        }
        let code = sas_code(
            vault_id,
            &self_machine.machine_id,
            self_pairing_pubkey,
            &machine.machine_id,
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

pub fn list(
    paths: &CofferPaths,
) -> Result<(String, Vec<coffer_ipc::SyncPairRequestView>), SyncError> {
    let vault = paths.vault_dir();
    let identity = identity::ensure_identity(paths)?;
    let local_state = state::load_state(paths);
    let Some(meta) = state::read_vault_meta(&vault) else {
        return Ok((local_state.machine_id, Vec::new()));
    };
    let Ok(entries) = fs::read_dir(keyshares_dir(&vault)) else {
        return Ok((local_state.machine_id, Vec::new()));
    };
    let mut views = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(request_id) = name.strip_suffix(".request.json") else {
            continue;
        };
        let Some(request_id) = Some(request_id.to_owned()).filter(|id| valid_id(id)) else {
            continue;
        };
        if request_id == local_state.machine_id {
            continue;
        }
        let Ok(raw) = fs::read_to_string(entry.path()) else {
            continue;
        };
        let Ok(request) = serde_json::from_str::<PairRequestFile>(&raw) else {
            continue;
        };
        if request.vault_id != meta.vault_id || request.pairing_pubkey.trim().is_empty() {
            continue;
        }
        let code = sas_code(
            &meta.vault_id,
            &local_state.machine_id,
            &identity.pairing_pubkey_b64,
            &request.machine_id,
            &request.pairing_pubkey,
        );
        views.push(coffer_ipc::SyncPairRequestView {
            request_id,
            machine_id: request.machine_id,
            name: request.name,
            created_at: request.created_at,
            code,
        });
    }
    views.sort_by(|a, b| {
        a.created_at
            .cmp(&b.created_at)
            .then_with(|| a.request_id.cmp(&b.request_id))
    });
    Ok((local_state.machine_id, views))
}

#[derive(Debug, Clone)]
pub struct PairApproveResult {
    pub request_id: String,
    pub code: String,
    pub keyshare_path: String,
}

pub fn approve(
    paths: &CofferPaths,
    request_id: &str,
    master_key: &[u8; 32],
) -> Result<PairApproveResult, SyncError> {
    let vault = paths.vault_dir();
    let identity = identity::ensure_identity(paths)?;
    let mut local_state = state::load_state(paths);
    let self_machine = identity::ensure_self_machine(
        paths,
        &mut local_state,
        &coffer_domain::master_key_fingerprint(master_key),
    )
    .map_err(|err| SyncError::new("sync_machine_failed", err, "Check vault permissions"))?;
    let meta = state::read_vault_meta(&vault).ok_or_else(|| {
        SyncError::new(
            "sync_vault_meta_missing",
            "Vault metadata is missing",
            "Run Sync now to initialize the vault",
        )
    })?;
    let request = read_request(&vault, request_id)?;
    if request.vault_id != meta.vault_id {
        return Err(SyncError::new(
            "vault_id_mismatch",
            "Pairing request belongs to a different vault",
            "Refresh the Sync page and retry",
        ));
    }
    let code = sas_code(
        &meta.vault_id,
        &self_machine.machine_id,
        &identity.pairing_pubkey_b64,
        &request.machine_id,
        &request.pairing_pubkey,
    );
    let info = format!(
        "{SERVER_INFO_PREFIX}|{}|{}|{}",
        meta.vault_id, self_machine.machine_id, request.machine_id
    );
    let (encapped_key, ciphertext) =
        seal_for(&request.pairing_pubkey, master_key, info.as_bytes())?;
    let keyshare = KeyshareFile {
        version: VERSION,
        request_id: request.machine_id.clone(),
        machine_id: request.machine_id.clone(),
        vault_id: meta.vault_id,
        fingerprint: meta.key_fingerprint,
        from_machine: self_machine.machine_id.clone(),
        code: code.clone(),
        encapped_key,
        ciphertext,
    };
    let path = keyshare_path(&vault, &request.machine_id).ok_or_else(|| {
        SyncError::new(
            "invalid_machine_id",
            "Invalid machine id",
            "Refresh the Sync page",
        )
    })?;
    fs::create_dir_all(keyshares_dir(&vault)).map_err(io_err)?;
    let text = serde_json::to_string_pretty(&keyshare).map_err(io_err)?;
    fs::write(&path, text).map_err(io_err)?;
    if let Some(req_path) = request_path(&vault, &request.machine_id) {
        let _ = fs::remove_file(req_path);
    }
    if let Some(machine) = state::read_machine(&vault, &request.machine_id)
        && !machine.device_pubkey.trim().is_empty()
    {
        trust::trust_machine(paths, &request.machine_id, &machine.device_pubkey)?;
    }
    Ok(PairApproveResult {
        request_id: request.machine_id,
        code,
        keyshare_path: path.display().to_string(),
    })
}

pub type ConsumedKey = (Zeroizing<[u8; 32]>, String);

/// Check for a keyshare addressed to this Mac and decrypt it.
pub fn consume_own_keyshare(
    paths: &CofferPaths,
    local_key_fingerprint: &str,
) -> Result<Option<ConsumedKey>, SyncError> {
    let vault = paths.vault_dir();
    let identity = identity::ensure_identity(paths)?;
    let local_state = state::load_state(paths);
    if !valid_id(&local_state.machine_id) {
        return Ok(None);
    }
    let Some(path) = keyshare_path(&vault, &local_state.machine_id) else {
        return Ok(None);
    };
    if !path.is_file() {
        return Ok(None);
    }
    let raw = fs::read_to_string(&path).map_err(io_err)?;
    let keyshare: KeyshareFile = serde_json::from_str(&raw).map_err(|err| {
        SyncError::new(
            "pair_keyshare_invalid",
            format!("Vault keyshare is malformed: {err}"),
            "Ask the other Mac to approve pairing again",
        )
    })?;
    let meta = meta(paths, local_key_fingerprint)?;
    if keyshare.machine_id != local_state.machine_id {
        return Err(SyncError::new(
            "pair_keyshare_mismatch",
            "Vault keyshare is addressed to a different machine",
            "Refresh the Sync page",
        ));
    }
    if keyshare.vault_id != meta.vault_id {
        return Err(SyncError::new(
            "vault_id_mismatch",
            "Vault keyshare belongs to a different vault",
            "Refresh the Sync page",
        ));
    }
    let info = format!(
        "{SERVER_INFO_PREFIX}|{}|{}|{}",
        keyshare.vault_id, keyshare.from_machine, keyshare.machine_id
    );
    let key = open_with(
        identity.seed_bytes(),
        &keyshare.encapped_key,
        &keyshare.ciphertext,
        info.as_bytes(),
    )?;
    let fingerprint = coffer_domain::master_key_fingerprint(&*key);
    if fingerprint != meta.key_fingerprint || keyshare.fingerprint != meta.key_fingerprint {
        return Err(SyncError::new(
            "pair_key_fingerprint_mismatch",
            "Keyshare fingerprint does not match this vault",
            "Ask the other Mac to approve pairing again",
        ));
    }
    Ok(Some((key, fingerprint)))
}

/// Remove this Mac's consumed keyshare and any stale local request file.
pub fn cleanup_own_files(paths: &CofferPaths) -> Result<bool, SyncError> {
    let vault = paths.vault_dir();
    let local_state = state::load_state(paths);
    let mut removed = false;
    if let Some(path) = keyshare_path(&vault, &local_state.machine_id)
        && path.is_file()
    {
        fs::remove_file(&path).map_err(io_err)?;
        removed = true;
    }
    if let Some(path) = request_path(&vault, &local_state.machine_id)
        && path.is_file()
    {
        fs::remove_file(&path).map_err(io_err)?;
        removed = true;
    }
    Ok(removed)
}
