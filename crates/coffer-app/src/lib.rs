//! Application orchestration layer (use-cases & supervised task boundaries).

pub mod channel;
pub mod http_tool_policy;
pub mod install_source;
pub mod knowledge_governance;
pub mod mcp_config;
pub mod migration;
pub mod outbound_url;
pub mod preferences;
pub mod provider_projector;
pub mod secret_policy;
pub mod skill_governance;
pub mod supervisor;
pub mod sync_doctor;
pub mod tool_policy;

use coffer_domain::SecurityTier;
use coffer_ipc::StatusSnapshot;

pub trait EnvironmentPort {
    fn home_dir(&self) -> String;
    fn security_tier(&self) -> SecurityTier;
    fn daemon_reachable(&self) -> bool;
}

/// Assemble a status snapshot from the injected environment port.
#[must_use]
pub fn collect_status(env: &dyn EnvironmentPort, secret_count: usize) -> StatusSnapshot {
    StatusSnapshot {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        home_dir: env.home_dir(),
        security_tier: env.security_tier(),
        daemon_running: env.daemon_reachable(),
        secret_count,
        channel_attention: Vec::new(),
        proxy: None,
    }
}
