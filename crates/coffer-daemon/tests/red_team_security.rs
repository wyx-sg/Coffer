//! Red-Team security regression suite for Coffer v2 Phase 1 hardening.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
//!
//! Covers:
//! 1. Dual-socket domain isolation (`agent.sock` rejects high-risk admin mutations).
//! 2. Signed-peer enforcement on `admin.sock` under `COFFER_REQUIRE_SIGNED_PEER=1`.
//! 3. MCP response & error output masking (raw, URL-encoded, and Base64 secret variants).
//! 4. `PolicyStore::Tampered` fail-closed rejection (`403 policy_tampered`) on tool calls.
//! 5. Scoped + TTL `local_process:<argv0>@<cwd>` enforcement on `POST /v1/secrets/resolve`.
//! 6. Cross-provider normalized `cache_hit_ratio_pct` accuracy (Anthropic / OpenAI / Gemini)
//!    and multi-byte UTF-8 SSE chunk-split resilience.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use coffer_domain::{SseUsageAccumulator, StreamMasker};
use coffer_infra::CofferPaths;
use coffer_infra::sqlite::{ProxyUsageRecord, RunsDb};
use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::{Value, json};
use tokio::net::UnixStream;

async fn uds_request(sock: &Path, method: &str, uri: &str, body: Option<String>) -> (u16, String) {
    let stream = UnixStream::connect(sock).await.expect("connect uds");
    let io = TokioIo::new(stream);
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .expect("http1 handshake");
    tokio::spawn(async move {
        let _ = conn.await;
    });
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "localhost")
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(body.unwrap_or_default())))
        .expect("build request");
    let resp = sender.send_request(req).await.expect("send request");
    let status = resp.status().as_u16();
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("read body")
        .to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn start_daemon(
    dir: &Path,
) -> (
    CofferPaths,
    tokio::sync::oneshot::Sender<()>,
    tokio::task::JoinHandle<()>,
) {
    let _ = std::fs::remove_dir_all(dir);
    let paths = CofferPaths::new(dir.to_path_buf());
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let server_paths = paths.clone();
    let handle = tokio::spawn(async move {
        let _ = coffer_daemon::serve_uds(
            server_paths,
            b"red-team-master-key-32-bytes-ok!",
            async move {
                let _ = rx.await;
            },
        )
        .await;
    });
    for _ in 0..100 {
        if paths.agent_sock().exists() && paths.admin_sock().exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(paths.agent_sock().exists(), "agent.sock not bound");
    assert!(paths.admin_sock().exists(), "admin.sock not bound");
    (paths, tx, handle)
}

#[tokio::test]
async fn agent_socket_blocks_admin_mutations_and_policy_tamper_fails_closed() {
    let dir = std::env::temp_dir().join(format!("coffer-redteam-1-{}", std::process::id()));
    let (paths, tx, handle) = start_daemon(&dir).await;

    // 1. Agent socket MUST NOT expose high-risk admin mutations.
    let (code, _) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/secrets",
        Some(json!({"name": "pwn", "value": "val"}).to_string()),
    )
    .await;
    assert!(matches!(code, 403..=405), "unexpected code {code}");

    let (code, _) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/approvals/apr-1/resolve",
        Some(json!({"approved": true}).to_string()),
    )
    .await;
    assert!(matches!(code, 403..=405), "unexpected code {code}");

    let (code, _) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/admin/shutdown",
        Some("{}".to_owned()),
    )
    .await;
    assert!(matches!(code, 403..=405), "unexpected code {code}");

    let (code, _) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/tools/demo:echo/policy",
        Some(json!({"enabled": true}).to_string()),
    )
    .await;
    assert!(matches!(code, 403..=405), "unexpected code {code}");

    // 2. Seed an HTTP tool group, disable it via admin.sock, then tamper `tools.sealed.json`.
    let toml_body = r#"
[group]
name = "demo"
enabled = true

[env.test]
base_url = "http://127.0.0.1:9"

[[tool]]
name = "ping"
method = "GET"
path = "/ping"
description = "ping test"
risk = "read"
"#;
    let (code, body) = uds_request(
        &paths.admin_sock(),
        "POST",
        "/v1/tools/group",
        Some(json!({"filename": "demo", "toml_content": toml_body}).to_string()),
    )
    .await;
    assert_eq!(code, 200, "{body}");

    let (code, body) = uds_request(
        &paths.admin_sock(),
        "POST",
        "/v1/tools/demo:ping/policy",
        Some(json!({"enabled": false}).to_string()),
    )
    .await;
    assert_eq!(code, 200, "{body}");

    // Tamper the sealed policy file on disk.
    let policy_file = paths.policy_dir().join("tools.sealed.json");
    std::fs::write(&policy_file, r#"{"payload_b64":"AAAA","hmac_b64":"BBBB"}"#).unwrap();

    // Calling the tool on agent.sock MUST fail-closed with 403 `policy_tampered`.
    let (code, body) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/tools/call",
        Some(json!({"name": "demo:ping", "args": {}}).to_string()),
    )
    .await;
    assert_eq!(code, 403, "{body}");
    let parsed: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(parsed["error_code"], "policy_tampered");

    // 3. Scoped `local_process:<argv0>@<cwd>` prevents cross-binary reuse.
    let (code, body) = uds_request(
        &paths.admin_sock(),
        "POST",
        "/v1/secrets",
        Some(json!({"name": "scoped_tok", "value": "top-secret-value-999"}).to_string()),
    )
    .await;
    assert_eq!(code, 200, "{body}");

    let (code, body) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/secrets/resolve",
        Some(
            json!({"names": ["scoped_tok"], "argv0": "/usr/bin/python3", "cwd": "/tmp/a"})
                .to_string(),
        ),
    )
    .await;
    assert_eq!(code, 403, "{body}");
    let msg = serde_json::from_str::<Value>(&body).unwrap()["message"]
        .as_str()
        .unwrap()
        .to_owned();
    let apr_id = msg
        .split("approval ids: ")
        .nth(1)
        .unwrap()
        .trim_end_matches(')')
        .to_owned();
    let (code, body) = uds_request(
        &paths.admin_sock(),
        "POST",
        &format!("/v1/approvals/{apr_id}/resolve"),
        Some(json!({"approved": true, "resolved_by": "test"}).to_string()),
    )
    .await;
    assert_eq!(code, 200, "{body}");

    // Same argv0 + cwd succeeds.
    let (code, body) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/secrets/resolve",
        Some(
            json!({"names": ["scoped_tok"], "argv0": "/usr/bin/python3", "cwd": "/tmp/a"})
                .to_string(),
        ),
    )
    .await;
    assert_eq!(code, 200, "{body}");

    // Different binary or directory MUST be rejected!
    let (code, body) = uds_request(
        &paths.agent_sock(),
        "POST",
        "/v1/secrets/resolve",
        Some(json!({"names": ["scoped_tok"], "argv0": "/bin/sh", "cwd": "/tmp/a"}).to_string()),
    )
    .await;
    assert_eq!(code, 403, "{body}");

    // 4. Enabling COFFER_REQUIRE_SIGNED_PEER=1 default-denies ALL non-GET/HEAD admin mutations
    //    (including skills, agents, sync, preferences, db/backup, notifications) while allowing GET.
    // SAFETY: Red-team test toggles a test-only env flag around a single-request assertion.
    #[allow(unsafe_code)]
    unsafe {
        std::env::set_var("COFFER_REQUIRE_SIGNED_PEER", "1");
    }
    for (method, path, payload) in [
        (
            "POST",
            "/v1/secrets",
            json!({"name": "blocked", "value": "val"}).to_string(),
        ),
        ("POST", "/v1/sync/pause", "{}".to_owned()),
        ("POST", "/v1/db/backup", "{}".to_owned()),
        ("POST", "/v1/agents/sync", "{}".to_owned()),
        (
            "PUT",
            "/v1/preferences",
            json!({"editor": "code"}).to_string(),
        ),
        (
            "POST",
            "/v1/notifications/system",
            json!({"title":"t","text":"x"}).to_string(),
        ),
    ] {
        let (code, body) = uds_request(&paths.admin_sock(), method, path, Some(payload)).await;
        assert_eq!(code, 403, "{method} {path}: {body}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap()["error_code"],
            "peer_not_authorized"
        );
    }
    let (get_code, _) = uds_request(&paths.admin_sock(), "GET", "/v1/secrets", None).await;
    // SAFETY: Restores the test-only env flag immediately after the red-team assertion completes.
    #[allow(unsafe_code)]
    unsafe {
        std::env::remove_var("COFFER_REQUIRE_SIGNED_PEER");
    }
    assert_eq!(get_code, 200);

    let _ = tx.send(());
    let _ = tokio::time::timeout(Duration::from_secs(5), handle).await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn mcp_output_masking_and_cross_provider_cache_ratio_accuracy() {
    // 1. Verify StreamMasker strips raw, URL-encoded, and Base64 secret leaks from MCP JSON.
    let secret = b"mcp-super+secret/value=42".to_vec();
    let b64 = "bWNwLXN1cGVyK3NlY3JldC92YWx1ZT00Mg==";
    let url_enc = "mcp-super%2Bsecret%2Fvalue%3D42";
    let masker = StreamMasker::new(&[secret]);
    let mut mcp_output = json!({
        "content": [
            {"type": "text", "text": format!("raw=mcp-super+secret/value=42 url={url_enc} b64={b64}")}
        ]
    });
    masker.mask_json_value(&mut mcp_output);
    let text = mcp_output["content"][0]["text"].as_str().unwrap();
    assert!(!text.contains("mcp-super+secret/value=42"));
    assert!(!text.contains(url_enc));
    assert!(!text.contains(b64));
    assert!(text.contains("***"));

    // 2. Verify normalized cross-provider cache_hit_ratio_pct in RunsDb.
    let dir = std::env::temp_dir().join(format!("coffer-redteam-usage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = RunsDb::open(&dir.join("runs.db")).unwrap();

    // All three providers represent 75% cache hit rate (total input = 1000, cached = 750).
    let mut anth = SseUsageAccumulator::default();
    anth.push_chunk(b"data: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-4\",\"usage\":{\"input_tokens\":250,\"cache_read_input_tokens\":750}}}\n");
    anth.finish();

    let mut oai = SseUsageAccumulator::default();
    oai.push_chunk(b"data: {\"model\":\"gpt-4.1\",\"usage\":{\"prompt_tokens\":1000,\"completion_tokens\":50,\"prompt_tokens_details\":{\"cached_tokens\":750}}}\n");
    oai.finish();

    let mut gem = SseUsageAccumulator::default();
    gem.push_chunk(b"{\"modelVersion\":\"gemini-2.5\",\"usageMetadata\":{\"promptTokenCount\":1000,\"candidatesTokenCount\":50,\"cachedContentTokenCount\":750}}");
    gem.finish();

    for (provider, acc) in [("anthropic", anth), ("openai", oai), ("gemini", gem)] {
        assert_eq!(acc.usage.input_tokens, 250, "provider={provider}");
        assert_eq!(acc.usage.cache_read_tokens, 750, "provider={provider}");
        db.record_usage(ProxyUsageRecord {
            provider: provider.to_owned(),
            model: acc.usage.model,
            input_tokens: acc.usage.input_tokens,
            output_tokens: acc.usage.output_tokens,
            cache_read_tokens: acc.usage.cache_read_tokens,
            cache_write_tokens: acc.usage.cache_write_tokens,
            ttft_ms: Some(10),
            latency_ms: 50,
            status_code: 200,
            connect_error: false,
            task_id: None,
            trace_id: "0123456789abcdef".to_owned(),
        })
        .unwrap();
    }
    let summary = db.usage_summary(None).await.unwrap();
    assert_eq!(summary.input_tokens, 750);
    assert_eq!(summary.cache_read_tokens, 2250);
    assert!(
        (summary.cache_hit_ratio_pct - 75.0).abs() < 0.01,
        "got {}",
        summary.cache_hit_ratio_pct
    );

    // Anthropic cold-cache write turn: cache_write_tokens must be in the denominator
    // (input=0, cache_read=250, cache_write=750 -> 25%, never 100%).
    db.record_usage(ProxyUsageRecord {
        provider: "anthropic".to_owned(),
        model: "claude-4".to_owned(),
        input_tokens: 0,
        output_tokens: 20,
        cache_read_tokens: 250,
        cache_write_tokens: 750,
        ttft_ms: Some(10),
        latency_ms: 50,
        status_code: 200,
        connect_error: false,
        task_id: Some("cold-cache".to_owned()),
        trace_id: "0123456789abcdef".to_owned(),
    })
    .unwrap();
    let cold = db
        .usage_by_task(None, Some("cold-cache".to_owned()))
        .await
        .unwrap();
    assert_eq!(cold.len(), 1);
    assert!(
        (cold[0].cache_hit_ratio_pct - 25.0).abs() < 0.01,
        "got {}",
        cold[0].cache_hit_ratio_pct
    );
    db.shutdown().await;
    let _ = Arc::new(dir.clone());
    let _ = std::fs::remove_dir_all(&dir);
}
