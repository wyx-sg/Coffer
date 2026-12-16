//! WebKit-free daemon library (included in `default-members` so `make verify-fast`
//! compiles and tests daemon logic directly in < 30s).

use coffer_app::collect_status;
use coffer_infra::HostEnvironment;
use coffer_ipc::StatusSnapshot;

/// Return the current daemon health snapshot.
#[must_use]
pub fn health_snapshot() -> StatusSnapshot {
    let env = HostEnvironment::new();
    collect_status(&env)
}
