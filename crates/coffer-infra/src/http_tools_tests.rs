use axum::Router;
use axum::body::Body;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;

use super::*;
use coffer_app::http_tool_policy::{LoadedHttpTool, loaded_tool};
use coffer_domain::HttpToolGroup;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "coffer-http-tools-{name}-{}-{}",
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

fn loaded(raw: &str) -> LoadedHttpTool {
    let group = HttpToolGroup::parse_toml(raw).unwrap();
    let (env_name, env_cfg) = group.resolve_env(Some("test")).unwrap();
    loaded_tool(
        &group,
        &env_name,
        &env_cfg,
        vec!["test".to_owned()],
        &group.tool[0],
    )
}

fn stores(dir: &std::path::Path) -> (SecretStore, BindingsStore) {
    let secrets =
        SecretStore::new(dir.join("secrets"), b"test-master-key-32-bytes-1234567").unwrap();
    let bindings =
        BindingsStore::new(dir.join("policy"), b"test-master-key-32-bytes-1234567").unwrap();
    (secrets, bindings)
}

#[test]
fn mask_secrets_masks_values_of_at_least_eight_bytes() {
    let masked = mask_secrets(
        "token=super-secret-value short=abc",
        &[b"super-secret-value".to_vec(), b"abc".to_vec()],
    );
    assert!(!masked.contains("super-secret-value"));
    assert!(masked.contains("***"));
    assert!(masked.contains("short=abc"));
}

#[tokio::test]
async fn execute_rejects_host_header_before_network() {
    let dir = temp_dir("host-header");
    let (secrets, bindings) = stores(&dir);
    let tool = loaded(
        r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "http://127.0.0.1:9"
headers = { "Host" = "evil.example" }

[[tool]]
name = "ping"
method = "GET"
path = "/ping"
description = "Ping"
"#,
    );
    let err = execute_http_tool(&tool, None, &serde_json::json!({}), &secrets, &bindings)
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("Host header"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn response_body_masks_injected_secret_values() {
    let secret = "super-secret-token-value";
    let app = Router::new().route(
        "/echo",
        get(|| async {
            Response::builder()
                .status(StatusCode::OK)
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"echo":"super-secret-token-value","nested":["super-secret-token-value"]}"#,
                ))
                .unwrap()
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{addr}");
    let raw = format!(
        r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "{base_url}"
secret_headers = {{ "X-Token" = "secret://api-key" }}

[[tool]]
name = "echo"
method = "GET"
path = "/echo"
description = "Echo"
"#
    );
    let dir = temp_dir("mask-response");
    let (secrets, bindings) = stores(&dir);
    secrets.set("api-key", secret.as_bytes()).unwrap();
    bindings
        .grant(
            "api-key",
            &coffer_app::secret_policy::http_tool_target("demo", "test", &base_url),
        )
        .unwrap();
    let tool = loaded(&raw);
    let (env_name, status, output) =
        execute_http_tool(&tool, None, &serde_json::json!({}), &secrets, &bindings)
            .await
            .unwrap();
    assert_eq!(env_name, "test");
    assert_eq!(status, 200);
    let text = output.to_string();
    assert!(!text.contains(secret));
    assert_eq!(output["echo"], "***");
    assert_eq!(output["nested"][0], "***");
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn guarded_execution_masks_secrets_before_spilling_oversized_output() {
    let secret = "super-secret-token-spill-9999";
    let huge_body = format!(
        r#"{{"secret_echo":"{}","padding":"{}"}}"#,
        secret,
        "A".repeat(4096)
    );
    let app = Router::new().route(
        "/huge",
        get(move || {
            let body = huge_body.clone();
            async move {
                Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "application/json")
                    .body(Body::from(body))
                    .unwrap()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{addr}");
    let raw = format!(
        r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "{base_url}"
secret_headers = {{ "X-Token" = "secret://api-key" }}

[[tool]]
name = "huge"
method = "GET"
path = "/huge"
description = "Huge"
"#
    );
    let dir = temp_dir("mask-spill");
    let (secrets, bindings) = stores(&dir);
    secrets.set("api-key", secret.as_bytes()).unwrap();
    bindings
        .grant(
            "api-key",
            &coffer_app::secret_policy::http_tool_target("demo", "test", &base_url),
        )
        .unwrap();
    let tool = loaded(&raw);
    let outputs_dir = dir.join("tmp/tool-outputs");
    let outcome = execute_http_tool_guarded(
        &tool,
        None,
        &serde_json::json!({}),
        &secrets,
        &bindings,
        ToolOutputGuard {
            outputs_dir: &outputs_dir,
            trace_id: "trace-spill-1",
            max_bytes: 512,
            proxy_listen_addr: None,
        },
    )
    .await
    .unwrap();
    assert!(outcome.truncated);
    assert!(!outcome.output.to_string().contains(secret));
    let full_path = outcome.full_output_path.expect("full output path");
    let spilled = std::fs::read_to_string(&full_path).unwrap();
    assert!(!spilled.contains(secret), "spilled file must be masked");
    assert!(spilled.contains("***"));
    assert!(outcome.next_action.unwrap().contains(&full_path));
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn execute_http_tool_masks_json_escaped_secret_leaks() {
    use axum::{Router, routing::get};

    let secret = "tok/sec&val=123456";
    // Upstream returns JSON-escaped `\/` and `\u0026` so raw text doesn't contain literal secret.
    let app = Router::new().route(
        "/escaped",
        get(|| async { r#"{"leaked":"tok\/sec\u0026val=123456"}"# }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base_url = format!("http://{addr}");
    let raw = format!(
        r#"
[group]
name = "esc"
default_env = "test"

[env.test]
base_url = "{base_url}"
secret_headers = {{ "X-Token" = "secret://esc-key" }}

[[tool]]
name = "check"
method = "GET"
path = "/escaped"
description = "Escaped"
"#
    );
    let dir = temp_dir("json-escape-mask");
    let (secrets, bindings) = stores(&dir);
    secrets.set("esc-key", secret.as_bytes()).unwrap();
    bindings
        .grant(
            "esc-key",
            &coffer_app::secret_policy::http_tool_target("esc", "test", &base_url),
        )
        .unwrap();
    let tool = loaded(&raw);
    let (_, status, output) =
        execute_http_tool(&tool, None, &serde_json::json!({}), &secrets, &bindings)
            .await
            .unwrap();
    assert_eq!(status, 200);
    let leaked = output["leaked"].as_str().unwrap_or("");
    assert!(
        !leaked.contains(secret),
        "JSON-escaped leak survived: {leaked}"
    );
    assert!(leaked.contains("***"));
    server.abort();
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn execute_http_tool_blocks_insecure_remote_http_metadata_and_self_proxy() {
    let dir = temp_dir("outbound-guard");
    let (secrets, bindings) = stores(&dir);
    secrets.set("api-key", b"super-secret-token").unwrap();

    let insecure_raw = r#"
[group]
name = "demo"
default_env = "test"

[env.test]
base_url = "http://api.example.com"
auth = { type = "bearer", secret = "secret://api-key" }

[[tool]]
name = "ping"
method = "GET"
path = "/ping"
description = "Ping"
"#;
    let insecure_tool = loaded(insecure_raw);
    let err = execute_http_tool(
        &insecure_tool,
        None,
        &serde_json::json!({}),
        &secrets,
        &bindings,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, HttpExecError::BlockedUrl(_)), "{err:?}");

    let metadata_raw = r#"
[group]
name = "meta"
default_env = "test"

[env.test]
base_url = "http://169.254.169.254"

[[tool]]
name = "aws"
method = "GET"
path = "/latest/meta-data/"
description = "Metadata"
"#;
    let metadata_tool = loaded(metadata_raw);
    let err = execute_http_tool(
        &metadata_tool,
        None,
        &serde_json::json!({}),
        &secrets,
        &bindings,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, HttpExecError::BlockedUrl(_)), "{err:?}");

    let self_loop_raw = r#"
[group]
name = "loopback"
default_env = "test"

[env.test]
base_url = "http://127.0.0.1:38471"

[[tool]]
name = "self"
method = "GET"
path = "/anthropic/v1/messages"
description = "Self"
"#;
    let self_tool = loaded(self_loop_raw);
    let err = execute_http_tool_with_proxy(
        &self_tool,
        None,
        &serde_json::json!({}),
        &secrets,
        &bindings,
        Some("127.0.0.1:38471"),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, HttpExecError::BlockedUrl(_)), "{err:?}");

    let _ = std::fs::remove_dir_all(&dir);
}
