use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::post;

use super::*;
use crate::bindings_store::BindingsStore;
use crate::mcp_config::{McpServerConfig, McpTransportConfig};
use crate::mcp_http_pool::HttpMcpSessionPool;
use crate::secret_store::SecretStore;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "axrel-mcp-http-{name}-{}-{}",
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

fn stores(dir: &std::path::Path) -> (SecretStore, BindingsStore) {
    let secrets =
        SecretStore::new(dir.join("secrets"), b"test-master-key-32-bytes-1234567").unwrap();
    let bindings =
        BindingsStore::new(dir.join("policy"), b"test-master-key-32-bytes-1234567").unwrap();
    (secrets, bindings)
}

#[test]
fn redacts_secret_headers_preserving_scheme_prefix() {
    assert_eq!(
        redact_header_value("Bearer secret://api-token"),
        "Bearer [REDACTED secret://api-token]"
    );
    assert_eq!(redact_header_value("static"), "static");
}

#[tokio::test]
async fn build_request_fails_closed_when_secret_resolution_fails() {
    let dir = temp_dir("secret-header");
    let (secrets, _) = stores(&dir);
    let session = HttpMcpSession {
        url: "http://127.0.0.1:9/mcp".to_owned(),
        raw_headers: BTreeMap::from([(
            "Authorization".to_owned(),
            "Bearer secret://missing-token".to_owned(),
        )]),
        session_id: None,
        next_id: 1,
        client: reqwest::Client::new(),
        last_used: Instant::now(),
    };
    let err = session.build_request("{}", &secrets).unwrap_err();
    assert!(
        err.to_string().contains("secret header resolution failed"),
        "{err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn sse_parser_handles_split_utf8_chunks_and_multiline_data() {
    let schema = r#"{"jsonrpc":"2.0","id":7,"#;
    let body = r#""result":{"text":"查询成功"}}"#;
    let frame = format!("event: message\r\ndata: {schema}\r\ndata: {body}\r\n\r\n");
    let raw = frame.into_bytes();
    let chunks: Arc<Vec<Vec<u8>>> = Arc::new(raw.chunks(3).map(<[u8]>::to_vec).collect());
    let app = Router::new().route(
        "/mcp",
        post(move || {
            let chunks = (*Arc::clone(&chunks)).clone();
            async move {
                let stream = futures_util::stream::iter(
                    chunks
                        .into_iter()
                        .map(|chunk| Ok::<_, std::io::Error>(bytes::Bytes::from(chunk))),
                );
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/event-stream")
                    .body(Body::from_stream(stream))
                    .unwrap()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let resp = client
        .post(format!("http://{addr}/mcp"))
        .body("{}")
        .send()
        .await
        .unwrap();
    let value = parse_sse_response(resp, 7).await.unwrap();
    assert_eq!(value["text"], "查询成功");
    server.abort();
}

async fn handle_mcp(
    State((initializes, _)): State<(Arc<AtomicUsize>, Arc<AtomicUsize>)>,
    body: bytes::Bytes,
) -> Response {
    if String::from_utf8_lossy(&body).contains("\"method\":\"initialize\"") {
        initializes.fetch_add(1, Ordering::SeqCst);
        return Response::builder()
            .status(StatusCode::OK)
            .header("content-type", "application/json")
            .header("mcp-session-id", "sess-1")
            .body(Body::from(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#))
            .unwrap();
    }
    Response::builder()
        .status(StatusCode::ACCEPTED)
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn http_pool_deduplicates_concurrent_connects() {
    let dir = temp_dir("pool-dedup");
    let (secrets, bindings) = stores(&dir);
    let initializes = Arc::new(AtomicUsize::new(0));
    let state = (Arc::clone(&initializes), Arc::new(AtomicUsize::new(0)));
    let app = Router::new()
        .route("/mcp", post(handle_mcp))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let cfg = McpServerConfig {
        name: "remote".to_owned(),
        enabled: None,
        transport: McpTransportConfig::Http {
            url: format!("http://{addr}/mcp"),
            headers: BTreeMap::new(),
            allow_insecure_http: false,
        },
    };
    let pool = Arc::new(HttpMcpSessionPool::new(Duration::from_secs(60)));
    let (a, b) = tokio::join!(
        pool.get_or_connect("sess", &cfg, &secrets, &bindings),
        pool.get_or_connect("sess", &cfg, &secrets, &bindings)
    );
    let a = a.unwrap();
    let b = b.unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    assert_eq!(initializes.load(Ordering::SeqCst), 1);
    pool.invalidate("sess", "remote").await;
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn http_mcp_blocks_insecure_remote_http_metadata_and_self_proxy() {
    let dir = temp_dir("mcp-ssrf");
    let (secrets, bindings) = stores(&dir);
    secrets.set("mcp-tok", b"secret-mcp-token").unwrap();
    let headers = BTreeMap::from([(
        "Authorization".to_owned(),
        "Bearer secret://mcp-tok".to_owned(),
    )]);
    let insecure_url = "http://mcp.example.com/mcp";
    let target = axrel_app::secret_policy::mcp_http_target("remote", insecure_url);
    bindings.grant("mcp-tok", &target).unwrap();

    let err = HttpMcpSession::connect_with_policy(
        insecure_url,
        &headers,
        &secrets,
        &bindings,
        &target,
        false,
        None,
    )
    .await
    .err()
    .expect("insecure remote http must fail");
    assert!(err.to_string().contains("plaintext http://"), "{err}");

    let err = HttpMcpSession::connect_with_policy(
        "http://169.254.169.254/latest/meta-data/",
        &BTreeMap::new(),
        &secrets,
        &bindings,
        "mcp:meta:http:http://169.254.169.254:80",
        true,
        None,
    )
    .await
    .err()
    .expect("metadata IP must fail");
    assert!(err.to_string().contains("metadata"), "{err}");

    let err = HttpMcpSession::connect_with_policy(
        "http://127.0.0.1:38471/anthropic/v1",
        &BTreeMap::new(),
        &secrets,
        &bindings,
        "mcp:loop:http:http://127.0.0.1:38471",
        true,
        Some("127.0.0.1:38471"),
    )
    .await
    .err()
    .expect("self proxy loop must fail");
    assert!(err.to_string().contains("self-loop"), "{err}");

    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn mcp_session_pools_enforce_cap_reclaim_and_invalidation() {
    use crate::mcp_http_pool::McpSessionPool;

    let dir = temp_dir("pool-cap");
    let (secrets, bindings) = stores(&dir);
    let initializes = Arc::new(AtomicUsize::new(0));
    let state = (Arc::clone(&initializes), Arc::new(AtomicUsize::new(0)));
    let app = Router::new()
        .route("/mcp", post(handle_mcp))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let http_cfg = McpServerConfig {
        name: "demo".to_owned(),
        transport: McpTransportConfig::Http {
            url: format!("http://{addr}/mcp"),
            headers: BTreeMap::new(),
            allow_insecure_http: true,
        },
        enabled: Some(true),
    };

    let http_pool = HttpMcpSessionPool::new(Duration::from_millis(15)).with_max_sessions(1);
    let s1 = http_pool
        .get_or_connect("sess-1", &http_cfg, &secrets, &bindings)
        .await
        .unwrap();
    assert_eq!(initializes.load(Ordering::SeqCst), 1);
    let s1_again = http_pool
        .get_or_connect("sess-1", &http_cfg, &secrets, &bindings)
        .await
        .unwrap();
    assert!(Arc::ptr_eq(&s1, &s1_again));
    let err = http_pool
        .get_or_connect("sess-2", &http_cfg, &secrets, &bindings)
        .await
        .err()
        .expect("pool cap must reject 2nd distinct session");
    assert!(err.to_string().contains("pool limit (1) reached"), "{err}");
    assert_eq!(initializes.load(Ordering::SeqCst), 1);

    tokio::time::sleep(Duration::from_millis(25)).await;
    assert_eq!(http_pool.reclaim_idle().await, 1);
    assert!(
        http_pool
            .get_or_connect("sess-2", &http_cfg, &secrets, &bindings)
            .await
            .is_ok()
    );
    http_pool.invalidate_server("demo").await;
    http_pool.invalidate_all().await;

    let stdio_pool = McpSessionPool::new(Duration::from_secs(10)).with_max_sessions(1);
    assert_eq!(stdio_pool.reclaim_idle().await, 0);

    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}
