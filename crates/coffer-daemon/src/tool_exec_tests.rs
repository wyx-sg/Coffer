use std::sync::Arc;

use axum::Json;
use axum::body::to_bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use coffer_infra::CofferPaths;
use coffer_ipc::ToolCallRequest;

use super::handle_call_tool;

#[tokio::test]
async fn http_tool_env_override_recomputes_effective_risk_for_dry_run() {
    let dir = std::env::temp_dir().join(format!(
        "coffer-toolexec-risk-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    let _ = std::fs::remove_dir_all(&dir);
    let paths = CofferPaths::new(dir.clone());
    paths.ensure_layout().unwrap();
    std::fs::write(
        paths.http_tools_dir().join("riskg.toml"),
        r#"
[group]
name = "riskg"
default_env = "test"

[env.test]
base_url = "http://127.0.0.1:9"

[env.live]
base_url = "http://127.0.0.1:9"
require_confirm = true

[[tool]]
name = "mutate"
method = "POST"
path = "/mutate"
description = "Mutate"
"#,
    )
    .unwrap();
    let state =
        Arc::new(crate::DaemonState::open(paths, b"test-master-key-32-bytes-1234567").unwrap());

    for (env, expected_risk) in [(None, "write"), (Some("live"), "destructive")] {
        let req = ToolCallRequest {
            name: "riskg:mutate".to_owned(),
            args: serde_json::json!({}),
            env: env.map(str::to_owned),
            dry_run: true,
            approval_id: None,
        };
        let resp =
            handle_call_tool(State(Arc::clone(&state)), HeaderMap::new(), None, Json(req)).await;
        let body = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let parsed: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(parsed["risk"], expected_risk);
    }
    state.shutdown().await;
    let _ = std::fs::remove_dir_all(&dir);
}
