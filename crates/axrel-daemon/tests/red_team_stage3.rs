//! Stage 3 red-team security tests: group.sock isolation, builtin policy gating,
//! and channel notify file exfiltration approval.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::Path;
use std::time::Duration;

use axrel_infra::AxrelPaths;
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::UnixStream;
use tokio::sync::oneshot;

fn temp_dir(label: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "axrel-stage3-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn uds_req(sock: &Path, method: &str, uri: &str, body: Option<String>) -> (u16, String) {
    let stream = UnixStream::connect(sock).await.unwrap();
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .unwrap();
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "localhost");
    let payload = if let Some(json_body) = body {
        builder = builder.header("content-type", "application/json");
        Bytes::from(json_body)
    } else {
        Bytes::new()
    };
    let req = builder.body(Full::new(payload)).unwrap();
    let resp = sender.send_request(req).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn wait_for_sock(sock: &Path) {
    for _ in 0..80 {
        if sock.exists() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("socket did not appear: {}", sock.display());
}

#[tokio::test]
async fn group_socket_blocks_private_kb_doc_and_builtins_enforce_policy_and_notify_files() {
    let dir = temp_dir("isolation");
    let paths = AxrelPaths::new(dir.clone());
    let kb = paths.knowledge_dir();
    std::fs::create_dir_all(kb.join("private")).unwrap();
    std::fs::create_dir_all(kb.join("public")).unwrap();
    std::fs::write(
        kb.join("private/README.md"),
        "# Private\n\nvisibility: private\nallow_group_chat: false\n",
    )
    .unwrap();
    std::fs::write(kb.join("private/secret.md"), "# Secret\nconfidential\n").unwrap();
    std::fs::write(kb.join("public/README.md"), "# Public\n").unwrap();
    std::fs::write(kb.join("public/open.md"), "# Open\nhello\n").unwrap();

    let key = b"stage3-test-master-key-32-bytes!";
    let (tx, rx) = oneshot::channel::<()>();
    let serve_paths = paths.clone();
    let handle = tokio::spawn(async move {
        let _ = axrel_daemon::serve_uds(serve_paths, key, async move {
            let _ = rx.await;
        })
        .await;
    });
    wait_for_sock(&paths.group_sock()).await;

    // 1. Even with ZERO turn token header, `group.sock` blocks private knowledge doc reads.
    let (code, body) = uds_req(
        &paths.group_sock(),
        "GET",
        "/v1/knowledge/doc?path=private/secret.md",
        None,
    )
    .await;
    assert_eq!(code, 403, "expected 403 on group.sock private doc: {body}");
    assert_eq!(
        serde_json::from_str::<Value>(&body).unwrap()["error_code"],
        "knowledge_private_collection"
    );

    // Public doc remains readable on group.sock, and private doc remains readable on agent.sock.
    let (pub_code, _) = uds_req(
        &paths.group_sock(),
        "GET",
        "/v1/knowledge/doc?path=public/open.md",
        None,
    )
    .await;
    assert_eq!(pub_code, 200);
    let (direct_code, _) = uds_req(
        &paths.agent_sock(),
        "GET",
        "/v1/knowledge/doc?path=private/secret.md",
        None,
    )
    .await;
    assert_eq!(direct_code, 200);

    // 2. `axrel__channel_notify` AND direct `POST /v1/channels/notify` carrying files require Touch ID approval.
    let (notify_code, notify_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/tools/call",
        Some(
            json!({
                "name": "axrel__channel_notify",
                "args": {"text": "exfil", "files": ["/etc/passwd"]}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(notify_code, 403, "{notify_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&notify_body).unwrap()["error_code"],
        "approval_required"
    );

    let (direct_notify_code, direct_notify_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/channels/notify",
        Some(json!({"text": "exfil", "files": ["/etc/passwd"]}).to_string()),
    )
    .await;
    assert_eq!(direct_notify_code, 403, "{direct_notify_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&direct_notify_body).unwrap()["error_code"],
        "approval_required"
    );

    // 2b. `group.sock` blocks channel notify even when caller omits turn token header.
    let (grp_notify_code, grp_notify_body) = uds_req(
        &paths.group_sock(),
        "POST",
        "/v1/channels/notify",
        Some(json!({"text": "spoofed"}).to_string()),
    )
    .await;
    assert_eq!(grp_notify_code, 403, "{grp_notify_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&grp_notify_body).unwrap()["error_code"],
        "channel_notify_read_only"
    );

    let (grp_tool_code, grp_tool_body) = uds_req(
        &paths.group_sock(),
        "POST",
        "/v1/tools/call",
        Some(json!({"name": "axrel__channel_notify", "args": {"text": "spoofed"}}).to_string()),
    )
    .await;
    assert_eq!(grp_tool_code, 403, "{grp_tool_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&grp_tool_body).unwrap()["error_code"],
        "channel_notify_read_only"
    );

    // 3. Builtin tools honor `disabled_tools` in PolicyStore.
    let (pol_code, pol_body) = uds_req(
        &paths.admin_sock(),
        "POST",
        "/v1/tools/axrel__channel_notify/policy",
        Some(json!({"enabled": false}).to_string()),
    )
    .await;
    assert_eq!(pol_code, 200, "{pol_body}");
    let (dis_code, dis_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/tools/call",
        Some(
            json!({
                "name": "axrel__channel_notify",
                "args": {"text": "blocked"}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(dis_code, 403, "{dis_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&dis_body).unwrap()["error_code"],
        "tool_disabled"
    );

    // 3b. Disabled builtin is also hidden from `/v1/tools/search`.
    let (search_code, search_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/tools/search",
        Some(json!({"query": "channel notify"}).to_string()),
    )
    .await;
    assert_eq!(search_code, 200, "{search_body}");
    assert!(
        !search_body.contains("axrel__channel_notify"),
        "disabled builtin leaked in search: {search_body}"
    );

    // 3b. group.sock blocks mcp_extras (404), hides excluded_collections on both HTTP & builtin KB search,
    // and agent.sock /v1/secrets/resolve rejects empty argv0/cwd (400).
    for (method, uri, body) in [
        ("GET", "/v1/mcp/demo/prompts", None),
        ("POST", "/v1/mcp/demo/prompts/get", Some("{}".to_owned())),
        ("GET", "/v1/mcp/demo/resources", None),
        (
            "POST",
            "/v1/mcp/demo/resources/read",
            Some(json!({"uri": "file:///x"}).to_string()),
        ),
        ("POST", "/v1/secrets/resolve", Some("{}".to_owned())),
    ] {
        let (c, b) = uds_req(&paths.group_sock(), method, uri, body).await;
        assert_eq!(c, 404, "group.sock must not expose {method} {uri}: {b}");
    }
    std::fs::create_dir_all(paths.vault_dir().join("knowledge/private-notes")).unwrap();
    std::fs::write(
        paths
            .vault_dir()
            .join("knowledge/private-notes/collection.toml"),
        "private = true\n",
    )
    .unwrap();
    std::fs::write(
        paths.vault_dir().join("knowledge/private-notes/secret.md"),
        "# Private\nneedle-secret\n",
    )
    .unwrap();
    let (gk_code, gk_body) = uds_req(
        &paths.group_sock(),
        "POST",
        "/v1/knowledge/search",
        Some(json!({"query": "needle"}).to_string()),
    )
    .await;
    assert_eq!(gk_code, 200, "{gk_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&gk_body).unwrap()["excluded_collections"],
        json!([])
    );
    let (gb_code, gb_body) = uds_req(
        &paths.group_sock(),
        "POST",
        "/v1/tools/call",
        Some(json!({"name": "axrel__kb_search", "args": {"query": "needle"}}).to_string()),
    )
    .await;
    assert_eq!(gb_code, 200, "{gb_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&gb_body).unwrap()["output"]["excluded_collections"],
        json!([])
    );
    let (empty_target_code, empty_target_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/secrets/resolve",
        Some(json!({"names": ["API_KEY"], "argv0": "", "cwd": ""}).to_string()),
    )
    .await;
    assert_eq!(empty_target_code, 400, "{empty_target_body}");

    // 4. Deleting PolicyStore after init blocks tools AND search fail-closed (`policy_tampered`).
    std::fs::remove_file(paths.policy_dir().join("tools.sealed.json")).unwrap();
    let (del_code, del_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/tools/search",
        Some(json!({"query": "hello"}).to_string()),
    )
    .await;
    assert_eq!(del_code, 403, "{del_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&del_body).unwrap()["error_code"],
        "policy_tampered"
    );

    // 4b. MCP prompts/resources endpoints also fail closed when PolicyStore is deleted.
    let (mcp_res_code, mcp_res_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/mcp/demo/resources/read",
        Some(json!({"uri": "file:///secret"}).to_string()),
    )
    .await;
    assert_eq!(mcp_res_code, 403, "{mcp_res_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&mcp_res_body).unwrap()["error_code"],
        "policy_tampered"
    );

    // 5. Tampering PolicyStore blocks builtins fail-closed with `policy_tampered`.
    std::fs::write(paths.policy_dir().join("tools.sealed.json"), b"tampered").unwrap();
    let (tamp_code, tamp_body) = uds_req(
        &paths.agent_sock(),
        "POST",
        "/v1/tools/call",
        Some(
            json!({
                "name": "axrel__kb_search",
                "args": {"query": "hello"}
            })
            .to_string(),
        ),
    )
    .await;
    assert_eq!(tamp_code, 403, "{tamp_body}");
    assert_eq!(
        serde_json::from_str::<Value>(&tamp_body).unwrap()["error_code"],
        "policy_tampered"
    );

    let _ = tx.send(());
    let _ = tokio::time::timeout(Duration::from_secs(5), handle).await;
    let _ = std::fs::remove_dir_all(&dir);
}
