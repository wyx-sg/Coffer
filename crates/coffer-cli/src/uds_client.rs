//! Minimal HTTP/1.1 over Unix Domain Socket client for `coffer` CLI.

use std::path::Path;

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

pub async fn send_json_with_headers(
    sock_path: &Path,
    method: &str,
    uri: &str,
    body: Option<String>,
    headers: &[(&str, String)],
) -> Result<(u16, String), UdsClientError> {
    let stream = UnixStream::connect(sock_path)
        .await
        .map_err(|_| UdsClientError::Connect(sock_path.display().to_string()))?;
    let io = TokioIo::new(stream);
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .map_err(|e| UdsClientError::Http(e.to_string()))?;
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "localhost")
        .header("content-type", "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, value.as_str());
    }
    let req = builder
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .map_err(|e| UdsClientError::Http(e.to_string()))?;

    let resp = sender
        .send_request(req)
        .await
        .map_err(|e| UdsClientError::Http(e.to_string()))?;
    let status = resp.status().as_u16();
    let collected = resp
        .into_body()
        .collect()
        .await
        .map_err(|e| UdsClientError::Http(e.to_string()))?;
    let text = String::from_utf8_lossy(&collected.to_bytes()).into_owned();
    Ok((status, text))
}
