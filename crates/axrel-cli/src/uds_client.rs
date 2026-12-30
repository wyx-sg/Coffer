//! Minimal HTTP/1.1 over Unix Domain Socket client for `axrel` CLI.

use std::path::Path;
use std::sync::OnceLock;

use axrel_domain::trace::{TRACE_HEADER, sanitize_trace_id};

static PROCESS_TRACE: OnceLock<String> = OnceLock::new();

/// Per-process trace ID sourced from `AXREL_TRACE_ID` or a fresh 16-hex seed.
#[must_use]
pub fn process_trace_id() -> &'static str {
    PROCESS_TRACE.get_or_init(|| {
        let raw = std::env::var("AXREL_TRACE_ID").ok();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0)
            ^ ((std::process::id() as u64) << 32);
        sanitize_trace_id(raw.as_deref(), seed)
    })
}

/// Generate a unique sanitized trace ID for a single RPC inside a long-lived
/// process (such as `axrel mcp-shim`), preventing spilled tool output collisions.
#[must_use]
pub fn fresh_trace_id(seq: u64) -> String {
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
        ^ ((std::process::id() as u64) << 32)
        ^ seq.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    if let Ok(raw) = std::env::var("AXREL_TRACE_ID")
        && !raw.trim().is_empty()
    {
        let suffixed = format!("{}-{seq}", raw.trim());
        return sanitize_trace_id(Some(&suffixed), seed);
    }
    sanitize_trace_id(None, seed)
}

use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use thiserror::Error;
use tokio::net::UnixStream;

#[derive(Debug, Error)]
pub enum UdsClientError {
    #[error("daemon is not running at {0}")]
    Connect(String),
    #[error("http transport error: {0}")]
    Http(String),
}

pub async fn send_json(
    sock_path: &Path,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> Result<(u16, String), UdsClientError> {
    send_json_with_headers(sock_path, method, uri, body, &[]).await
}

use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub async fn send_json_with_headers(
    sock_path: &Path,
    method: &str,
    uri: &str,
    body: Option<String>,
    headers: &[(&str, String)],
) -> Result<(u16, String), UdsClientError> {
    send_json_with_timeout(sock_path, method, uri, body, headers, REQUEST_TIMEOUT).await
}

pub async fn send_json_with_timeout(
    sock_path: &Path,
    method: &str,
    uri: &str,
    body: Option<String>,
    headers: &[(&str, String)],
    timeout: Duration,
) -> Result<(u16, String), UdsClientError> {
    let effective_path = if sock_path.file_name().and_then(|n| n.to_str()) == Some("agent.sock") {
        std::env::var("AXREL_AGENT_SOCK")
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| sock_path.to_path_buf())
    } else {
        sock_path.to_path_buf()
    };
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, UnixStream::connect(&effective_path))
        .await
        .map_err(|_| UdsClientError::Connect(effective_path.display().to_string()))?
        .map_err(|_| UdsClientError::Connect(effective_path.display().to_string()))?;
    let io = TokioIo::new(stream);
    let (mut sender, conn) =
        tokio::time::timeout(CONNECT_TIMEOUT, hyper::client::conn::http1::handshake(io))
            .await
            .map_err(|_| UdsClientError::Http("UDS handshake timed out".to_owned()))?
            .map_err(|e| UdsClientError::Http(e.to_string()))?;
    let _conn_guard = AbortOnDrop(tokio::spawn(async move {
        let _ = conn.await;
    }));

    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "localhost")
        .header("content-type", "application/json");
    let has_trace = headers
        .iter()
        .any(|(name, _)| name.eq_ignore_ascii_case(TRACE_HEADER));
    if !has_trace {
        builder = builder.header(TRACE_HEADER, process_trace_id());
    }
    for (name, value) in headers {
        builder = builder.header(*name, value.as_str());
    }
    let req = builder
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|e| UdsClientError::Http(e.to_string()))?;

    let resp = tokio::time::timeout(timeout, sender.send_request(req))
        .await
        .map_err(|_| UdsClientError::Http("daemon request timed out".to_owned()))?
        .map_err(|e| UdsClientError::Http(e.to_string()))?;
    let status = resp.status().as_u16();
    let collected = tokio::time::timeout(timeout, resp.into_body().collect())
        .await
        .map_err(|_| UdsClientError::Http("daemon response timed out".to_owned()))?
        .map_err(|e| UdsClientError::Http(e.to_string()))?;
    let text = String::from_utf8_lossy(&collected.to_bytes()).into_owned();
    Ok((status, text))
}
