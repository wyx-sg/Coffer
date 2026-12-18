//! Tauri IPC bridge to the local daemon over Unix Domain Socket (zero TCP).

use std::path::Path;

use coffer_domain::trace::{TRACE_HEADER, sanitize_trace_id};
use coffer_infra::CofferPaths;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde::Serialize;
use tokio::net::UnixStream;

#[derive(Debug, Clone, Serialize)]
pub struct DaemonProxyResponse {
    pub status: u16,
    pub body: String,
}

#[must_use]
pub fn valid_daemon_path(path: &str) -> bool {
    path.starts_with("/v1/")
        && !path.contains("..")
        && !path.contains("://")
        && !path.contains('\n')
        && !path.contains('\r')
        && !path.chars().any(char::is_control)
}

/// Sensitive routes the generic webview bridge must never proxy directly.
#[must_use]
pub fn sensitive_ui_path(path: &str) -> bool {
    (path.starts_with("/v1/approvals/") && path.ends_with("/resolve"))
        || (path.starts_with("/v1/secrets/") && path.ends_with("/reveal"))
        || path == "/v1/secrets/key/export"
        || path == "/v1/secrets/key/import"
        || path == "/v1/secrets/resolve"
}

pub fn process_trace_id(fallback: u64) -> String {
    let raw = std::env::var("COFFER_TRACE_ID").ok();
    sanitize_trace_id(raw.as_deref(), fallback)
}

fn fallback_seed() -> u64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    nanos ^ ((std::process::id() as u64) << 32)
}

pub async fn request(
    method: &str,
    path: &str,
    body: Option<String>,
    trace_id: Option<String>,
) -> Result<DaemonProxyResponse, String> {
    if !valid_daemon_path(path) {
        return Err("rejected path: only /v1/* paths are allowed".to_owned());
    }
    let sock = CofferPaths::default_for_build().daemon_sock();
    request_on_socket(&sock, method, path, body, trace_id).await
}

pub async fn request_on_socket(
    sock: &Path,
    method: &str,
    path: &str,
    body: Option<String>,
    trace_id: Option<String>,
) -> Result<DaemonProxyResponse, String> {
    let stream = UnixStream::connect(sock)
        .await
        .map_err(|_| format!("daemon is not running at {}", sock.display()))?;
    let io = TokioIo::new(stream);
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| e.to_string())?;
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let trace = trace_id
        .map(|raw| sanitize_trace_id(Some(&raw), fallback_seed()))
        .unwrap_or_else(|| process_trace_id(fallback_seed()));
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost")
        .header("content-type", "application/json")
        .header(TRACE_HEADER, trace)
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|e| e.to_string())?;
    let resp = sender.send_request(req).await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let collected = resp
        .into_body()
        .collect()
        .await
        .map_err(|e| e.to_string())?;
    Ok(DaemonProxyResponse {
        status,
        body: String::from_utf8_lossy(&collected.to_bytes()).into_owned(),
    })
}

#[tauri::command]
pub async fn daemon_request(
    method: String,
    path: String,
    body: Option<String>,
    trace_id: Option<String>,
) -> Result<DaemonProxyResponse, String> {
    let allowed = matches!(
        method.to_ascii_uppercase().as_str(),
        "GET" | "POST" | "DELETE" | "PUT"
    );
    if !allowed {
        return Err("unsupported method".to_owned());
    }
    if sensitive_ui_path(&path) {
        return Err("sensitive endpoint requires a dedicated Tauri command".to_owned());
    }
    request(&method.to_ascii_uppercase(), &path, body, trace_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_v1_paths() {
        assert!(valid_daemon_path("/v1/status"));
        assert!(!valid_daemon_path("https://evil.example/v1/status"));
        assert!(!valid_daemon_path("/v1/../secrets"));
        assert!(!valid_daemon_path("/v2/status"));
    }

    #[test]
    fn blocks_sensitive_paths_from_generic_bridge() {
        assert!(sensitive_ui_path("/v1/approvals/apr-1/resolve"));
        assert!(sensitive_ui_path("/v1/secrets/key/export"));
        assert!(sensitive_ui_path("/v1/secrets/key/import"));
        assert!(sensitive_ui_path("/v1/secrets/resolve"));
        assert!(sensitive_ui_path("/v1/secrets/JIRA_TOKEN/reveal"));
        assert!(!sensitive_ui_path("/v1/approvals"));
        assert!(!sensitive_ui_path("/v1/status"));
    }
}
