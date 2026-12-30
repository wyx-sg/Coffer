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

/// Detect whether this Axrel home already has persisted machine-local daemon state
/// before `RunsDb::open` creates `runs.db`. Used to fail closed if both
/// `tools.sealed.json` and `.tools-policy.init` were deleted before restart,
/// while still allowing a fresh first boot over a pre-populated `vault/`.
#[must_use]
pub(crate) fn existing_install_detected(paths: &AxrelPaths) -> bool {
    paths.runs_db().exists()
        || paths.policy_dir().join("bindings.sealed.json").exists()
        || paths.policy_dir().join("approvals.sealed.json").exists()
        || paths.local_dir().join("proxy-tokens.json").exists()
}
