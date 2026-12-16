//! Application orchestration layer (use-cases & supervised task boundaries).

use coffer_domain::SecurityTier;
use coffer_ipc::StatusSnapshot;

pub trait EnvironmentPort {
    fn home_dir(&self) -> String;
    fn security_tier(&self) -> SecurityTier;
    fn daemon_reachable(&self) -> bool;
}

/// Assemble a status snapshot from the injected environment port.
#[must_use]
pub fn collect_status(env: &dyn EnvironmentPort) -> StatusSnapshot {
    StatusSnapshot {
        version: env!("CARGO_PKG_VERSION"),
        home_dir: env.home_dir(),
        security_tier: env.security_tier(),
        daemon_running: env.daemon_reachable(),
    }
}
