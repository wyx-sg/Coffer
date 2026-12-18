//! `X-Coffer-Trace` Axum middleware: sanitizes/generates trace IDs, scopes task
//! locals for audit/MCP correlation, echoes the header and appends NDJSON logs.

use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::http::HeaderValue;
use axum::middleware::Next;
use axum::response::Response;
use coffer_domain::trace::{sanitize_task_id, sanitize_trace_id};
use serde_json::json;

use crate::DaemonState;

pub async fn trace_middleware(
    State(state): State<Arc<DaemonState>>,
    req: Request,
    next: Next,
) -> Response {
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ ((std::process::id() as u64) << 32);
    let incoming_trace = req
        .headers()
        .get("x-coffer-trace")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let trace_id = sanitize_trace_id(incoming_trace.as_deref(), seed);
    let task_id = sanitize_task_id(
        req.headers()
            .get("x-coffer-task-id")
            .and_then(|v| v.to_str().ok()),
    );
    let method = req.method().as_str().to_owned();
    let path = req.uri().path().to_owned();
    let started = Instant::now();
    let mut response = coffer_infra::trace_context::scope_trace_task(
        trace_id.clone(),
        task_id.clone(),
        next.run(req),
    )
    .await;
    if let Ok(value) = HeaderValue::from_str(&trace_id) {
        response.headers_mut().insert("x-coffer-trace", value);
    }
    let status = response.status();
    let latency_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    let level = if status.is_server_error() {
        "ERROR"
    } else if status.is_client_error() {
        "WARN"
    } else {
        "INFO"
    };
    let paths = state.paths.clone();
    let log_trace = trace_id.clone();
    let log_method = method.clone();
    let log_path = path.clone();
    let log_task = task_id.clone();
    let message = format!("{method} {path} -> {}", status.as_u16());
    let fields = json!({
        "method": log_method,
        "path": log_path,
        "status": status.as_u16(),
        "latency_ms": latency_ms,
        "task_id": log_task,
    });
    let _ = tokio::task::spawn_blocking(move || {
        coffer_infra::logging::append_daemon_log(
            &paths, level, "http", &message, fields, &log_trace,
        );
    })
    .await;
    response
}
