//! WebKit-free HTTP/1.1 + SSE over Unix Domain Socket daemon library.

mod approvals;
mod channel_handlers;
mod channels;
mod mcp_providers;
mod providers;
mod routes;
mod tools;
mod tools_builtins;
mod vault_content;

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use coffer_app::channel::tools::TurnRegistry;
use coffer_app::collect_status;
use coffer_domain::RequestState;
use coffer_infra::channel_engine::ChannelManager;
use coffer_infra::policy_store::{PolicyStore, PolicyStoreError};
use coffer_infra::secret_store::{SecretStore, SecretStoreError};
use coffer_infra::sqlite::{AuditRecord, DbError, RunsDb};
use coffer_infra::{CofferPaths, HostEnvironment};
use coffer_ipc::{
    AgentErrorEnvelope, SecretListResponse, SecretMutateResponse, SecretSetRequest, StatusSnapshot,
};
use thiserror::Error;
use tokio::net::UnixListener;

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
}

pub struct DaemonState {
    pub(crate) paths: CofferPaths,
    pub(crate) secrets: Arc<SecretStore>,
    pub(crate) policy: PolicyStore,
    pub(crate) db: RunsDb,
    pub(crate) approvals: approvals::ApprovalInbox,
    pub(crate) turn_registry: TurnRegistry,
    pub(crate) channels: Arc<ChannelManager>,
}

impl DaemonState {
    pub fn open(paths: CofferPaths, master_ikm: &[u8]) -> Result<Self, DaemonError> {
        paths.ensure_layout()?;
        let db = RunsDb::open(&paths.runs_db())?;
        let secrets = Arc::new(SecretStore::new(paths.secrets_dir(), master_ikm)?);
        let policy = PolicyStore::new(paths.policy_dir(), master_ikm)?;
        let turn_registry = TurnRegistry::new();
        let channels = Arc::new(ChannelManager::new(
            paths.clone(),
            Arc::clone(&secrets),
            db.clone(),
            turn_registry.clone(),
        ));
        Ok(Self {
            paths,
            secrets,
            policy,
            db,
            approvals: approvals::ApprovalInbox::new(),
            turn_registry,
            channels,
        })
    }

    pub fn shutdown(&self) {
        self.db.shutdown();
    }
}

/// Build the Axum control-plane router (served over UDS).
pub fn build_router(state: Arc<DaemonState>) -> Router {
    Router::new()
        .route("/v1/status", get(handle_status))
        .route(
            "/v1/secrets",
            get(handle_list_secrets).post(handle_set_secret),
        )
        .route(
            "/v1/secrets/details",
            get(mcp_providers::handle_secret_details),
        )
        .route("/v1/secrets/{name}", delete(handle_delete_secret))
        .route(
            "/v1/mcp",
            get(mcp_providers::handle_list_mcp).post(mcp_providers::handle_upsert_mcp),
        )
        .route("/v1/mcp/{name}", delete(mcp_providers::handle_delete_mcp))
        .route(
            "/v1/mcp/{name}/toggle",
            post(mcp_providers::handle_toggle_mcp),
        )
        .route(
            "/v1/providers",
            get(providers::handle_list_providers).post(providers::handle_upsert_provider),
        )
        .route(
            "/v1/providers/{name}",
            delete(providers::handle_delete_provider),
        )
        .route(
            "/v1/providers/{name}/toggle",
            post(providers::handle_toggle_provider),
        )
        .route("/v1/tools", get(tools::handle_list_tools))
        .route("/v1/tools/group", post(tools::handle_create_tool_group))
        .route(
            "/v1/tools/group/{group}",
            get(mcp_providers::handle_get_tool_group)
                .delete(mcp_providers::handle_delete_tool_group),
        )
        .route("/v1/tools/search", post(tools::handle_search_tools))
        .route("/v1/tools/call", post(tools::handle_call_tool))
        .route("/v1/tools/{group}/env", post(tools::handle_switch_env))
        .route("/v1/usage", get(routes::handle_usage))
        .route("/v1/audit", get(routes::handle_audit))
        .route("/v1/sessions", get(routes::handle_sessions))
        .route("/v1/agents", get(vault_content::handle_list_agents))
        .route("/v1/agents/sync", post(routes::handle_agents_sync))
        .route(
            "/v1/skills",
            get(routes::handle_skills).post(vault_content::handle_save_skill),
        )
        .route(
            "/v1/skills/{name}",
            get(vault_content::handle_get_skill).delete(vault_content::handle_delete_skill),
        )
        .route(
            "/v1/knowledge",
            get(routes::handle_knowledge)
                .post(vault_content::handle_save_knowledge_doc)
                .delete(vault_content::handle_delete_knowledge_doc),
        )
        .route(
            "/v1/knowledge/doc",
            get(vault_content::handle_get_knowledge_doc),
        )
        .route(
            "/v1/channels",
            get(channel_handlers::handle_list_channels)
                .post(channel_handlers::handle_upsert_channel),
        )
        .route(
            "/v1/channels/notify",
            post(channel_handlers::handle_channel_notify),
        )
        .route(
            "/v1/channels/read-thread",
            post(channel_handlers::handle_channel_read_thread),
        )
        .route(
            "/v1/channels/{uid}",
            delete(channel_handlers::handle_remove_channel),
        )
        .route(
            "/v1/channels/{uid}/status",
            get(channel_handlers::handle_channel_status),
        )
        .route(
            "/v1/channels/{uid}/pair",
            post(channel_handlers::handle_issue_pairing),
        )
        .route(
            "/v1/channels/{uid}/unpair",
            post(channel_handlers::handle_unpair),
        )
        .route(
            "/v1/channels/{uid}/restart",
            post(channel_handlers::handle_restart_channel),
        )
        .route(
            "/v1/knowledge/search",
            post(channel_handlers::handle_knowledge_search),
        )
        .route("/v1/approvals", get(approvals::handle_list_approvals))
        .route(
            "/v1/approvals/{id}/resolve",
            post(approvals::handle_resolve_approval),
        )
        .route("/v1/vault/git", get(channels::handle_get_vault_git))
        .route(
            "/v1/vault/git/remote",
            post(channels::handle_set_vault_remote),
        )
        .route("/v1/vault/push", post(channels::handle_vault_push))
        .route("/v1/vault/pull", post(channels::handle_vault_pull))
        .with_state(state)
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
    let state = Arc::new(DaemonState::open(paths.clone(), master_ikm)?);
    if let Err(err) = state.channels.reload().await {
        eprintln!("channel reload failed: {err}");
    }
    let sock_path = paths.daemon_sock();
    if sock_path.exists() {
        let _ = std::fs::remove_file(&sock_path);
    }
    let listener = UnixListener::bind(&sock_path)?;
    let app = build_router(Arc::clone(&state));

    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;

    state.channels.shutdown().await;
    state.shutdown();
    let _ = std::fs::remove_file(&sock_path);
    serve_result.map_err(DaemonError::from)
}

/// Dev-only loopback TCP bridge (e.g. `127.0.0.1:38479`) alongside UDS so the local
/// Vite dev server can proxy `/v1/*` to the real Rust daemon with zero mock data.
/// Never compiled into signed release binaries.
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
    let state = Arc::new(DaemonState::open(paths, master_ikm)?);
    if let Err(err) = state.channels.reload().await {
        eprintln!("channel reload failed: {err}");
    }
    let listener = tokio::net::TcpListener::bind(bind_addr).await?;
    let app = build_router(Arc::clone(&state));
    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;
    state.channels.shutdown().await;
    state.shutdown();
    serve_result.map_err(DaemonError::from)
}

async fn handle_status(State(state): State<Arc<DaemonState>>) -> Response {
    let secret_count = state.secrets.list().map(|list| list.len()).unwrap_or(0);
    let env = HostEnvironment::from_paths(state.paths.clone());
    let mut snapshot: StatusSnapshot = collect_status(&env, secret_count);
    snapshot.daemon_running = true;
    snapshot.channel_attention = state.channels.attention_items().await;
    Json(snapshot).into_response()
}

async fn handle_list_secrets(State(state): State<Arc<DaemonState>>) -> Response {
    match state.secrets.list() {
        Ok(secrets) => Json(SecretListResponse { secrets }).into_response(),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "secret_list_failed",
            err.to_string(),
            "Run `coffer doctor --json` to inspect vault permissions",
        ),
    }
}

async fn handle_set_secret(
    State(state): State<Arc<DaemonState>>,
    Json(req): Json<SecretSetRequest>,
) -> Response {
    match state.secrets.set(&req.name, req.value.as_bytes()) {
        Ok(secret_ref) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "secret.set".to_owned(),
                target: secret_ref.uri(),
                outcome: "ok".to_owned(),
                detail: String::new(),
            });
            Json(SecretMutateResponse {
                uri: secret_ref.uri(),
                ok: true,
            })
            .into_response()
        }
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "secret_set_failed",
            err.to_string(),
            "Use ASCII letters, digits, '-', '_', or '.' for the secret name",
        ),
    }
}

async fn handle_delete_secret(
    State(state): State<Arc<DaemonState>>,
    Path(name): Path<String>,
) -> Response {
    match state.secrets.remove(&name) {
        Ok(secret_ref) => {
            let _ = state.db.record_audit(AuditRecord {
                actor: "uds".to_owned(),
                action: "secret.delete".to_owned(),
                target: secret_ref.uri(),
                outcome: "ok".to_owned(),
                detail: String::new(),
            });
            Json(SecretMutateResponse {
                uri: secret_ref.uri(),
                ok: true,
            })
            .into_response()
        }
        Err(SecretStoreError::NotFound(uri)) => api_error(
            StatusCode::NOT_FOUND,
            "secret_not_found",
            format!("secret not found: {uri}"),
            "Run `coffer secret list --json` to inspect existing secret references",
        ),
        Err(err) => api_error(
            StatusCode::BAD_REQUEST,
            "secret_delete_failed",
            err.to_string(),
            "Check secret name and vault permissions",
        ),
    }
}

pub(crate) fn api_error(
    status: StatusCode,
    code: &str,
    message: String,
    next_action: &str,
) -> Response {
    (
        status,
        Json(AgentErrorEnvelope {
            error_code: code.to_owned(),
            message,
            request_state: RequestState::NotSent,
            next_action: next_action.to_owned(),
        }),
    )
        .into_response()
}
