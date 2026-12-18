//! Local trusted-machine registry (`local/sync/trusted.toml`, never synced).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::paths::CofferPaths;
use crate::sync::SyncError;
use crate::sync::identity::ssh_pubkey_fingerprint;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct TrustedFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    machines: BTreeMap<String, String>,
}

fn default_version() -> u32 {
    1
}

fn io_err(err: impl std::fmt::Display) -> SyncError {
    SyncError::new(
        "sync_trust_failed",
        err.to_string(),
        "Check permissions on ~/.coffer/local/sync",
    )
}

fn read_file(paths: &CofferPaths) -> TrustedFile {
    fs::read_to_string(paths.sync_trusted_path())
        .ok()
        .and_then(|raw| toml::from_str::<TrustedFile>(&raw).ok())
        .unwrap_or_else(|| TrustedFile {
            version: 1,
            machines: BTreeMap::new(),
        })
}

fn write_file(paths: &CofferPaths, file: &TrustedFile) -> Result<(), SyncError> {
    fs::create_dir_all(paths.sync_dir()).map_err(io_err)?;
    let text = toml::to_string_pretty(file).map_err(io_err)?;
    let path = paths.sync_trusted_path();
    let temp = path.with_extension("toml.tmp");
    fs::write(&temp, text).map_err(io_err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temp, &path).map_err(io_err)
}

#[must_use]
pub fn load_machines(paths: &CofferPaths) -> BTreeMap<String, String> {
    read_file(paths).machines
}

pub fn ensure_self(
    paths: &CofferPaths,
    machine_id: &str,
    pubkey_openssh: &str,
) -> Result<(), SyncError> {
    let mut file = read_file(paths);
    if file.machines.get(machine_id).map(String::as_str) != Some(pubkey_openssh) {
        file.machines
            .insert(machine_id.to_owned(), pubkey_openssh.to_owned());
        write_file(paths, &file)?;
    }
    Ok(())
}

pub fn trust_machine(
    paths: &CofferPaths,
    machine_id: &str,
    pubkey_openssh: &str,
) -> Result<(), SyncError> {
    let pubkey = pubkey_openssh.trim();
    if machine_id.trim().is_empty() || ssh_pubkey_fingerprint(pubkey).is_none() {
        return Err(SyncError::new(
            "invalid_device_pubkey",
            "Device public key is missing or malformed",
            "Refresh the Sync page and retry pairing",
        ));
    }
    let mut file = read_file(paths);
    if file.machines.get(machine_id).map(String::as_str) != Some(pubkey) {
        file.machines
            .insert(machine_id.to_owned(), pubkey.to_owned());
        write_file(paths, &file)?;
    }
    Ok(())
}

pub fn untrust_machine(paths: &CofferPaths, machine_id: &str) -> Result<(), SyncError> {
    let mut file = read_file(paths);
    if file.machines.remove(machine_id).is_some() {
        write_file(paths, &file)?;
    }
    Ok(())
}

/// Write an `allowed_signers` file for `git log %G?` verification.
pub fn write_allowed_signers(
    paths: &CofferPaths,
    trusted: &BTreeMap<String, String>,
    descriptors: &BTreeMap<String, super::state::MachineFile>,
) -> Result<std::path::PathBuf, SyncError> {
    let mut lines: BTreeMap<String, String> = BTreeMap::new();
    for pubkey in trusted
        .values()
        .chain(descriptors.values().map(|m| &m.device_pubkey))
    {
        let Some((key_type, key_data)) = key_pair(pubkey) else {
            continue;
        };
        let line = format!("coffer@local {key_type} {key_data}");
        lines.insert(line.clone(), line);
    }
    let path = paths.sync_dir().join("allowed_signers");
    fs::create_dir_all(paths.sync_dir()).map_err(io_err)?;
    let content = lines.into_values().collect::<Vec<_>>().join("\n");
    write_allowed_file(&path, &content)?;
    Ok(path)
}

fn key_pair(pubkey: &str) -> Option<(&str, &str)> {
    let mut parts = pubkey.split_whitespace();
    let key_type = parts.next()?;
    let key_data = parts.next()?;
    (key_type == "ssh-ed25519" && !key_data.is_empty()).then_some((key_type, key_data))
}

fn write_allowed_file(path: &Path, content: &str) -> Result<(), SyncError> {
    fs::write(path, content).map_err(io_err)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_file_roundtrips_with_mode() {
        let base = std::env::temp_dir().join(format!("coffer-trust-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let paths = CofferPaths::new(base.clone());
        let pubkey =
            "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl";
        trust_machine(&paths, "m_test", pubkey).unwrap();
        assert_eq!(
            load_machines(&paths).get("m_test").map(String::as_str),
            Some(pubkey)
        );
        untrust_machine(&paths, "m_test").unwrap();
        assert!(load_machines(&paths).is_empty());
        let _ = fs::remove_dir_all(&base);
    }
}
