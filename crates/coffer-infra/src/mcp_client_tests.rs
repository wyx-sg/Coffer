use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use super::*;
use crate::bindings_store::BindingsStore;
use crate::mcp_config::{McpServerConfig, McpTransportConfig};
use crate::secret_store::SecretStore;
use coffer_domain::RiskLevel;
use serde_json::json;

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "coffer-mcp-client-{name}-{}-{}",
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

#[tokio::test]
async fn spawn_rejects_dangerous_env_vars() {
    let dir = temp_dir("deny-env");
    let (secrets, bindings) = stores(&dir);
    for key in [
        "PATH",
        "LD_PRELOAD",
        "DYLD_INSERT_LIBRARIES",
        "NODE_OPTIONS",
        "PYTHONPATH",
        "RUBYOPT",
        "PERL5OPT",
        "BASH_ENV",
        "ENV",
        "IFS",
        "HTTPS_PROXY",
    ] {
        let env = BTreeMap::from([(key.to_owned(), "x".to_owned())]);
        let failed =
            StdioMcpProcess::spawn("/bin/sh", &[], &env, &secrets, &bindings, "target", None)
                .await
                .err()
                .unwrap();
        assert!(failed.to_string().contains(key), "{key}: {failed}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn spawn_rejects_unapproved_zero_secret_stdio_server() {
    let dir = temp_dir("zero-secret-gate");
    let (secrets, bindings) = stores(&dir);
    let env = BTreeMap::new();
    let err = StdioMcpProcess::spawn("/bin/sh", &[], &env, &secrets, &bindings, "target", None)
        .await
        .err()
        .unwrap();
    assert!(
        matches!(err, McpTransportError::BindingRequired { ref secret, .. } if secret == MCP_STDIO_EXEC_BINDING),
        "expected BindingRequired for zero-secret stdio MCP, got: {err}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn rpc_call_skips_notifications_updates_last_used_on_success_and_times_out() {
    let dir = temp_dir("rpc-behavior");
    let (secrets, bindings) = stores(&dir);
    bindings.grant(MCP_STDIO_EXEC_BINDING, "target").unwrap();
    let script = r#"
IFS= read -r line
printf '{"jsonrpc":"2.0","method":"notifications/message","params":{}}\n'
printf '{"jsonrpc":"2.0","id":1,"result":{}}\n'
IFS= read -r line
printf '\n'
printf '{"jsonrpc":"2.0","method":"notifications/progress","params":{"n":1}}\n'
printf '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo","description":"Echo"}]}}\n'
IFS= read -r line
sleep 2
"#;
    let env = BTreeMap::new();
    let mut proc = StdioMcpProcess::spawn(
        "/bin/sh",
        &["-c".to_owned(), script.to_owned()],
        &env,
        &secrets,
        &bindings,
        "target",
        None,
    )
    .await
    .unwrap();
    let before = proc.last_used;
    tokio::time::sleep(Duration::from_millis(5)).await;
    let tools = proc.list_tools("srv").await.unwrap();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0].name, "echo");
    assert!(proc.last_used > before);

    let before_timeout = proc.last_used;
    proc.timeout_override = Some(Duration::from_millis(100));
    let err = proc.call_tool("echo", json!({})).await.unwrap_err();
    assert!(err.to_string().contains("timed out"), "{err}");
    assert!(proc.is_dead());
    assert_eq!(proc.last_used, before_timeout);
    proc.terminate().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn bounded_line_reader_rejects_oversized_lines() {
    use tokio::io::AsyncWriteExt;

    let (client, mut server) = tokio::io::duplex(64);
    let writer = tokio::spawn(async move {
        let _ = server.write_all(b"0123456789\nnext\n").await;
    });
    let mut reader = tokio::io::BufReader::new(client);
    let err = read_bounded_line(&mut reader, 8).await.unwrap_err();
    assert!(err.to_string().contains("exceeded"), "{err}");
    writer.await.unwrap();
}

#[tokio::test]
async fn pool_deduplicates_concurrent_spawns_and_evicts_server_leases() {
    let dir = temp_dir("pool-dedup");
    let (secrets, bindings) = stores(&dir);
    let marker = dir.join("spawned.txt");
    let script = format!(
        "echo start >> {}\nIFS= read -r line\nprintf '{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{}}}}\\n'\nIFS= read -r line\nsleep 2\n",
        marker.display()
    );
    let cfg = McpServerConfig {
        name: "srv".to_owned(),
        enabled: None,
        transport: McpTransportConfig::Stdio {
            command: "/bin/sh".to_owned(),
            args: vec!["-c".to_owned(), script],
            env: BTreeMap::new(),
        },
    };
    let target = coffer_app::secret_policy::mcp_target(&cfg.name, &cfg.transport);
    bindings.grant(MCP_STDIO_EXEC_BINDING, &target).unwrap();
    let pool = Arc::new(McpSessionPool::new(Duration::from_secs(60)));
    let (a, b) = tokio::join!(
        pool.get_or_spawn("sess", &cfg, &secrets, &bindings),
        pool.get_or_spawn("sess", &cfg, &secrets, &bindings)
    );
    let a = a.unwrap();
    let b = b.unwrap();
    assert!(Arc::ptr_eq(&a, &b));
    let spawned = std::fs::read_to_string(&marker).unwrap();
    assert_eq!(spawned.lines().count(), 1);

    pool.evict_server("srv").await;
    let fresh = pool
        .get_or_spawn("sess", &cfg, &secrets, &bindings)
        .await
        .unwrap();
    assert!(!Arc::ptr_eq(&a, &fresh));
    let spawned = std::fs::read_to_string(&marker).unwrap();
    assert_eq!(spawned.lines().count(), 2);
    pool.terminate_all().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unmarked_mcp_tool_defaults_to_write_and_annotations_classify_correctly() {
    let unmarked = parse_mcp_tool("srv", &json!({"name": "run"})).unwrap();
    assert_eq!(unmarked.risk, RiskLevel::Write);

    let ro = parse_mcp_tool(
        "srv",
        &json!({"name": "get", "annotations": {"readOnlyHint": true}}),
    )
    .unwrap();
    assert_eq!(ro.risk, RiskLevel::Read);

    let del = parse_mcp_tool(
        "srv",
        &json!({"name": "drop", "annotations": {"destructiveHint": true, "readOnlyHint": true}}),
    )
    .unwrap();
    assert_eq!(del.risk, RiskLevel::Destructive);
}
