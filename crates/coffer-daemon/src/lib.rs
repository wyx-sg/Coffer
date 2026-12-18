//! WebKit-free HTTP/1.1 + SSE over Unix Domain Socket daemon library.

mod agents_routes;
mod approval_handlers;
mod approval_service;
mod approvals;
mod channel_handlers;
mod channels;
mod kb_routes;
mod mcp_invocation;
mod mcp_providers;
mod notifications;
mod ops_routes;
mod presence;
mod provider_ext;
mod provider_reconcile;
mod providers;
mod proxy_runtime;
mod router;
mod routes;
mod secret_bindings;
mod secret_ext;
mod skills_routes;
mod tool_catalog_handlers;
mod tool_errors;
mod tool_exec;
mod tool_exec_mcp;
mod tools;
mod tools_builtins;
mod trace_layer;
mod vault_content;

use std::sync::{Arc, RwLock};
use std::time::Duration;

use coffer_app::channel::tools::TurnRegistry;
use coffer_app::supervisor::TaskSupervisor;
use coffer_domain::KeySet;
use coffer_infra::CofferPaths;
use coffer_infra::bindings_store::{BindingsStore, BindingsStoreError};
use coffer_infra::channel_engine::ChannelManager;
use coffer_infra::mcp_client::McpSessionPool;
use coffer_infra::mcp_http_pool::HttpMcpSessionPool;
use coffer_infra::policy_store::{PolicyStore, PolicyStoreError};
use coffer_infra::provider_projector::HostProviderProjector;
use coffer_infra::proxy_supervisor::ProxyManager;
use coffer_infra::proxy_tokens::default_listen_addr;
use coffer_infra::reconciler;
use coffer_infra::secret_store::{SecretStore, SecretStoreError};
use coffer_infra::sqlite::{DbError, RunsDb};
use coffer_infra::tool_catalog::McpCatalogCache;
use coffer_infra::uds_auth::PeerListener;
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
    shutdown_notify: Arc<tokio::sync::Notify>,
}

fn normalize_master_key(master_ikm: &[u8]) -> [u8; 32] {
    if master_ikm.len() == 32 {
        let mut out = [0u8; 32];
        for (slot, byte) in out.iter_mut().zip(master_ikm.iter()) {
            *slot = *byte;
        }
        return out;
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(master_ikm);
    let mut out = [0u8; 32];
    for (slot, byte) in out.iter_mut().zip(digest.iter()) {
        *slot = *byte;
    }
    out
}

impl DaemonState {
    pub fn open(paths: CofferPaths, master_ikm: &[u8]) -> Result<Self, DaemonError> {
        paths.ensure_layout()?;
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
            db.clone(),
            turn_registry.clone(),
        ));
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
        let mcp_stdio_pool =
            Arc::new(McpSessionPool::new(idle).with_logs_root(paths.home().join("logs")));
        let mcp_http_pool = Arc::new(HttpMcpSessionPool::new(idle));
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
            master_key: RwLock::new(Zeroizing::new(normalize_master_key(master_ikm))),
            turn_registry,
            channels,
            supervisor,
            proxy_manager,
            proxy_listen_addr: default_listen_addr(),
            projector,
            mcp_stdio_pool,
            mcp_http_pool,
            mcp_cache,
            http_catalog_cache: std::sync::Mutex::new(None),
            kb_index,
            notifications: Arc::new(notifications::NotificationHub::new()),
            shutdown_notify: Arc::new(tokio::sync::Notify::new()),
        })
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

    pub fn shutdown(&self) {
        self.db.shutdown();
    }

    pub(crate) fn request_shutdown(&self) {
        self.shutdown_notify.notify_waiters();
    }
}

fn acquire_daemon_lock(paths: &CofferPaths) -> Result<std::fs::File, DaemonError> {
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

/// Bind `~/.coffer/run/daemon.sock` (inside `0700` dir) and serve until `shutdown` resolves.
pub async fn serve_uds<F>(
    paths: CofferPaths,
    master_ikm: &[u8],
    shutdown: F,
) -> Result<(), DaemonError>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    guard_v1_layout(&paths)?;
    let _daemon_lock = acquire_daemon_lock(&paths)?;
    let state = Arc::new(DaemonState::open(paths.clone(), master_ikm)?);
    if let Err(err) = state.channels.reload().await {
        eprintln!("channel reload failed: {err}");
    }
    proxy_runtime::spawn_background_tasks(&state);
    let sock_path = paths.daemon_sock();
    if sock_path.exists() {
        let _ = std::fs::remove_file(&sock_path);
    }
    let listener = PeerListener::bind(&sock_path)?;
    let app = router::build_router(Arc::clone(&state));
    let notify = Arc::clone(&state.shutdown_notify);
    let combined = async move {
        tokio::select! {
            () = shutdown => {}
            () = notify.notified() => {}
        }
    };

    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<coffer_infra::uds_auth::PeerIdentity>(),
    )
    .with_graceful_shutdown(combined)
    .await;

    state.channels.shutdown().await;
    state.supervisor.shutdown_all().await;
    state.shutdown();
    let _ = std::fs::remove_file(&sock_path);
    coffer_infra::launch_agent::release_job_if_uninstalled(
        &state.paths,
        &coffer_infra::reconciler::user_home_dir(),
    );
    serve_result.map_err(DaemonError::from)
}

#[cfg(any(debug_assertions, feature = "e2e"))]
async fn tcp_loopback_guard(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    if req.headers().contains_key("origin") {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(serde_json::json!({"error_code": "origin_rejected", "message": "Origin header rejected"})),
        )
            .into_response();
    }
    if let Some(host) = req.headers().get("host").and_then(|v| v.to_str().ok()) {
        let host_only = host.split(':').next().unwrap_or(host);
        if !matches!(host_only, "127.0.0.1" | "localhost" | "[::1]" | "::1") {
            return (
                StatusCode::FORBIDDEN,
                axum::Json(serde_json::json!({"error_code": "non_loopback_host", "message": "non-loopback Host rejected"})),
            )
                .into_response();
        }
    }
    next.run(req).await
}

#[cfg(any(debug_assertions, feature = "e2e"))]
async fn serve_tcp_inner<F>(
    paths: CofferPaths,
    master_ikm: &[u8],
    listener: tokio::net::TcpListener,
    shutdown: F,
) -> Result<(), DaemonError>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    guard_v1_layout(&paths)?;
    let _daemon_lock = acquire_daemon_lock(&paths)?;
    let state = Arc::new(DaemonState::open(paths, master_ikm)?);
    if let Err(err) = state.channels.reload().await {
        eprintln!("channel reload failed: {err}");
    }
    proxy_runtime::spawn_background_tasks(&state);
    let listener_addr = listener.local_addr()?;
    if !listener_addr.ip().is_loopback() {
        return Err(DaemonError::Io(std::io::Error::other(
            "TCP control plane must bind loopback only",
        )));
    }
    let app = router::build_router(Arc::clone(&state))
        .layer(axum::middleware::from_fn(tcp_loopback_guard));
    let notify = Arc::clone(&state.shutdown_notify);
    let combined = async move {
        tokio::select! {
            () = shutdown => {}
            () = notify.notified() => {}
        }
    };
    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(combined)
        .await;
    state.channels.shutdown().await;
    state.supervisor.shutdown_all().await;
    state.shutdown();
    coffer_infra::launch_agent::release_job_if_uninstalled(
        &state.paths,
        &coffer_infra::reconciler::user_home_dir(),
    );
    serve_result.map_err(DaemonError::from)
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
    serve_tcp_inner(paths, master_ikm, listener, shutdown).await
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
    serve_tcp_inner(paths, master_ikm, listener, shutdown).await
}

mod core_handlers;
pub(crate) use core_handlers::{
    api_error, handle_delete_secret, handle_list_secrets, handle_set_secret, handle_status,
};
