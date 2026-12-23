//! WebKit-free HTTP/1.1 + SSE over Unix Domain Socket daemon library.

mod agent_mcp_adopt;
mod agents_routes;
mod approval_handlers;
mod approval_service;
mod approvals;
mod channel_config_handlers;
mod channel_handlers;
mod core_handlers;
mod doctor;
mod kb_routes;
mod knowledge_admin;
mod knowledge_asset;
mod knowledge_watch;
mod mcp_extras;
mod mcp_invocation;
mod mcp_providers;
mod notifications;
mod ops_routes;
mod preferences_routes;
mod presence;
mod provider_ext;
mod provider_reconcile;
mod providers;
mod proxy_runtime;
mod router;
mod router_groups;
mod router_guard;
mod routes;
mod secret_admin;
mod secret_bindings;
mod secret_ext;
mod secret_resolve;
mod skills_routes;
mod startup_guard;
mod sync_admin_handlers;
mod sync_config_handlers;
mod sync_conflict_handlers;
mod sync_doctor;
mod sync_handlers;
mod sync_pair_handlers;
mod sync_scheduler;
mod tool_catalog_handlers;
mod tool_errors;
mod tool_exec;
mod tool_exec_mcp;
mod tool_policy_handlers;
mod tool_reach;
mod tools;
mod tools_builtins;
mod trace_layer;
mod vault_content;
mod wake_watch;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use coffer_app::{channel::tools::TurnRegistry, supervisor::TaskSupervisor};
use coffer_domain::KeySet;
use coffer_infra::bindings_store::{BindingsStore, BindingsStoreError};
use coffer_infra::policy_store::{PolicyStore, PolicyStoreError};
use coffer_infra::provider_projector::HostProviderProjector;
use coffer_infra::secret_store::{SecretStore, SecretStoreError};
use coffer_infra::sqlite::{DbError, RunsDb};
use coffer_infra::tool_catalog::McpCatalogCache;
use coffer_infra::uds_auth::PeerListener;
use coffer_infra::{CofferPaths, channel_engine::ChannelManager, reconciler};
use coffer_infra::{mcp_client::McpSessionPool, mcp_http_pool::HttpMcpSessionPool};
use coffer_infra::{proxy_supervisor::ProxyManager, proxy_tokens::default_listen_addr};
use thiserror::Error;
use zeroize::Zeroizing;

#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("secret store error: {0}")]
    Secret(#[from] SecretStoreError),
    #[error("policy store error: {0}")]
    Policy(#[from] PolicyStoreError),
    #[error("bindings store error: {0}")]
    Bindings(#[from] BindingsStoreError),
    #[error("crypto error: {0}")]
    Crypto(#[from] coffer_domain::CryptoError),
    #[error("daemon already running for {}", .0.display())]
    AlreadyRunning(std::path::PathBuf),
    #[error("v1_layout_detected: {0}")]
    V1LayoutDetected(String),
}

pub struct DaemonState {
    pub(crate) paths: CofferPaths,
    pub(crate) secrets: Arc<SecretStore>,
    pub(crate) policy: PolicyStore,
    pub(crate) bindings: Arc<BindingsStore>,
    pub(crate) db: RunsDb,
    pub(crate) approvals: approvals::ApprovalService,
    pub(crate) keys: Arc<RwLock<KeySet>>,
    pub(crate) master_key: RwLock<Zeroizing<[u8; 32]>>,
    pub(crate) turn_registry: TurnRegistry,
    pub(crate) channels: Arc<ChannelManager>,
    pub(crate) supervisor: Arc<TaskSupervisor>,
    pub(crate) proxy_manager: Arc<ProxyManager>,
    pub(crate) proxy_listen_addr: String,
    pub(crate) projector: Arc<HostProviderProjector>,
    pub(crate) mcp_stdio_pool: Arc<McpSessionPool>,
    pub(crate) mcp_http_pool: Arc<HttpMcpSessionPool>,
    pub(crate) mcp_cache: Arc<McpCatalogCache>,
    pub(crate) http_catalog_cache: std::sync::Mutex<
        Option<(
            String,
            std::sync::Arc<coffer_infra::tool_catalog::PreparedUnifiedCatalog>,
        )>,
    >,
    pub(crate) kb_index: Arc<coffer_infra::kb_index::KbIndex>,
    pub(crate) notifications: Arc<notifications::NotificationHub>,
    pub(crate) sync_lock: Arc<tokio::sync::Mutex<()>>,
    pub(crate) rotation_lock: Arc<tokio::sync::RwLock<()>>,
    pub(crate) shutdown_tx: tokio::sync::watch::Sender<bool>,
}

pub use notifications::wait_for_shutdown_signal;

fn normalize_master_key(master_ikm: &[u8]) -> [u8; 32] {
    if let Ok(arr) = <[u8; 32]>::try_from(master_ikm) {
        return arr;
    }
    use sha2::{Digest, Sha256};
    Sha256::digest(master_ikm).into()
}

impl DaemonState {
    pub fn open(paths: CofferPaths, master_ikm: &[u8]) -> Result<Self, DaemonError> {
        paths.ensure_layout()?;
        let normalized_key = Zeroizing::new(normalize_master_key(master_ikm));
        if let Err(err) =
            coffer_infra::sync::rotate::recover_interrupted_rotation(&paths, &normalized_key)
        {
            eprintln!(
                "coffer-daemon: interrupted rotation recovery needs attention: {}",
                err.message
            );
        }
        let db = RunsDb::open(&paths.runs_db())?;
        let secrets = Arc::new(SecretStore::new(paths.secrets_dir(), master_ikm)?);
        let policy = PolicyStore::new(paths.policy_dir(), master_ikm)?;
        let bindings = Arc::new(BindingsStore::new(paths.policy_dir(), master_ikm)?);
        let keys = Arc::new(RwLock::new(KeySet::derive(master_ikm)?));
        let approvals = approvals::ApprovalService::new(db.clone(), Arc::clone(&keys))
            .with_bindings(Arc::clone(&bindings));
        let turn_registry = TurnRegistry::new();
        let channels = Arc::new(ChannelManager::new(
            paths.clone(),
            Arc::clone(&secrets),
            Arc::clone(&bindings),
            db.clone(),
            turn_registry.clone(),
        ));
        let (shutdown_tx, _) = tokio::sync::watch::channel(false);
        let supervisor = Arc::new(TaskSupervisor::new());
        let proxy_manager = Arc::new(ProxyManager::new(
            paths.clone(),
            Arc::clone(&supervisor),
            db.clone(),
        ));
        let projector = Arc::new(HostProviderProjector::new(
            reconciler::user_home_dir(),
            paths.local_dir(),
        ));
        let idle_secs = std::env::var("COFFER_MCP_IDLE_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(600);
        let idle = Duration::from_secs(idle_secs.max(1));
        let proxy_listen_addr = default_listen_addr();
        let mcp_stdio_pool =
            Arc::new(McpSessionPool::new(idle).with_logs_root(paths.home().join("logs")));
        let mcp_http_pool = Arc::new(
            HttpMcpSessionPool::new(idle).with_proxy_listen_addr(proxy_listen_addr.clone()),
        );
        let mcp_cache = Arc::new(McpCatalogCache::new(Duration::from_secs(300)));
        let kb_index = Arc::new(
            coffer_infra::kb_index::KbIndex::open(&paths.local_dir())
                .map_err(|e| DaemonError::Io(std::io::Error::other(e)))?,
        );
        Ok(Self {
            paths,
            secrets,
            policy,
            bindings,
            db,
            approvals,
            keys,
            master_key: RwLock::new(normalized_key),
            turn_registry,
            channels,
            supervisor,
            proxy_manager,
            proxy_listen_addr,
            projector,
            mcp_stdio_pool,
            mcp_http_pool,
            mcp_cache,
            http_catalog_cache: std::sync::Mutex::new(None),
            kb_index,
            notifications: Arc::new(notifications::NotificationHub::new()),
            sync_lock: Arc::new(tokio::sync::Mutex::new(())),
            rotation_lock: Arc::new(tokio::sync::RwLock::new(())),
            shutdown_tx,
        })
    }

    #[must_use]
    pub fn subscribe_shutdown(&self) -> tokio::sync::watch::Receiver<bool> {
        self.shutdown_tx.subscribe()
    }

    pub(crate) fn master_key_copy(&self) -> [u8; 32] {
        match self.master_key.read() {
            Ok(guard) => **guard,
            Err(_) => [0u8; 32],
        }
    }

    pub(crate) fn reload_master_key(&self, key: &[u8; 32]) -> Result<(), String> {
        self.secrets
            .reload_master_key(key)
            .map_err(|e| e.to_string())?;
        self.policy
            .reload_master_key(key)
            .map_err(|e| e.to_string())?;
        self.bindings
            .reload_master_key(key)
            .map_err(|e| e.to_string())?;
        let new_keys = KeySet::derive(key).map_err(|e| e.to_string())?;
        {
            let mut guard = self
                .keys
                .write()
                .map_err(|_| "key lock poisoned".to_owned())?;
            *guard = new_keys;
        }
        {
            let mut guard = self
                .master_key
                .write()
                .map_err(|_| "master key lock poisoned".to_owned())?;
            *guard = Zeroizing::new(*key);
        }
        Ok(())
    }

    pub async fn shutdown(&self) {
        self.db.shutdown().await;
    }

    pub(crate) fn request_shutdown(&self) {
        let _ = self.shutdown_tx.send(true);
    }
}

/// Bind dual UDS sockets (`agent.sock` for untrusted agent data plane, `admin.sock` for
/// privileged control plane, plus `daemon.sock` compatibility symlink) until `shutdown` resolves.
pub async fn serve_uds<F>(
    paths: CofferPaths,
    master_ikm: &[u8],
    shutdown: F,
) -> Result<(), DaemonError>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let _daemon_lock = startup_guard::acquire(&paths)?;
    let state = Arc::new(DaemonState::open(paths.clone(), master_ikm)?);
    if let Err(err) = state.channels.reload().await {
        eprintln!("channel reload failed: {err}");
    }
    proxy_runtime::spawn_background_tasks(&state);
    knowledge_watch::spawn(&state);
    sync_scheduler::spawn(&state);
    let agent_sock = paths.agent_sock();
    let admin_sock = paths.admin_sock();
    let legacy_sock = paths.daemon_sock();
    routes::remove_socket_file(&agent_sock);
    routes::remove_socket_file(&admin_sock);
    routes::remove_socket_file(&legacy_sock);
    let agent_listener = match PeerListener::bind(&agent_sock) {
        Ok(listener) => listener,
        Err(err) => {
            routes::cleanup_runtime(&state).await;
            return Err(DaemonError::from(err));
        }
    };
    let admin_listener = match PeerListener::bind(&admin_sock) {
        Ok(listener) => listener,
        Err(err) => {
            routes::remove_socket_file(&agent_sock);
            routes::cleanup_runtime(&state).await;
            return Err(DaemonError::from(err));
        }
    };
    #[cfg(unix)]
    {
        // In release builds, legacy `daemon.sock` resolves only to `agent.sock` (least privilege).
        // In debug/e2e builds, it points to `admin.sock` for existing conformance harnesses.
        let alias_target = if cfg!(any(debug_assertions, feature = "e2e")) {
            "admin.sock"
        } else {
            "agent.sock"
        };
        let _ = std::os::unix::fs::symlink(alias_target, &legacy_sock);
    }
    let agent_app = router::build_agent_router(Arc::clone(&state));
    let admin_app = router::build_admin_router(Arc::clone(&state));
    let shutdown_tx = state.shutdown_tx.clone();
    let mut agent_rx = state.subscribe_shutdown();
    let mut admin_rx = state.subscribe_shutdown();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let watch_rx = state.subscribe_shutdown();
    let coordinator = routes::await_shutdown(shutdown, shutdown_tx, watch_rx, started_tx);
    let serve_result = {
        let serve_both = async {
            let agent_fut = axum::serve(
                agent_listener,
                agent_app
                    .into_make_service_with_connect_info::<coffer_infra::uds_auth::PeerIdentity>(),
            )
            .with_graceful_shutdown(async move {
                let _ = notifications::wait_for_shutdown(&mut agent_rx).await;
            });
            let admin_fut = axum::serve(
                admin_listener,
                admin_app
                    .into_make_service_with_connect_info::<coffer_infra::uds_auth::PeerIdentity>(),
            )
            .with_graceful_shutdown(async move {
                let _ = notifications::wait_for_shutdown(&mut admin_rx).await;
            });
            let (r_agent, r_admin) = tokio::join!(agent_fut, admin_fut);
            r_agent.and(r_admin)
        };
        let coord_and_serve = async {
            let ((), res) = tokio::join!(coordinator, serve_both);
            res
        };
        tokio::pin!(coord_and_serve);
        let drain = async move {
            let _ = started_rx.await;
            tokio::time::sleep(Duration::from_secs(5)).await;
        };
        tokio::select! {
            result = &mut coord_and_serve => result.map_err(DaemonError::from),
            () = drain => Ok(()),
        }
    };
    routes::cleanup_runtime(&state).await;
    routes::remove_socket_file(&legacy_sock);
    routes::remove_socket_file(&admin_sock);
    routes::remove_socket_file(&agent_sock);
    coffer_infra::launch_agent::release_job_if_uninstalled(
        &state.paths,
        &coffer_infra::reconciler::user_home_dir(),
    );
    serve_result
}

/// Dev-only loopback TCP bridge alongside UDS for the Vite dev server.
#[cfg(debug_assertions)]
pub async fn serve_dev_tcp<F>(
    paths: CofferPaths,
    master_ikm: &[u8],
    bind_addr: &str,
    shutdown: F,
) -> Result<(), DaemonError>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    routes::serve_tcp_inner(paths, master_ikm, listener, shutdown).await
}

/// E2E-only loopback TCP control plane (compiled only with feature `e2e`).
#[cfg(feature = "e2e")]
pub async fn serve_e2e_tcp<F>(
    paths: CofferPaths,
    master_ikm: &[u8],
    port: u16,
    shutdown: F,
) -> Result<(), DaemonError>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
    routes::serve_tcp_inner(paths, master_ikm, listener, shutdown).await
}

pub(crate) use core_handlers::*;
