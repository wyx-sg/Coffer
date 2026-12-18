//! Daemon startup guards: v1 layout protection and single-instance locking.

use coffer_infra::CofferPaths;

use crate::DaemonError;

pub(crate) fn acquire(paths: &CofferPaths) -> Result<std::fs::File, DaemonError> {
    guard_v1_layout(paths)?;
    coffer_infra::instance_lock::acquire_daemon_lock(paths).map_err(|err| match err {
        coffer_infra::instance_lock::LockError::AlreadyRunning => {
            DaemonError::AlreadyRunning(paths.home().to_path_buf())
        }
        coffer_infra::instance_lock::LockError::Io(err) => DaemonError::Io(err),
    })
}

fn guard_v1_layout(paths: &CofferPaths) -> Result<(), DaemonError> {
    if let Some(detail) = coffer_infra::v1_layout::detect_v1_layout(paths) {
        return Err(DaemonError::V1LayoutDetected(detail));
    }
    Ok(())
}
