//! Daemon HTTP handlers for telemetry (`/v1/usage`, `/v1/audit`), knowledge listing
//! and remote sessions (`/v1/sessions`).

use std::sync::Arc;

use std::collections::HashMap;

use axrel_domain::RequestState;
use axrel_ipc::{AgentErrorEnvelope, AuditLogResponse, RemoteSessionListResponse};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::DaemonState;

#[derive(Deserialize)]
pub struct LimitQuery {
    pub limit: Option<i64>,
    pub trace: Option<String>,
    pub trace_id: Option<String>,
    pub since: Option<String>,
    pub channel_uid: Option<String>,
    pub q: Option<String>,
    pub before: Option<i64>,
}

pub async fn handle_audit(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LimitQuery>,
) -> Response {
    let limit = q.limit.unwrap_or(50).clamp(1, 500);
    let trace = q
        .trace
        .or(q.trace_id)
        .map(|raw| axrel_domain::trace::sanitize_trace_id(Some(&raw), 0))
        .filter(|v| v != "0000000000000000");
    let since = match q.since.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            match axrel_infra::logging::parse_since(raw, crate::notifications::now_epoch()) {
                Ok(v) => Some(v),
                Err(err) => {
                    return err_resp_with_status(
                        StatusCode::BAD_REQUEST,
                        "invalid_since",
                        err,
                        "Use a relative window like `24h` or RFC3339",
                    );
                }
            }
        }
        _ => None,
    };
    match state.db.list_audit_filtered(limit, trace, since).await {
        Ok(entries) => Json(AuditLogResponse { entries }).into_response(),
        Err(err) => err_resp("audit_query_failed", err.to_string()),
    }
}

pub async fn handle_sessions(
    State(state): State<Arc<DaemonState>>,
    Query(q): Query<LimitQuery>,
) -> Response {
    let limit = usize::try_from(q.limit.unwrap_or(50).clamp(1, 200)).unwrap_or(50);
    let channel_filter = q
        .channel_uid
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let search =
        q.q.as_deref()
            .map(|value| value.trim().to_ascii_lowercase())
            .filter(|value| !value.is_empty());
    match state.db.list_sessions(1000).await {
        Ok(mut sessions) => {
            let names: HashMap<String, String> = state
                .channels
                .list_channels()
                .await
                .channels
                .into_iter()
                .map(|channel| (channel.uid, channel.name))
                .collect();
            for session in &mut sessions {
                if let Some(place) = &mut session.place
                    && let Some(name) = names.get(&place.channel_uid)
                {
                    place.channel_name = name.clone();
                }
            }
            sessions.retain(|session| {
                let Some(place) = &session.place else {
                    return false;
                };
                if let Some(wanted) = channel_filter
                    && place.channel_uid != wanted
                    && place.channel_name != wanted
                {
                    return false;
                }
                if let Some(before) = q.before
                    && session.updated_at >= before
                {
                    return false;
                }
                if let Some(needle) = &search {
                    let haystack = format!(
                        "{} {} {} {}",
                        session.title, session.agent, session.id, place.channel_name
                    )
                    .to_ascii_lowercase();
                    if !haystack.contains(needle) {
                        return false;
                    }
                }
                true
            });
            sessions.truncate(limit);
            Json(RemoteSessionListResponse { sessions }).into_response()
        }
        Err(err) => err_resp("sessions_query_failed", err.to_string()),
    }
}

pub(crate) fn remove_socket_file(path: &std::path::Path) {
    if let Err(err) = std::fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        eprintln!("failed to remove socket {}: {err}", path.display());
    }
}

pub(crate) async fn cleanup_runtime(state: &Arc<DaemonState>) {
    state.channels.shutdown().await;
    state.mcp_stdio_pool.terminate_all().await;
    state.supervisor.shutdown_all().await;
    axrel_infra::proxy_tokens::clear_proxy_state(&state.paths.local_dir());
    state.shutdown().await;
    axrel_infra::logging::flush_daemon_logs();
}

pub(crate) async fn await_shutdown<F>(
    shutdown: F,
    shutdown_tx: tokio::sync::watch::Sender<bool>,
    mut watch_rx: tokio::sync::watch::Receiver<bool>,
    shutdown_started_tx: tokio::sync::oneshot::Sender<()>,
) where
    F: std::future::Future<Output = ()>,
{
    tokio::select! {
        () = shutdown => {}
        _ = crate::notifications::wait_for_shutdown(&mut watch_rx) => {}
    }
    let _ = shutdown_tx.send(true);
    let _ = shutdown_started_tx.send(());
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
pub(crate) async fn serve_tcp_inner<F>(
    paths: axrel_infra::AxrelPaths,
    master_ikm: &[u8],
    listener: tokio::net::TcpListener,
    shutdown: F,
) -> Result<(), crate::DaemonError>
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    let _daemon_lock = crate::startup_guard::acquire(&paths)?;
    let state = Arc::new(DaemonState::open(paths, master_ikm)?);
    if let Err(err) = state.channels.reload().await {
        eprintln!("channel reload failed: {err}");
    }
    crate::proxy_runtime::spawn_background_tasks(&state);
    crate::knowledge_watch::spawn(&state);
    crate::sync_scheduler::spawn(&state);
    let listener_addr = listener.local_addr()?;
    if !listener_addr.ip().is_loopback() {
        return Err(crate::DaemonError::Io(std::io::Error::other(
            "TCP control plane must bind loopback only",
        )));
    }
    let app = crate::router::build_router(Arc::clone(&state))
        .layer(axum::middleware::from_fn(tcp_loopback_guard));
    let shutdown_tx = state.shutdown_tx.clone();
    let watch_rx = state.subscribe_shutdown();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let combined = await_shutdown(shutdown, shutdown_tx, watch_rx, started_tx);
    let serve_result = {
        let serve_future = async {
            axum::serve(listener, app)
                .with_graceful_shutdown(combined)
                .await
        };
        tokio::pin!(serve_future);
        let drain = async move {
            let _ = started_rx.await;
            tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        };
        tokio::select! {
            result = &mut serve_future => result.map_err(crate::DaemonError::from),
            () = drain => Ok(()),
        }
    };
    cleanup_runtime(&state).await;
    axrel_infra::launch_agent::release_job_if_uninstalled(
        &state.paths,
        &axrel_infra::reconciler::user_home_dir(),
    );
    serve_result
}

fn err_resp(code: &str, message: String) -> Response {
    err_resp_with_status(
        StatusCode::INTERNAL_SERVER_ERROR,
        code,
        message,
        "Run `axrel doctor --json` for diagnostics",
    )
}

fn err_resp_with_status(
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

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use hyper::Request;
    use hyper::body::Bytes;
    use hyper_util::rt::TokioIo;
    use std::time::Duration;
    use tokio::net::UnixStream;

    #[tokio::test]
    async fn sse_stream_closes_on_graceful_shutdown() {
        let dir = std::env::temp_dir().join(format!("axrel-sse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = axrel_infra::AxrelPaths::new(dir.clone());
        let sock = paths.daemon_sock();
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let server_paths = paths.clone();
        let handle = tokio::spawn(async move {
            crate::serve_uds(server_paths, b"test-master-key-32-bytes-1234567", async {
                let _ = rx.await;
            })
            .await
        });
        for _ in 0..100 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let stream = UnixStream::connect(&sock).await.unwrap();
        let io = TokioIo::new(stream);
        let (mut sender, conn) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(async move {
            let _ = conn.await;
        });
        let request = Request::builder()
            .method("GET")
            .uri("/v1/events")
            .header("host", "localhost")
            .body(http_body_util::Full::new(Bytes::new()))
            .unwrap();
        let response = sender.send_request(request).await.unwrap();
        assert_eq!(response.status().as_u16(), 200);
        let body = response.into_body();
        let _ = tx.send(());
        let drained = tokio::time::timeout(Duration::from_secs(5), async {
            let _ = body.collect().await;
        })
        .await;
        assert!(drained.is_ok(), "SSE stream did not close on shutdown");
        let joined = tokio::time::timeout(Duration::from_secs(5), handle).await;
        assert!(matches!(joined, Ok(Ok(Ok(())))));
        assert!(!sock.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn audit_invalid_since_returns_400() {
        let dir = std::env::temp_dir().join(format!(
            "axrel-audit-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let paths = axrel_infra::AxrelPaths::new(dir.clone());
        let state =
            Arc::new(DaemonState::open(paths, b"test-master-key-32-bytes-1234567").unwrap());
        let response = handle_audit(
            State(state),
            Query(LimitQuery {
                limit: None,
                trace: None,
                trace_id: None,
                since: Some("bogus".to_owned()),
                channel_uid: None,
                q: None,
                before: None,
            }),
        )
        .await;
        assert_eq!(response.status().as_u16(), 400);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
