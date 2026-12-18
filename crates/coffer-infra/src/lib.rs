//! Infrastructure adapters (filesystem, OS security tier, SQLite single-writer, Git CLI,
//! secrets, tools, zero-copy proxy, non-invasive reconciler, and channels).
//! Only `coffer-infra` (and `coffer-desktop`) may contain `#[cfg(target_os = ...)]`.

pub mod agent_config_io;
pub mod agent_manifest;
pub mod agent_mcp_inject;
pub mod agent_mcp_scan;
pub mod agent_runner;
mod agent_status;
pub mod agent_sync;
pub mod binding_targets;
pub mod bindings_store;
pub mod channel_bridge;
pub mod channel_engine;
pub mod channel_store;
pub mod channel_telegram;
pub mod channels;
pub mod coffer_guide;
pub mod env_hardening;
pub mod experiments;
pub mod global_delivery;
pub mod global_hosts;
pub mod http_tools;
pub mod instance_lock;
mod kb_doc_detail;
pub mod kb_docs;
pub mod kb_index;
mod kb_index_search;
pub mod kb_lint;
mod kb_lint_page;
pub mod kb_migrate;
pub mod kb_mutations;
pub mod kb_store;
pub mod kb_summary;
pub mod kb_trash;
pub mod launch_agent;
pub mod logging;
pub mod master_key;
pub mod mcp_client;
pub mod mcp_config;
pub mod mcp_http;
pub mod mcp_http_pool;
mod mcp_tool_parse;
pub mod migrate_v1;
pub mod migrate_v1_channels;
pub mod migrate_v1_copy;
pub mod migrate_v1_fernet;
pub mod migrate_v1_http_api;
pub mod migrate_v1_inputs;
pub mod migrate_v1_legacy_threads;
pub mod migrate_v1_provider_mcp;
pub mod migrate_v1_reach;
pub mod migrate_v1_runsdb;
pub mod migrate_v1_threads;
pub mod migrate_v1_types;
pub mod migrate_v1_write;
pub mod os_open;
pub mod parent_death;
pub mod paths;
pub mod platform_security;
pub mod policy_store;
pub mod preferences;
pub mod provider_health;
pub mod provider_projector;
mod provider_projector_hosts;
pub mod providers;
pub mod proxy;
mod proxy_headers;
pub mod proxy_protocol;
pub mod proxy_supervisor;
pub mod proxy_tokens;
pub mod reconciler;
pub mod secret_meta;
pub mod secret_store;
pub mod skill_adopt;
pub mod skill_archive;
pub mod skill_check;
pub mod skill_config;
pub mod skill_drift;
mod skill_git_fetch;
pub mod skill_history;
pub mod skill_import;
pub mod sqlite;
pub mod sqlite_approvals;
mod sqlite_approvals_api;
pub mod sqlite_backup;
mod sqlite_channel_queries;
mod sqlite_channels;
mod sqlite_migrate;
mod sqlite_queries;
pub mod sqlite_sync_rounds;
mod sqlite_writer;
pub mod sync;
pub mod tool_catalog;
pub mod trace_context;
pub mod uds_auth;
pub mod uninstall;
pub mod v1_layout;
pub mod vault_git;

#[cfg(all(target_os = "macos", feature = "macos-privileged"))]
pub mod macos_keychain;
#[cfg(all(target_os = "macos", feature = "macos-privileged"))]
pub mod macos_native;
#[cfg(all(target_os = "macos", feature = "macos-privileged"))]
pub mod macos_touchid;

use coffer_app::EnvironmentPort;
use coffer_domain::SecurityTier;
pub use paths::{CofferPaths, default_coffer_home};

/// Detect the honest active security tier for the host platform.
#[must_use]
pub fn detect_security_tier() -> SecurityTier {
    #[cfg(target_os = "macos")]
    {
        if uds_auth::signed_peer_verification_available() {
            SecurityTier::MacosHardened
        } else {
            SecurityTier::HeadlessPassphrase
        }
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some() {
            SecurityTier::LinuxSecretService
        } else {
            SecurityTier::HeadlessPassphrase
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        SecurityTier::HeadlessPassphrase
    }
}

pub struct HostEnvironment {
    paths: CofferPaths,
}

impl HostEnvironment {
    #[must_use]
    pub fn new() -> Self {
        Self {
            paths: CofferPaths::default_for_build(),
        }
    }

    #[must_use]
    pub fn from_paths(paths: CofferPaths) -> Self {
        Self { paths }
    }

    #[must_use]
    pub fn paths(&self) -> &CofferPaths {
        &self.paths
    }
}

impl Default for HostEnvironment {
    fn default() -> Self {
        Self::new()
    }
}

impl EnvironmentPort for HostEnvironment {
    fn home_dir(&self) -> String {
        self.paths.home().display().to_string()
    }

    fn security_tier(&self) -> SecurityTier {
        detect_security_tier()
    }

    fn daemon_reachable(&self) -> bool {
        self.paths.daemon_sock().exists()
    }
}
