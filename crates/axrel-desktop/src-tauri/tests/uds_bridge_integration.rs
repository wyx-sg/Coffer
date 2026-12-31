//! Real UDS integration tests for the Tauri desktop `uds_bridge` against a live daemon.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use axrel_desktop::uds_bridge::{request_on_socket, sensitive_ui_path, valid_daemon_path};
use axrel_infra::AxrelPaths;
use serde_json::Value;

#[tokio::test]
async fn uds_bridge_roundtrips_real_daemon_with_trace_and_blocks_sensitive_paths() {
    let dir = std::env::temp_dir().join(format!("axrel-desktop-uds-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = AxrelPaths::new(dir.clone());
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let server_paths = paths.clone();
    let handle = tokio::spawn(async move {
        let _ = axrel_daemon::serve_uds(
            server_paths,
            b"desktop-uds-test-key-32-bytes-ok",
            async move {
                let _ = rx.await;
            },
        )
        .await;
    });
    for _ in 0..100 {
        if paths.admin_sock().exists() && paths.agent_sock().exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(paths.admin_sock().exists(), "admin.sock not created");

    // 1. Path traversal & non-/v1 rejection.
    assert!(!valid_daemon_path("/v1/../secrets"));
    assert!(!valid_daemon_path("/v1/secrets/%2f.."));
    assert!(!valid_daemon_path("http://127.0.0.1/v1/status"));

    // 2. Sensitive routes MUST be blocked on the generic webview bridge.
    for path in [
        "/v1/approvals/apr-1/resolve",
        "/v1/secrets/demo/reveal",
        "/v1/secrets/key/export",
        "/v1/secrets/key/import",
        "/v1/sync/pair/req-1/approve",
        "/v1/sync/pair/consume",
        "/v1/sync/rotate-key",
    ] {
        assert!(sensitive_ui_path(path), "expected sensitive: {path}");
    }

    // 3. Live UDS roundtrip to `/v1/status` over `admin.sock` with custom trace ID.
    let trace = "abcdef0123456789".to_owned();
    let status_resp = request_on_socket(
        &paths.admin_sock(),
        "GET",
        "/v1/status",
        None,
        Some(trace.clone()),
    )
    .await
    .expect("status over admin.sock");
    assert_eq!(status_resp.status, 200, "{}", status_resp.body);
    let status_json: Value = serde_json::from_str(&status_resp.body).unwrap();
    assert_eq!(status_json["daemon_running"], true);

    // 4. Write a secret via admin.sock with custom trace ID and verify trace propagated to audit log.
    let set_resp = request_on_socket(
        &paths.admin_sock(),
        "POST",
        "/v1/secrets",
        Some(r#"{"name":"bridge_test","value":"secret-bridge-val"}"#.to_owned()),
        Some(trace.clone()),
    )
    .await
    .expect("set secret over admin.sock");
    assert_eq!(set_resp.status, 200, "{}", set_resp.body);

    let audit_resp = request_on_socket(
        &paths.admin_sock(),
        "GET",
        &format!("/v1/audit?trace={trace}"),
        None,
        None,
    )
    .await
    .expect("query audit by trace");
    assert_eq!(audit_resp.status, 200, "{}", audit_resp.body);
    let audit_json: Value = serde_json::from_str(&audit_resp.body).unwrap();
    let entries = audit_json["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["trace_id"] == trace && e["action"] == "secret.set"),
        "expected trace {trace} in audit entries: {entries:?}"
    );

    // 5. Verify `agent.sock` rejects high-risk admin mutation (`POST /v1/secrets`).
    let blocked = request_on_socket(
        &paths.agent_sock(),
        "POST",
        "/v1/secrets",
        Some(r#"{"name":"evil","value":"x"}"#.to_owned()),
        None,
    )
    .await
    .expect("request to agent.sock");
    assert!(
        matches!(blocked.status, 403..=405),
        "expected agent.sock to reject POST /v1/secrets, got {}",
        blocked.status
    );

    // 6. Verify binary PNG response is base64-encoded without UTF-8 lossy corruption.
    let png_bytes: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\xff\xfe\xfd";
    let asset_dir = paths.knowledge_dir().join("demo");
    std::fs::create_dir_all(&asset_dir).unwrap();
    std::fs::write(asset_dir.join("img.png"), png_bytes).unwrap();
    let asset_resp = request_on_socket(
        &paths.admin_sock(),
        "GET",
        "/v1/knowledge/asset?path=demo/img.png",
        None,
        None,
    )
    .await
    .expect("fetch binary knowledge asset");
    assert_eq!(asset_resp.status, 200);
    let b64 = asset_resp.body_base64.expect("expected base64 binary body");
    assert_eq!(
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64).unwrap(),
        png_bytes
    );

    let _ = tx.send(());
    let _ = tokio::time::timeout(Duration::from_secs(5), handle).await;
    let _ = std::fs::remove_dir_all(&dir);
}
