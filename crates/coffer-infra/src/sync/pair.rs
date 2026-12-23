//! Six-digit SAS pairing requests and HPKE vault-key handoff approval.

use std::collections::BTreeSet;
use std::fs;

use coffer_ipc::SyncPairCode;

use crate::paths::CofferPaths;
use crate::sync::pair_codec::{
    KeyshareFile, PairRequestFile, VERSION, io_err, keyshare_path, keyshares_dir, meta, pair_aad,
    request_path, sas_code, seal_for, valid_id,
};
use crate::sync::pair_remote;
use crate::sync::pair_support::{
    codes_for, ensure_self_persisted, read_request, resolve_request_descriptor,
    verify_request_descriptor,
};
use crate::sync::state;
use crate::sync::{SyncError, identity, trust};

pub use crate::sync::pair_consume::{
    ConsumedKey, cleanup_own_files, consume_own_keyshare, consume_own_keyshare_explicit,
};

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
    let machine = ensure_self_persisted(paths, &mut local_state, local_key_fingerprint)?;
    identity::prepare_signing(paths, &vault, &machine.machine_id)?;
    let meta = meta(paths, local_key_fingerprint)?;
    let request = PairRequestFile {
        version: VERSION,
        machine_id: machine.machine_id.clone(),
        name: machine.name.clone(),
        device_pubkey: machine.device_pubkey.clone(),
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

pub fn list(
    paths: &CofferPaths,
) -> Result<(String, Vec<coffer_ipc::SyncPairRequestView>), SyncError> {
    let vault = paths.vault_dir();
    let identity = identity::ensure_identity(paths)?;
    let local_state = state::load_state(paths);
    let Some(meta) = state::read_vault_meta(&vault) else {
        return Ok((local_state.machine_id, Vec::new()));
    };
    let trusted = trust::load_machines(paths);
    let mut views = Vec::new();
    let mut seen = BTreeSet::new();
    if let Ok(entries) = fs::read_dir(keyshares_dir(&vault)) {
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
            if request.machine_id != request_id
                || request.vault_id != meta.vault_id
                || request.pairing_pubkey.trim().is_empty()
                || request.device_pubkey.trim().is_empty()
            {
                continue;
            }
            let code = sas_code(
                &meta.vault_id,
                &local_state.machine_id,
                &identity.pubkey_openssh,
                &identity.pairing_pubkey_b64,
                &request.machine_id,
                &request.device_pubkey,
                &request.pairing_pubkey,
            );
            seen.insert(request_id.clone());
            views.push(coffer_ipc::SyncPairRequestView {
                request_id,
                machine_id: request.machine_id,
                name: request.name,
                created_at: request.created_at,
                code,
            });
        }
    }
    for request in pair_remote::list_remote_requests(&vault) {
        let request_id = request.machine_id.clone();
        if !valid_id(&request_id)
            || request_id == local_state.machine_id
            || seen.contains(&request_id)
            || trusted.contains_key(&request_id)
            || keyshare_path(&vault, &request_id).is_some_and(|path| path.is_file())
            || request.vault_id != meta.vault_id
            || request.pairing_pubkey.trim().is_empty()
            || request.device_pubkey.trim().is_empty()
        {
            continue;
        }
        let code = sas_code(
            &meta.vault_id,
            &local_state.machine_id,
            &identity.pubkey_openssh,
            &identity.pairing_pubkey_b64,
            &request.machine_id,
            &request.device_pubkey,
            &request.pairing_pubkey,
        );
        seen.insert(request_id.clone());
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
    let self_machine = ensure_self_persisted(
        paths,
        &mut local_state,
        &coffer_domain::master_key_fingerprint(master_key),
    )?;
    let meta = state::read_vault_meta(&vault).ok_or_else(|| {
        SyncError::new(
            "sync_vault_meta_missing",
            "Vault metadata is missing",
            "Run Sync now to initialize the vault",
        )
    })?;
    let request = read_request(&vault, request_id)?;
    verify_request_descriptor(&vault, request_id, &request)?;
    let descriptor = resolve_request_descriptor(&vault, &request.machine_id)?;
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
        &self_machine.device_pubkey,
        &identity.pairing_pubkey_b64,
        &request.machine_id,
        &request.device_pubkey,
        &request.pairing_pubkey,
    );
    let info = pair_aad(
        &meta.vault_id,
        &self_machine.machine_id,
        &self_machine.device_pubkey,
        &identity.pairing_pubkey_b64,
        &request.machine_id,
        &request.device_pubkey,
        &request.pairing_pubkey,
    );
    let (encapped_key, ciphertext) = seal_for(
        identity.pairing_seed_bytes(),
        &request.pairing_pubkey,
        master_key,
        &info,
    )?;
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
    trust::trust_machine(paths, &request.machine_id, &descriptor.device_pubkey)?;
    remove_local_request(paths, &request.machine_id)?;
    Ok(PairApproveResult {
        request_id: request.machine_id,
        code,
        keyshare_path: path.display().to_string(),
    })
}

/// Remove a pairing request file from the local worktree if it exists.
pub fn remove_local_request(paths: &CofferPaths, request_id: &str) -> Result<bool, SyncError> {
    let vault = paths.vault_dir();
    let Some(path) = request_path(&vault, request_id) else {
        return Ok(false);
    };
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return Ok(false);
    };
    if !metadata.file_type().is_file() {
        return Ok(false);
    }
    fs::remove_file(&path).map_err(io_err)?;
    Ok(true)
}

/// Check that every trusted peer Mac (other than self) has a valid `pairing_pubkey`
/// so rotating the master key can re-seal HPKE keyshares instead of locking them out.
pub fn missing_pairing_pubkeys_for_trusted_peers(paths: &CofferPaths) -> Vec<String> {
    let vault = paths.vault_dir();
    let local_state = state::load_state(paths);
    let trusted = trust::load_machines(paths);
    let mut missing = Vec::new();
    for peer_id in trusted.keys() {
        if peer_id == &local_state.machine_id {
            continue;
        }
        let has_key = state::read_machine(&vault, peer_id)
            .is_some_and(|m| !m.pairing_pubkey.trim().is_empty());
        if !has_key {
            missing.push(peer_id.clone());
        }
    }
    missing.sort();
    missing
}

/// After rotating the vault master key, seal new Auth-mode HPKE keyshares for every
/// trusted peer Mac that advertises a `pairing_pubkey` in `.coffer/machines/<id>.toml`.
pub fn reseal_keyshares_for_trusted_peers(
    paths: &CofferPaths,
    new_key: &[u8; 32],
) -> Result<usize, SyncError> {
    let vault = paths.vault_dir();
    let Some(meta) = state::read_vault_meta(&vault) else {
        return Ok(0);
    };
    let identity = identity::ensure_identity(paths)?;
    let mut local_state = state::load_state(paths);
    let self_machine = ensure_self_persisted(
        paths,
        &mut local_state,
        &coffer_domain::master_key_fingerprint(new_key),
    )?;
    let trusted = trust::load_machines(paths);
    let mut sealed = 0usize;
    for (peer_id, trusted_pubkey) in trusted {
        if peer_id == self_machine.machine_id || !valid_id(&peer_id) {
            continue;
        }
        let Some(peer) = state::read_machine(&vault, &peer_id) else {
            continue;
        };
        if peer.pairing_pubkey.trim().is_empty() {
            continue;
        }
        let device_pubkey = if peer.device_pubkey.trim().is_empty() {
            trusted_pubkey
        } else {
            peer.device_pubkey
        };
        let code = sas_code(
            &meta.vault_id,
            &self_machine.machine_id,
            &self_machine.device_pubkey,
            &identity.pairing_pubkey_b64,
            &peer_id,
            &device_pubkey,
            &peer.pairing_pubkey,
        );
        let info = pair_aad(
            &meta.vault_id,
            &self_machine.machine_id,
            &self_machine.device_pubkey,
            &identity.pairing_pubkey_b64,
            &peer_id,
            &device_pubkey,
            &peer.pairing_pubkey,
        );
        let (encapped_key, ciphertext) = seal_for(
            identity.pairing_seed_bytes(),
            &peer.pairing_pubkey,
            new_key,
            &info,
        )?;
        let keyshare = KeyshareFile {
            version: VERSION,
            request_id: peer_id.clone(),
            machine_id: peer_id.clone(),
            vault_id: meta.vault_id.clone(),
            fingerprint: meta.key_fingerprint.clone(),
            from_machine: self_machine.machine_id.clone(),
            code,
            encapped_key,
            ciphertext,
        };
        let Some(path) = keyshare_path(&vault, &peer_id) else {
            continue;
        };
        fs::create_dir_all(keyshares_dir(&vault)).map_err(io_err)?;
        let text = serde_json::to_string_pretty(&keyshare).map_err(io_err)?;
        fs::write(&path, text).map_err(io_err)?;
        sealed += 1;
    }
    Ok(sealed)
}
