//! Infrastructure adapters (filesystem, OS security tier, SQLite single-writer, Git CLI,
//! secrets, tools, zero-copy proxy, non-invasive reconciler, and channels).
//! Only `axrel-infra` (and `axrel-desktop`) may contain `#[cfg(target_os = ...)]`.
//!
//! When built with `default-features = false` (used by `axrel-proxy`), only the slim
//! zero-SQLite proxy-core modules are compiled.

pub mod env_hardening;
pub mod outbound_dns;
pub mod parent_death;
pub mod proxy;
mod proxy_headers;
pub mod proxy_protocol;

#[cfg(feature = "full")]
pub mod agent_config_io;
#[cfg(feature = "full")]
pub mod agent_manifest;
#[cfg(feature = "full")]
pub mod agent_mcp_inject;
#[cfg(feature = "full")]
pub mod agent_mcp_scan;
#[cfg(feature = "full")]
pub mod agent_runner;
#[cfg(feature = "full")]
mod agent_status;
#[cfg(feature = "full")]
pub mod agent_sync;
#[cfg(feature = "full")]
pub mod axrel_guide;
#[cfg(feature = "full")]
pub mod bindings_store;
#[cfg(feature = "full")]
pub mod channel_bridge;
#[cfg(feature = "full")]
pub mod channel_engine;
#[cfg(feature = "full")]
pub mod channel_store;
#[cfg(feature = "full")]
pub mod channel_telegram;
#[cfg(feature = "full")]
pub mod channels;
#[cfg(feature = "full")]
pub mod experiments;
#[cfg(feature = "full")]
pub mod fs_atomic;
#[cfg(feature = "full")]
pub mod global_delivery;
#[cfg(feature = "full")]
pub mod global_hosts;
#[cfg(feature = "full")]
pub mod http_tools;
#[cfg(feature = "full")]
pub mod instance_lock;
#[cfg(feature = "full")]
pub mod kb_asset;
#[cfg(feature = "full")]
mod kb_doc_detail;
#[cfg(feature = "full")]
pub mod kb_docs;
#[cfg(feature = "full")]
pub mod kb_index;
#[cfg(feature = "full")]
mod kb_index_search;
#[cfg(feature = "full")]
pub mod kb_lint;
#[cfg(feature = "full")]
mod kb_lint_page;
#[cfg(feature = "full")]
pub mod kb_migrate;
#[cfg(feature = "full")]
pub mod kb_mutations;
#[cfg(feature = "full")]
pub mod kb_store;
#[cfg(feature = "full")]
pub mod kb_summary;
#[cfg(feature = "full")]
pub mod kb_trash;
#[cfg(feature = "full")]
pub mod kb_watch;
#[cfg(feature = "full")]
pub mod launch_agent;
#[cfg(feature = "full")]
pub mod logging;
#[cfg(feature = "full")]
mod logging_read;
#[cfg(feature = "full")]
pub mod master_key;
#[cfg(feature = "full")]
pub mod mcp_client;
#[cfg(feature = "full")]
pub mod mcp_config;
#[cfg(feature = "full")]
pub mod mcp_http;
#[cfg(feature = "full")]
pub mod mcp_http_pool;
#[cfg(feature = "full")]
mod mcp_tool_parse;
#[cfg(feature = "full")]
pub mod migrate_v1;
#[cfg(feature = "full")]
pub mod migrate_v1_channels;
#[cfg(feature = "full")]
pub mod migrate_v1_copy;
#[cfg(feature = "full")]
pub mod migrate_v1_fernet;
#[cfg(feature = "full")]
pub mod migrate_v1_http_api;
#[cfg(feature = "full")]
pub mod migrate_v1_inputs;
#[cfg(feature = "full")]
pub mod migrate_v1_legacy_threads;
#[cfg(feature = "full")]
pub mod migrate_v1_provider_mcp;
#[cfg(feature = "full")]
pub mod migrate_v1_reach;
#[cfg(feature = "full")]
pub mod migrate_v1_runsdb;
#[cfg(feature = "full")]
pub mod migrate_v1_threads;
#[cfg(feature = "full")]
pub mod migrate_v1_types;
#[cfg(feature = "full")]
pub mod migrate_v1_write;
#[cfg(feature = "full")]
pub mod os_open;
#[cfg(feature = "full")]
pub mod pairing_key;
#[cfg(feature = "full")]
pub mod paths;
#[cfg(feature = "full")]
pub mod platform_security;
#[cfg(feature = "full")]
pub mod policy_store;
#[cfg(feature = "full")]
pub mod preferences;
#[cfg(feature = "full")]
pub mod provider_health;
#[cfg(feature = "full")]
pub mod provider_projector;
#[cfg(feature = "full")]
mod provider_projector_hosts;
#[cfg(feature = "full")]
pub mod providers;
#[cfg(feature = "full")]
pub mod proxy_supervisor;
#[cfg(feature = "full")]
pub mod proxy_tokens;
#[cfg(feature = "full")]
pub mod reconciler;
#[cfg(feature = "full")]
pub mod secret_meta;
#[cfg(feature = "full")]
pub mod secret_store;
#[cfg(feature = "full")]
pub mod skill_adopt;
#[cfg(feature = "full")]
pub mod skill_archive;
#[cfg(feature = "full")]
pub mod skill_check;
#[cfg(feature = "full")]
pub mod skill_config;
#[cfg(feature = "full")]
pub mod skill_drift;
#[cfg(feature = "full")]
mod skill_git_fetch;
#[cfg(feature = "full")]
pub mod skill_history;
#[cfg(feature = "full")]
pub mod skill_import;
#[cfg(feature = "full")]
pub mod sqlite;
#[cfg(feature = "full")]
pub mod sqlite_approvals;
#[cfg(feature = "full")]
mod sqlite_approvals_api;
#[cfg(feature = "full")]
pub mod sqlite_backup;
#[cfg(feature = "full")]
mod sqlite_channel_queries;
#[cfg(feature = "full")]
mod sqlite_channels;
#[cfg(feature = "full")]
mod sqlite_migrate;
#[cfg(feature = "full")]
mod sqlite_queries;
#[cfg(feature = "full")]
pub mod sqlite_sync_rounds;
#[cfg(feature = "full")]
mod sqlite_writer;
#[cfg(feature = "full")]
pub mod sync;
#[cfg(feature = "full")]
pub mod tool_catalog;
#[cfg(feature = "full")]
pub mod tool_output;
#[cfg(feature = "full")]
pub mod trace_context;
#[cfg(feature = "full")]
pub mod uds_auth;
#[cfg(feature = "full")]
pub mod uninstall;
#[cfg(feature = "full")]
pub mod v1_layout;
#[cfg(feature = "full")]
pub mod vault_git;

#[cfg(all(target_os = "macos", feature = "macos-privileged"))]
pub mod macos_keychain;
#[cfg(all(target_os = "macos", feature = "macos-privileged"))]
pub mod macos_native;
#[cfg(all(target_os = "macos", feature = "macos-privileged"))]
pub mod macos_touchid;

#[cfg(feature = "full")]
use axrel_app::EnvironmentPort;
#[cfg(feature = "full")]
use axrel_domain::SecurityTier;
#[cfg(feature = "full")]
pub use paths::{AxrelPaths, default_axrel_home};

/// Detect the honest active security tier for the macOS host.
#[cfg(feature = "full")]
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
    #[cfg(not(target_os = "macos"))]
    {
        SecurityTier::HeadlessPassphrase
    }
}

#[cfg(feature = "full")]
pub struct HostEnvironment {
    paths: AxrelPaths,
}

#[cfg(feature = "full")]
impl HostEnvironment {
    #[must_use]
    pub fn new() -> Self {
        Self {
            paths: AxrelPaths::default_for_build(),
        }
    }

    #[must_use]
    pub fn from_paths(paths: AxrelPaths) -> Self {
        Self { paths }
    }

    #[must_use]
    pub fn paths(&self) -> &AxrelPaths {
        &self.paths
    }
}

#[cfg(feature = "full")]
impl Default for HostEnvironment {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(feature = "full")]
impl EnvironmentPort for HostEnvironment {
    fn home_dir(&self) -> String {
        self.paths.home().display().to_string()
    }

    fn security_tier(&self) -> SecurityTier {
        detect_security_tier()
    }

    fn daemon_reachable(&self) -> bool {
        self.paths.agent_sock().exists()
            || self.paths.admin_sock().exists()
            || self.paths.daemon_sock().exists()
    }
}
