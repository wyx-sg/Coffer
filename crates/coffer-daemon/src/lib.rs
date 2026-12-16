//! WebKit-free HTTP/1.1 + SSE over Unix Domain Socket daemon library.

mod routes;
mod tools;

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use coffer_app::collect_status;
use coffer_domain::RequestState;
use coffer_infra::policy_store::{PolicyStore, PolicyStoreError};
use coffer_infra::secret_store::{SecretStore, SecretStoreError};
use coffer_infra::sqlite::{AuditRecord, DbError, RunsDb};
use coffer_infra::vault_git;
use coffer_infra::{CofferPaths, HostEnvironment};
use coffer_ipc::{
    AgentErrorEnvelope, SecretListResponse, SecretMutateResponse, SecretSetRequest, StatusSnapshot,
    VaultSyncResponse,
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
    pub(crate) secrets: SecretStore,
    pub(crate) policy: PolicyStore,
    pub(crate) db: RunsDb,
}

impl DaemonState {
    pub fn open(paths: CofferPaths, master_ikm: &[u8]) -> Result<Self, DaemonError> {
        paths.ensure_layout()?;
        let db = RunsDb::open(&paths.runs_db())?;
        let secrets = SecretStore::new(paths.secrets_dir(), master_ikm)?;
        let policy = PolicyStore::new(paths.policy_dir(), master_ikm)?;
        Ok(Self {
            paths,
            secrets,
            policy,
            db,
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
        .route("/v1/secrets/{name}", delete(handle_delete_secret))
        .route("/v1/tools", get(tools::handle_list_tools))
        .route("/v1/tools/search", post(tools::handle_search_tools))
        .route("/v1/tools/call", post(tools::handle_call_tool))
        .route("/v1/tools/{group}/env", post(tools::handle_switch_env))
        .route("/v1/usage", get(routes::handle_usage))
        .route("/v1/audit", get(routes::handle_audit))
        .route("/v1/sessions", get(routes::handle_sessions))
        .route("/v1/skills", get(routes::handle_skills))
        .route("/v1/knowledge", get(routes::handle_knowledge))
        .route("/v1/agents/sync", post(routes::handle_agents_sync))
        .route("/v1/vault/push", post(handle_vault_push))
        .route("/v1/vault/pull", post(handle_vault_pull))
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
    let sock_path = paths.daemon_sock();
    if sock_path.exists() {
        let _ = std::fs::remove_file(&sock_path);
    }
    let listener = UnixListener::bind(&sock_path)?;
    let app = build_router(Arc::clone(&state));

    let serve_result = axum::serve(listener, app)
        .with_graceful_shutdown(shutdown)
        .await;

    state.shutdown();
    let _ = std::fs::remove_file(&sock_path);
    serve_result.map_err(DaemonError::from)
}

async fn handle_status(State(state): State<Arc<DaemonState>>) -> Response {
    let secret_count = state.secrets.list().map(|list| list.len()).unwrap_or(0);
    let env = HostEnvironment::from_paths(state.paths.clone());
    let mut snapshot: StatusSnapshot = collect_status(&env, secret_count);
    snapshot.daemon_running = true;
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

async fn handle_vault_push(State(state): State<Arc<DaemonState>>) -> Response {
    let vault_dir = state.paths.vault_dir();
    match tokio::task::spawn_blocking(move || vault_git::vault_push(&vault_dir)).await {
        Ok(Ok(outcome)) => Json(VaultSyncResponse {
            action: "push".to_owned(),
            changed: outcome.changed,
            detail: outcome.detail,
        })
        .into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::BAD_GATEWAY,
            "vault_push_failed",
            err.to_string(),
            "Verify your git remote and credentials under ~/.coffer/vault",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "vault_task_failed",
            err.to_string(),
            "Retry `coffer vault push`",
        ),
    }
}

async fn handle_vault_pull(State(state): State<Arc<DaemonState>>) -> Response {
    let vault_dir = state.paths.vault_dir();
    match tokio::task::spawn_blocking(move || vault_git::vault_pull(&vault_dir)).await {
        Ok(Ok(outcome)) => Json(VaultSyncResponse {
            action: "pull".to_owned(),
            changed: outcome.changed,
            detail: outcome.detail,
        })
        .into_response(),
        Ok(Err(err)) => api_error(
            StatusCode::BAD_GATEWAY,
            "vault_pull_failed",
            err.to_string(),
            "Resolve git divergence inside ~/.coffer/vault and retry",
        ),
        Err(err) => api_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "vault_task_failed",
            err.to_string(),
            "Retry `coffer vault pull`",
        ),
    }
}

fn api_error(status: StatusCode, code: &str, message: String, next_action: &str) -> Response {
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

#[cfg(test)]
mod tests {
    use super::*;
    use coffer_ipc::{ToolCallRequest, ToolCallResponse, ToolSearchRequest, ToolSearchResponse};
    use http_body_util::{BodyExt, Full};
    use hyper::Request;
    use hyper::body::Bytes;
    use hyper_util::rt::TokioIo;
    use tokio::net::UnixStream;

    async fn uds_request(
        sock: &std::path::Path,
        method: &str,
        uri: &str,
        body: Option<String>,
    ) -> (u16, String) {
        let stream = UnixStream::connect(sock).await.unwrap();
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });

        let payload = body.unwrap_or_default();
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header("host", "localhost")
            .header("content-type", "application/json")
            .body(Full::new(Bytes::from(payload)))
            .unwrap();
        let resp = sender.send_request(req).await.unwrap();
        let status = resp.status().as_u16();
        let bytes = resp.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&bytes).into_owned())
    }

    #[tokio::test]
    async fn uds_daemon_serves_secrets_and_tools_gateway() {
        let dir = std::env::temp_dir().join(format!("coffer-uds-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = CofferPaths::new(dir.clone());
        paths.ensure_layout().unwrap();

        std::fs::write(
            paths.http_tools_dir().join("jira.toml"),
            r#"
[group]
name = "jira"
default_env = "test"

[env.test]
base_url = "https://test.jira.local"
auth = { type = "bearer", secret = "secret://jira-token" }

[env.live]
base_url = "https://jira.local"
auth = { type = "bearer", secret = "secret://jira-token" }
require_confirm = true

[[tool]]
name = "get_issue"
method = "GET"
path = "/rest/api/2/issue/{key}"
description = "查询 Jira 工单详情"

[[tool]]
name = "delete_issue"
method = "DELETE"
path = "/rest/api/2/issue/{key}"
description = "删除 Jira 工单"
"#,
        )
        .unwrap();

        let sock = paths.daemon_sock();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let server_paths = paths.clone();
        let handle = tokio::spawn(async move {
            serve_uds(server_paths, b"test-master-key-32-bytes-1234567", async {
                let _ = rx.await;
            })
            .await
            .unwrap();
        });

        for _ in 0..40 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        }

        // 1. Search with Chinese query (two-hop BM25).
        let search_body = serde_json::to_string(&ToolSearchRequest {
            query: "删除工单".to_owned(),
            brief: false,
            limit: Some(3),
        })
        .unwrap();
        let (code, body) = uds_request(&sock, "POST", "/v1/tools/search", Some(search_body)).await;
        assert_eq!(code, 200);
        let found: ToolSearchResponse = serde_json::from_str(&body).unwrap();
        assert_eq!(found.hits[0].name, "jira:delete_issue");

        // 2. Dry-run preview must redact secret.
        let dry_body = serde_json::to_string(&ToolCallRequest {
            name: "jira:get_issue".to_owned(),
            args: serde_json::json!({"key": "PROD-402"}),
            env: Some("live".to_owned()),
            dry_run: true,
        })
        .unwrap();
        let (code, body) = uds_request(&sock, "POST", "/v1/tools/call", Some(dry_body)).await;
        assert_eq!(code, 200);
        let resp: ToolCallResponse = serde_json::from_str(&body).unwrap();
        assert_eq!(resp.request_state, RequestState::NotSent);
        assert!(
            resp.dry_run_preview.unwrap().headers[0]
                .1
                .contains("[REDACTED secret://jira-token]")
        );

        // 3. Destructive call without approval must be blocked with approval_required + not_sent.
        let del_body = serde_json::to_string(&ToolCallRequest {
            name: "jira:delete_issue".to_owned(),
            args: serde_json::json!({"key": "PROD-402"}),
            env: None,
            dry_run: false,
        })
        .unwrap();
        let (code, body) = uds_request(&sock, "POST", "/v1/tools/call", Some(del_body)).await;
        assert_eq!(code, 403);
        let err: AgentErrorEnvelope = serde_json::from_str(&body).unwrap();
        assert_eq!(err.error_code, "approval_required");
        assert_eq!(err.request_state, RequestState::NotSent);

        let _ = tx.send(());
        handle.await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
