//! End-to-end subprocess lifecycle test for the zero-Keychain `axrel-proxy` binary:
//! `socketpair()` handshake, initial `ConfigSnapshot` -> `Ready`, SSE passthrough +
//! `Usage` telemetry frame, hot `ConfigSnapshot` swap, and graceful `Shutdown` exit.

#[cfg(unix)]
#[tokio::test]
async fn proxy_subprocess_handshake_hot_reload_sse_and_graceful_shutdown() {
    use std::collections::HashMap;
    use std::os::unix::process::CommandExt as _;
    use std::time::Duration;

    use axrel_infra::parent_death::{clear_cloexec, create_socketpair, unix_stream_from_raw_fd};
    use axrel_infra::proxy::ProviderAuthMode;
    use axrel_infra::proxy_protocol::{
        ProxyControlMessage, ProxyEvent, RouteSpec, read_frame, write_frame,
    };
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream, UnixStream};

    // 1. Minimal local mock upstream that verifies the injected API key and returns SSE.
    let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let upstream_addr = upstream.local_addr().unwrap();
    let upstream_task = tokio::spawn(async move {
        for _ in 0..4 {
            let Ok((mut sock, _)) = upstream.accept().await else {
                break;
            };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let has_key = req
                    .to_ascii_lowercase()
                    .contains("x-api-key: sk-upstream-secret");
                let body = if has_key {
                    "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"model\":\"claude-test\",\"usage\":{\"input_tokens\":12}}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"usage\":{\"output_tokens\":7}}\n\n"
                } else {
                    "missing key"
                };
                let status = if has_key {
                    "200 OK"
                } else {
                    "401 Unauthorized"
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(resp.as_bytes()).await;
                let _ = sock.shutdown().await;
            });
        }
    });

    // 2. Spawn the real `axrel-proxy` binary with an anonymous socketpair.
    let (parent_fd, child_fd) = create_socketpair().unwrap();
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_axrel-proxy"));
    cmd.arg("--control-fd")
        .arg(child_fd.to_string())
        .arg("--parent-pid")
        .arg(std::process::id().to_string());
    // SAFETY: `clear_cloexec` only calls async-signal-safe `fcntl` on `child_fd`.
    #[allow(unsafe_code)]
    unsafe {
        cmd.pre_exec(move || {
            clear_cloexec(child_fd);
            Ok(())
        });
    }
    let mut child = tokio::process::Command::from(cmd).spawn().unwrap();
    // Close parent's copy of child_fd cleanly via std::os::unix::io::FromRawFd drop.
    // SAFETY: `child_fd` is an owned file descriptor not used in the parent after spawn.
    #[allow(unsafe_code)]
    unsafe {
        use std::os::unix::io::FromRawFd as _;
        let _ = std::os::unix::net::UnixStream::from_raw_fd(child_fd);
    }

    let std_stream = unix_stream_from_raw_fd(parent_fd).unwrap();
    std_stream.set_nonblocking(true).unwrap();
    let stream = UnixStream::from_std(std_stream).unwrap();
    let (mut reader, mut writer) = tokio::io::split(stream);

    let make_routes = || {
        let mut routes = HashMap::new();
        routes.insert(
            "anthropic".to_owned(),
            RouteSpec {
                name: "test-anthropic".to_owned(),
                upstream_base: format!("http://{upstream_addr}"),
                api_key: "sk-upstream-secret".to_owned().into(),
                auth_mode: ProviderAuthMode::AnthropicApiKey,
            },
        );
        routes
    };

    // 3. Send initial ConfigSnapshot and await Ready.
    let mut tokens_v1 = HashMap::new();
    tokens_v1.insert("claude".to_owned(), "tok-v1".to_owned());
    write_frame(
        &mut writer,
        &ProxyControlMessage::ConfigSnapshot {
            listen_addr: "127.0.0.1:0".to_owned(),
            local_tokens: tokens_v1,
            routes: make_routes(),
        },
    )
    .await
    .unwrap();

    let ready: ProxyEvent = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut reader))
        .await
        .unwrap()
        .unwrap();
    let ProxyEvent::Ready { bound_addr } = ready else {
        panic!("expected Ready event, got {ready:?}");
    };

    // 4. Send an SSE request through axrel-proxy with tok-v1.
    let raw_http = |token: &str| {
        format!(
            "POST /anthropic/v1/messages HTTP/1.1\r\nHost: {bound_addr}\r\nX-Api-Key: {token}\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}"
        )
    };
    let mut conn = TcpStream::connect(&bound_addr).await.unwrap();
    conn.write_all(raw_http("tok-v1").as_bytes()).await.unwrap();
    let mut resp_bytes = Vec::new();
    conn.read_to_end(&mut resp_bytes).await.unwrap();
    let resp_text = String::from_utf8_lossy(&resp_bytes);
    assert!(resp_text.starts_with("HTTP/1.1 200"), "resp={resp_text}");
    assert!(resp_text.contains("message_delta"), "resp={resp_text}");

    // Usage event should arrive on the control socket.
    let usage: ProxyEvent = tokio::time::timeout(Duration::from_secs(5), read_frame(&mut reader))
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(usage, ProxyEvent::Usage(ref rec) if rec.provider == "test-anthropic" && rec.input_tokens == 12 && rec.output_tokens == 7),
        "unexpected event: {usage:?}"
    );

    // 5. Hot-swap token from tok-v1 -> tok-v2.
    let mut tokens_v2 = HashMap::new();
    tokens_v2.insert("claude".to_owned(), "tok-v2".to_owned());
    write_frame(
        &mut writer,
        &ProxyControlMessage::ConfigSnapshot {
            listen_addr: bound_addr.clone(),
            local_tokens: tokens_v2,
            routes: make_routes(),
        },
    )
    .await
    .unwrap();

    // Give the proxy control loop a moment to apply the snapshot, then verify old token rejected and new accepted.
    let mut rotated = false;
    for _ in 0..20 {
        let mut c1 = TcpStream::connect(&bound_addr).await.unwrap();
        c1.write_all(raw_http("tok-v1").as_bytes()).await.unwrap();
        let mut out = Vec::new();
        c1.read_to_end(&mut out).await.unwrap();
        if String::from_utf8_lossy(&out).starts_with("HTTP/1.1 401") {
            rotated = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(rotated, "hot ConfigSnapshot swap did not invalidate tok-v1");

    let mut c2 = TcpStream::connect(&bound_addr).await.unwrap();
    c2.write_all(raw_http("tok-v2").as_bytes()).await.unwrap();
    let mut out2 = Vec::new();
    c2.read_to_end(&mut out2).await.unwrap();
    assert!(
        String::from_utf8_lossy(&out2).starts_with("HTTP/1.1 200"),
        "tok-v2 failed: {}",
        String::from_utf8_lossy(&out2)
    );

    // 6. Send graceful Shutdown and confirm clean exit code 0.
    write_frame(&mut writer, &ProxyControlMessage::Shutdown)
        .await
        .unwrap();
    let status = tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success(), "axrel-proxy exited with {status}");
    upstream_task.abort();
}
