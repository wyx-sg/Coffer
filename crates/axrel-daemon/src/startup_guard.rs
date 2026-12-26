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
