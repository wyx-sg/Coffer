#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Dual-socket `--release` smoke test verifying:
//! - Control-plane GET routes (`/v1/secrets`, `/v1/tools`, `/v1/doctor`, `/v1/mcp`, `/v1/providers`,
//!   `/v1/sync/status`, `/v1/channels`) return 200 on `admin.sock` (no 404 regression).
//! - Admin routes return 404 on `agent.sock` and `daemon.sock` (physical dual-socket split).
//! - In `--release` builds (without `debug_assertions` or `e2e`), unsigned peers calling ANY
//!   non-GET/HEAD mutation on `admin.sock` are default-denied with `403 peer_not_authorized`.

use std::path::{Path, PathBuf};
use std::time::Duration;

use coffer_infra::CofferPaths;
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;
use tokio::sync::oneshot;

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coffer-rel-smoke-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

async fn send_uds(sock: &Path, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let stream = UnixStream::connect(sock)
        .await
        .expect("connect to daemon socket");
    let io = TokioIo::new(stream);
    let (mut sender, conn) = hyper::client::conn::http1::handshake(io)
        .await
        .expect("http1 handshake");
    let conn_task = tokio::spawn(async move {
        let _ = conn.await;
    });
    let mut builder = hyper::Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost");
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let req = builder
        .body(Full::new(Bytes::from(body.unwrap_or("").to_owned())))
        .expect("build request");
    let resp = sender.send_request(req).await.expect("send request");
    let status = resp.status().as_u16();
    let collected = resp.into_body().collect().await.expect("read body");
    conn_task.abort();
    (
        status,
        String::from_utf8_lossy(&collected.to_bytes()).into_owned(),
    )
}

async fn wait_for_socket(sock: &Path) {
    for _ in 0..80 {
        if sock.exists() && UnixStream::connect(sock).await.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("socket {} never became ready", sock.display());
}

#[tokio::test]
async fn release_dual_socket_smoke_routes_and_default_deny() {
    let home = tmp_home("dual");
    let paths = CofferPaths::new(home.clone());
    let key = [0x42u8; 32];
    let (tx, rx) = oneshot::channel::<()>();

    let server_paths = paths.clone();
    let server = tokio::spawn(async move {
        coffer_daemon::serve_uds(server_paths, &key, async move {
            let _ = rx.await;
        })
        .await
    });

    wait_for_socket(&paths.admin_sock()).await;
    wait_for_socket(&paths.agent_sock()).await;
    wait_for_socket(&paths.group_sock()).await;

    // 1. Read-only control-plane CLI routes return 200 on admin.sock (no release 404 regression).
    for route in [
        "/v1/status",
        "/v1/doctor",
        "/v1/secrets",
        "/v1/tools",
        "/v1/mcp",
        "/v1/providers",
        "/v1/sync/status",
        "/v1/channels",
        "/v1/service/login",
    ] {
        let (status, body) = send_uds(&paths.admin_sock(), "GET", route, None).await;
        assert_eq!(status, 200, "GET {route} on admin.sock failed: {body}");
    }

    // 2. Agent data plane serves status/doctor/tools and isolates admin-only routes (404).
    for route in ["/v1/status", "/v1/doctor", "/v1/tools"] {
        let (status, body) = send_uds(&paths.agent_sock(), "GET", route, None).await;
        assert_eq!(status, 200, "GET {route} on agent.sock failed: {body}");
    }
    let (status, _) = send_uds(&paths.daemon_sock(), "GET", "/v1/status", None).await;
    assert_eq!(
        status, 200,
        "daemon.sock compat symlink should serve status"
    );

    for (method, route, body) in [
        ("GET", "/v1/secrets", None),
        (
            "POST",
            "/v1/secrets",
            Some(r#"{"name":"k","value":"secret-value-1234"}"#),
        ),
        ("POST", "/v1/sync/pause", Some(r#"{"paused":true}"#)),
        ("POST", "/v1/admin/shutdown", Some("{}")),
    ] {
        let (status, resp) = send_uds(&paths.agent_sock(), method, route, body).await;
        assert_eq!(
            status, 404,
            "{method} {route} must be absent (404) on agent.sock: {resp}"
        );
    }

    // 3. In true --release builds (cfg!(not(any(debug_assertions, feature = "e2e")))),
    //    admin.sock MUST default-deny every non-GET/HEAD write from an unsigned peer natively.
    if cfg!(not(any(debug_assertions, feature = "e2e"))) {
        for (method, route, body) in [
            (
                "POST",
                "/v1/secrets",
                Some(r#"{"name":"k","value":"secret-value-1234"}"#),
            ),
            ("POST", "/v1/sync/pause", Some(r#"{"paused":true}"#)),
            ("POST", "/v1/skills/adopt", Some("{}")),
            ("PUT", "/v1/preferences", Some(r#"{"editor":"Zed"}"#)),
            ("POST", "/v1/admin/shutdown", Some("{}")),
        ] {
            let (status, resp) = send_uds(&paths.admin_sock(), method, route, body).await;
            assert_eq!(
                status, 403,
                "release admin.sock must default-deny {method} {route}: {resp}"
            );
            assert!(
                resp.contains("peer_not_authorized"),
                "expected peer_not_authorized for {method} {route}, got {resp}"
            );
        }
    }

    let _ = tx.send(());
    let server_res = tokio::time::timeout(Duration::from_secs(5), server)
        .await
        .expect("daemon shutdown timeout")
        .expect("daemon join");
    assert!(
        server_res.is_ok(),
        "daemon exited with error: {server_res:?}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
