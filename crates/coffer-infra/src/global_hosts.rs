//! Global instructions delivery status per host plus lazy inline-copy refresh.

use std::fs;
use std::path::Path;

use coffer_domain::global_block::GlobalDeliveryMode;
use coffer_ipc::{GlobalHostDelivery, GlobalMdStatus};

use crate::agent_config_io::ConfigFileStore;
use crate::agent_manifest::{HOST_MANIFESTS, HostManifest};
use crate::global_delivery::{global_md_status, inspect_host_global, sync_host_global};
use crate::paths::CofferPaths;
use crate::skill_config::is_agent_enabled;

fn mode_name(mode: GlobalDeliveryMode) -> &'static str {
    match mode {
        GlobalDeliveryMode::Reference => "reference",
        GlobalDeliveryMode::InlineCopy => "inline_copy",
        GlobalDeliveryMode::Unsupported => "unsupported",
    }
}

fn host_reason(manifest: &HostManifest, status: &str) -> Option<String> {
    if manifest.global_mode == GlobalDeliveryMode::Unsupported {
        return Some(format!(
            "{} does not support global instruction files",
            manifest.display_name
        ));
    }
    match status {
        "malformed" => Some("Managed global markers are damaged; repair manually".to_owned()),
        "outdated" => Some("global.md changed or host file was edited; sync to agents".to_owned()),
        "missing" => Some("Managed global block is not present in the host file".to_owned()),
        _ => None,
    }
}

/// Global instructions status with per-host delivery mode/status.
#[must_use]
pub fn global_status_with_hosts(paths: &CofferPaths, user_home: &Path) -> GlobalMdStatus {
    let mut status = global_md_status(paths);
    let hosts = HOST_MANIFESTS
        .iter()
        .map(|manifest| {
            let (host_status, target_path) = inspect_host_global(paths, user_home, manifest);
            GlobalHostDelivery {
                id: manifest.id.to_owned(),
                display_name: manifest.display_name.to_owned(),
                installed: manifest.is_installed(user_home),
                enabled: is_agent_enabled(&paths.local_dir(), manifest.id),
                mode: mode_name(manifest.global_mode).to_owned(),
                reason: host_reason(manifest, &host_status),
                status: host_status,
                target_path,
            }
        })
        .collect();
    status.hosts = hosts;
    status
}

fn delivery_state_path(paths: &CofferPaths) -> std::path::PathBuf {
    paths.local_dir().join("global-delivery.json")
}

fn read_delivered_mtime_ns(paths: &CofferPaths) -> Option<u128> {
    let raw = fs::read_to_string(delivery_state_path(paths)).ok()?;
    let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
    value
        .get("mtime_ns")
        .and_then(|v| v.as_u64())
        .map(u128::from)
}

fn write_delivered_mtime_ns(paths: &CofferPaths, mtime_ns: u128) {
    let path = delivery_state_path(paths);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let value = serde_json::json!({ "mtime_ns": u64::try_from(mtime_ns).unwrap_or(u64::MAX) });
    let _ = fs::write(path, value.to_string());
}

/// Re-deliver inline copies on the first read after `global.md` changed.
/// Returns human-readable warnings for hosts that could not be refreshed.
pub fn auto_redeliver_inline(paths: &CofferPaths, user_home: &Path) -> Vec<String> {
    let global_path = paths.vault_dir().join("instructions").join("global.md");
    let Ok(meta) = fs::metadata(&global_path) else {
        return Vec::new();
    };
    let Ok(modified) = meta.modified() else {
        return Vec::new();
    };
    let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) else {
        return Vec::new();
    };
    let mtime_ns = duration.as_nanos();
    if read_delivered_mtime_ns(paths).is_some_and(|stored| stored == mtime_ns) {
        return Vec::new();
    }
    let store = ConfigFileStore::new(paths.local_dir().join("config-backups"));
    let mut warnings = Vec::new();
    let mut had_failure = false;
    for manifest in HOST_MANIFESTS {
        if manifest.global_mode != GlobalDeliveryMode::InlineCopy
            || !manifest.is_installed(user_home)
            || !is_agent_enabled(&paths.local_dir(), manifest.id)
        {
            continue;
        }
        match sync_host_global(paths, user_home, manifest, &store, false) {
            Ok(outcome) => {
                if outcome.status == "malformed" {
                    had_failure = true;
                    if let Some(warning) = outcome.warning {
                        warnings.push(format!("{}: {warning}", manifest.display_name));
                    }
                }
            }
            Err(err) => {
                had_failure = true;
                warnings.push(format!("{}: {err}", manifest.display_name));
            }
        }
    }
    if !had_failure {
        write_delivered_mtime_ns(paths, mtime_ns);
    }
    warnings
}

/// Create-only `vault/instructions/global.md` skeleton.
pub fn init_global_md(paths: &CofferPaths) -> Result<(bool, String), String> {
    let dir = paths.vault_dir().join("instructions");
    let path = dir.join("global.md");
    if path.exists() {
        return Ok((false, path.display().to_string()));
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let content = "# Global instructions\n\nAdd short always-loaded rules for every agent here (keep under 80 lines).\n";
    fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok((true, path.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_status_lists_five_hosts_and_init_is_create_only() {
        let base = std::env::temp_dir().join(format!(
            "coffer-global-hosts-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&base);
        let user_home = base.join("home");
        let paths = CofferPaths::new(user_home.join(".coffer-v2"));
        fs::create_dir_all(paths.vault_dir()).unwrap();
        let status = global_status_with_hosts(&paths, &user_home);
        assert_eq!(status.hosts.len(), 5);
        assert!(
            status
                .hosts
                .iter()
                .any(|h| h.id == "cursor" && h.status == "unsupported")
        );
        let (created, _) = init_global_md(&paths).unwrap();
        assert!(created);
        let (created_again, _) = init_global_md(&paths).unwrap();
        assert!(!created_again);
        let _ = fs::remove_dir_all(&base);
    }
}
