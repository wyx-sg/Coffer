//! Daemon startup guards: v1 layout protection and single-instance locking.

use axrel_infra::AxrelPaths;

use crate::DaemonError;

pub(crate) fn acquire(paths: &AxrelPaths) -> Result<std::fs::File, DaemonError> {
    guard_v1_layout(paths)?;
    axrel_infra::instance_lock::acquire_daemon_lock(paths).map_err(|err| match err {
        axrel_infra::instance_lock::LockError::AlreadyRunning => {
            DaemonError::AlreadyRunning(paths.home().to_path_buf())
        }
        axrel_infra::instance_lock::LockError::Io(err) => DaemonError::Io(err),
    })
}

fn guard_v1_layout(paths: &AxrelPaths) -> Result<(), DaemonError> {
    if let Some(detail) = axrel_infra::v1_layout::detect_v1_layout(paths) {
        return Err(DaemonError::V1LayoutDetected(detail));
    }
    Ok(())
}

/// Detect whether this Axrel home already has daemon-generated machine-local state
/// before `RunsDb::open` creates `runs.db`. Used to fail closed if both
/// `tools.sealed.json` and `.tools-policy.init` were deleted before restart,
/// while still allowing a fresh first boot over pre-populated config/vault files.
#[must_use]
pub(crate) fn existing_install_detected(paths: &AxrelPaths) -> bool {
    let local = paths.local_dir();
    let policy = paths.policy_dir();
    let sync = paths.sync_dir();
    let has_encrypted_secrets = std::fs::read_dir(paths.secrets_dir()).is_ok_and(|mut entries| {
        entries.any(|e| {
            e.ok()
                .and_then(|entry| entry.file_name().into_string().ok())
                .is_some_and(|name| name.ends_with(".enc"))
        })
    });
    paths.runs_db().exists()
        || has_encrypted_secrets
        || paths.vault_dir().join(".axrel").join("vault.toml").exists()
        || policy.join("bindings.sealed.json").exists()
        || policy.join("approvals.sealed.json").exists()
        || local.join("proxy-tokens.json").exists()
        || local.join("agent-providers.json").exists()
        || local.join("kb-index.db").exists()
        || sync.join("state.toml").exists()
        || sync.join("device.seed").exists()
        || sync.join("trusted.toml").exists()
        || sync.join("trusted.mac").exists()
}
