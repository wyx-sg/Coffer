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

#[tokio::test]
async fn recover_rotation_reloads_persisted_key_when_daemon_holds_stale_memory_key() {
    let dir = std::env::temp_dir().join(format!("axrel-uds-recover-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = AxrelPaths::new(dir.clone());
    paths.ensure_layout().unwrap();

    let old_key = *b"old-master-key-32-bytes-00000001";
    let new_key = *b"new-master-key-32-bytes-00000002";
    let old_fp = axrel_domain::master_key_fingerprint(&old_key);
    let new_fp = axrel_domain::master_key_fingerprint(&new_key);
    axrel_infra::master_key::store_master_key(&paths, &old_key, None).unwrap();

    let sock = paths.daemon_sock();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let server_paths = paths.clone();
    let handle = tokio::spawn(async move {
        axrel_daemon::serve_uds(server_paths, &old_key, async {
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

    // Store a secret and a sealed policy entry under old_key.
    let (code, body) = uds_request(
        &sock,
        "POST",
        "/v1/secrets",
        Some(r#"{"name":"recover_me","value":"super-secret-recover-value"}"#.to_owned()),
    )
    .await;
    assert_eq!(code, 200, "{body}");
    let (code, body) = uds_request(
        &sock,
        "POST",
        "/v1/tools/axrel__kb_search/policy",
        Some(r#"{"enabled":false}"#.to_owned()),
    )
    .await;
    assert_eq!(code, 200, "{body}");

    // Simulate a post-commit interrupted rotation: new_key is committed to store with
    // backup of old_key and a sealed marker, while the live daemon STILL holds old_key in memory!
    let marker = axrel_infra::sync::rotate::RotationMarker {
        old_fingerprint: old_fp.clone(),
        new_fingerprint: new_fp.clone(),
        started_at: 1_700_000_000,
        secrets: vec!["recover_me".to_owned()],
    };
    axrel_infra::sync::rotate::write_rotation_marker(&paths, &marker, &old_key, &new_key).unwrap();
    axrel_infra::master_key::store_master_key(&paths, &new_key, Some(&old_key)).unwrap();

    // Recover rotation MUST load new_key from persistent store, reseal local stores,
    // re-encrypt secrets, retire old_fp, and reload the daemon's in-memory key!
    let (code, body) = uds_request(
        &sock,
        "POST",
        "/v1/secrets/recover-rotation",
        Some("{}".to_owned()),
    )
    .await;
    assert_eq!(code, 200, "{body}");
    let recovered: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(recovered["recovered"], true);
    assert_eq!(recovered["new_fingerprint"], new_fp);
    assert_eq!(recovered["reencrypted_count"], 1);

    let (code, body) = uds_request(&sock, "GET", "/v1/secrets/key/fingerprint", None).await;
    assert_eq!(code, 200, "{body}");
    let fp_json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(fp_json["fingerprint"], new_fp);

    let (code, body) = uds_request(
        &sock,
        "POST",
        "/v1/secrets/recover_me/reveal",
        Some("{}".to_owned()),
    )
    .await;
    assert_eq!(code, 200, "{body}");
    let reveal_json: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(reveal_json["value"], "super-secret-recover-value");

    // Sealed policy store must still verify cleanly under the recovered new_key.
    let (code, body) = uds_request(&sock, "GET", "/v1/tools/policy", None).await;
    assert_eq!(code, 200, "{body}");
    assert!(
        axrel_infra::sync::trust::is_fingerprint_retired(&paths, &old_fp).unwrap(),
        "old fingerprint must be retired after recovery"
    );

    let _ = tx.send(());
    handle.await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn update_tool_policy_and_concurrent_rotate_key_do_not_deadlock() {
    let dir = std::env::temp_dir().join(format!("axrel-uds-nolock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = AxrelPaths::new(dir.clone());
    paths.ensure_layout().unwrap();

    let initial_key = *b"concurrent-policy-key-32-bytes01";
    axrel_infra::master_key::store_master_key(&paths, &initial_key, None).unwrap();
    std::fs::write(
        paths.http_tools_dir().join("demo.toml"),
        r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "https://example.test"

[[tool]]
name = "ping"
method = "GET"
path = "/ping"
description = "Ping test endpoint"
"#,
    )
    .unwrap();

    let sock = paths.daemon_sock();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let server_paths = paths.clone();
    let handle = tokio::spawn(async move {
        axrel_daemon::serve_uds(server_paths, &initial_key, async {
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

    let sock_a = sock.clone();
    let sock_b = sock.clone();
    let (policy_res, rotate_res) =
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            tokio::join!(
                uds_request(
                    &sock_a,
                    "POST",
                    "/v1/tools/demo:ping/policy",
                    Some(r#"{"enabled":false}"#.to_owned()),
                ),
                uds_request(
                    &sock_b,
                    "POST",
                    "/v1/sync/rotate-key",
                    Some("{}".to_owned())
                ),
            )
        })
        .await
        .unwrap();
    assert_eq!(policy_res.0, 200, "{}", policy_res.1);
    assert_eq!(rotate_res.0, 200, "{}", rotate_res.1);

    let _ = tx.send(());
    handle.await.unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
