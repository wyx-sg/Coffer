#![allow(clippy::unwrap_used, clippy::indexing_slicing)]
//! End-to-end async UDS integration test for `axrel-daemon`.

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::{
    AgentErrorEnvelope, ToolCallRequest, ToolCallResponse, ToolSearchRequest, ToolSearchResponse,
};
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
async fn uds_daemon_serves_secrets_tools_and_approval_inbox() {
    let dir = std::env::temp_dir().join(format!("axrel-uds-int-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = AxrelPaths::new(dir.clone());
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
        axrel_daemon::serve_uds(server_paths, b"test-master-key-32-bytes-1234567", async {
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
        approval_id: None,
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

    // 3. Destructive call is blocked AND enqueued in Approval Inbox.
    let del_body = serde_json::to_string(&ToolCallRequest {
        name: "jira:delete_issue".to_owned(),
        args: serde_json::json!({"key": "PROD-402"}),
        env: None,
        dry_run: false,
        approval_id: None,
    })
    .unwrap();
    let (code, body) = uds_request(&sock, "POST", "/v1/tools/call", Some(del_body)).await;
    assert_eq!(code, 403);
    let err: AgentErrorEnvelope = serde_json::from_str(&body).unwrap();
    assert_eq!(err.error_code, "approval_required");
    assert_eq!(err.request_state, RequestState::NotSent);

    // 4. Approval Inbox exposes the pending item and resolves cleanly.
    let (code, body) = uds_request(&sock, "GET", "/v1/approvals", None).await;
    assert_eq!(code, 200);
    assert!(body.contains("jira:delete_issue"));
    let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
    let approval_id = parsed["pending"][0]["id"].as_str().unwrap();
    assert!(approval_id.starts_with("apr-"));
    let (code, _) = uds_request(
        &sock,
        "POST",
        &format!("/v1/approvals/{approval_id}/resolve"),
        Some("{\"approved\":false}".to_owned()),
    )
    .await;
    assert_eq!(code, 200);

    let _ = tx.send(());
    handle.await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
