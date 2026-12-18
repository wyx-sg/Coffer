//! Lightweight custom MCP JSON-RPC 2.0 transport (stdio & Streamable HTTP)
//! with `COFFER_TOOL_SESSION` lease isolation and idle TTL reclamation.

use std::collections::HashMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use coffer_domain::{RequestState, RiskLevel};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;

use crate::binding_targets::mcp_target;
use crate::bindings_store::BindingsStore;
use crate::env_hardening::STRIPPED_PROXY_ENV_VARS;
use crate::mcp_config::{McpServerConfig, McpTransportConfig};
use crate::secret_store::SecretStore;

#[derive(Debug, Error)]
pub enum McpTransportError {
    #[error("mcp transport error ({state:?}): {message}")]
    Transport {
        state: RequestState,
        message: String,
    },
    #[error("mcp server returned error: {0}")]
    RpcError(String),
    #[error("mcp authentication rejected: {0}")]
    AuthRejected(String),
    #[error("mcp session expired: {0}")]
    SessionExpired(String),
    #[error("secret binding required for secret://{secret} → {target}")]
    BindingRequired { secret: String, target: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredMcpTool {
    pub server: String,
    pub name: String,
    pub description: String,
    pub input_schema: Option<Value>,
    pub risk: RiskLevel,
}

/// Stateful stdio MCP subprocess bound to a `(session_id, server_name)` lease.
pub struct StdioMcpProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
    last_used: Instant,
}

impl StdioMcpProcess {
    pub async fn spawn(
        command: &str,
        args: &[String],
        env_map: &std::collections::BTreeMap<String, String>,
        secrets: &SecretStore,
        bindings: &BindingsStore,
        target: &str,
        log_path: Option<&std::path::Path>,
    ) -> Result<Self, McpTransportError> {
        let mut cmd = Command::new(command);
        cmd.args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if log_path.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .kill_on_drop(true);
        let mut secret_patterns: Vec<Vec<u8>> = Vec::new();
        for var in STRIPPED_PROXY_ENV_VARS {
            cmd.env_remove(var);
        }
        for (k, v) in env_map {
            if let Some(name) = v.strip_prefix("secret://") {
                if !bindings.is_bound(name, target) {
                    return Err(McpTransportError::BindingRequired {
                        secret: name.to_owned(),
                        target: target.to_owned(),
                    });
                }
                let bytes = secrets
                    .get(name)
                    .map_err(|e| McpTransportError::Transport {
                        state: RequestState::NotSent,
                        message: e.to_string(),
                    })?;
                secret_patterns.push(bytes.to_vec());
                cmd.env(k, String::from_utf8_lossy(&bytes).as_ref());
            } else {
                cmd.env(k, v);
            }
        }

        let mut child = cmd.spawn().map_err(|e| McpTransportError::Transport {
            state: RequestState::NotSent,
            message: format!("failed to spawn '{command}': {e}"),
        })?;
        if let Some(log_path) = log_path
            && let Some(stderr) = child.stderr.take()
        {
            let path = log_path.to_path_buf();
            // Upstream stderr is isolated and masked in a dedicated log file.
            tokio::spawn(async move {
                crate::logging::pump_upstream_stderr(stderr, path, secret_patterns).await;
            });
        }
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| McpTransportError::Transport {
                state: RequestState::NotSent,
                message: "child stdin unavailable".to_owned(),
            })?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| McpTransportError::Transport {
                state: RequestState::NotSent,
                message: "child stdout unavailable".to_owned(),
            })?;

        let mut proc = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            next_id: 1,
            last_used: Instant::now(),
        };
        proc.initialize().await?;
        Ok(proc)
    }

    async fn initialize(&mut self) -> Result<(), McpTransportError> {
        let _ = self
            .rpc_call(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "coffer", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        let notif = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";
        let _ = self.stdin.write_all(notif.as_bytes()).await;
        let _ = self.stdin.flush().await;
        Ok(())
    }

    pub async fn list_tools(
        &mut self,
        server_name: &str,
    ) -> Result<Vec<DiscoveredMcpTool>, McpTransportError> {
        let result = self.rpc_call("tools/list", json!({})).await?;
        let tools = result
            .get("tools")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(tools
            .into_iter()
            .filter_map(|t| parse_mcp_tool(server_name, &t))
            .collect())
    }

    pub async fn call_tool(
        &mut self,
        tool_name: &str,
        arguments: Value,
    ) -> Result<Value, McpTransportError> {
        self.rpc_call(
            "tools/call",
            json!({ "name": tool_name, "arguments": arguments }),
        )
        .await
    }

    async fn rpc_call(&mut self, method: &str, params: Value) -> Result<Value, McpTransportError> {
        self.last_used = Instant::now();
        let id = self.next_id;
        self.next_id += 1;
        let payload = format!(
            "{}\n",
            serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": id,
                "method": method,
                "params": params,
            }))
            .map_err(|e| McpTransportError::Transport {
                state: RequestState::NotSent,
                message: e.to_string(),
            })?
        );

        // Once bytes enter the OS pipe, any subsequent failure is conservatively `SentUnknown`.
        self.stdin
            .write_all(payload.as_bytes())
            .await
            .map_err(|e| McpTransportError::Transport {
                state: RequestState::SentUnknown,
                message: format!("stdio write error: {e}"),
            })?;
        self.stdin
            .flush()
            .await
            .map_err(|e| McpTransportError::Transport {
                state: RequestState::SentUnknown,
                message: format!("stdio flush error: {e}"),
            })?;

        let mut line = String::new();
        let n =
            self.stdout
                .read_line(&mut line)
                .await
                .map_err(|e| McpTransportError::Transport {
                    state: RequestState::SentUnknown,
                    message: format!("stdio read error: {e}"),
                })?;
        if n == 0 {
            return Err(McpTransportError::Transport {
                state: RequestState::SentUnknown,
                message: "upstream MCP server closed stdout".to_owned(),
            });
        }
        let resp: Value =
            serde_json::from_str(&line).map_err(|e| McpTransportError::Transport {
                state: RequestState::SentUnknown,
                message: format!("invalid JSON-RPC response: {e}"),
            })?;
        if let Some(err) = resp.get("error") {
            return Err(McpTransportError::RpcError(err.to_string()));
        }
        Ok(resp.get("result").cloned().unwrap_or(Value::Null))
    }

    pub async fn terminate(&mut self) {
        let _ = self.child.kill().await;
    }
}

type LeaseMap = HashMap<(String, String), Arc<Mutex<StdioMcpProcess>>>;

/// Session-keyed pool for stateful upstream MCP subprocesses (`COFFER_TOOL_SESSION`).
pub struct McpSessionPool {
    leases: Mutex<LeaseMap>,
    idle_ttl: Duration,
    logs_root: Option<std::path::PathBuf>,
}

impl McpSessionPool {
    #[must_use]
    pub fn new(idle_ttl: Duration) -> Self {
        Self {
            leases: Mutex::new(HashMap::new()),
            idle_ttl,
            logs_root: None,
        }
    }

    #[must_use]
    pub fn with_logs_root(mut self, logs_root: std::path::PathBuf) -> Self {
        self.logs_root = Some(logs_root);
        self
    }

    pub async fn get_or_spawn(
        &self,
        session_id: &str,
        cfg: &McpServerConfig,
        secrets: &SecretStore,
        bindings: &BindingsStore,
    ) -> Result<Arc<Mutex<StdioMcpProcess>>, McpTransportError> {
        let key = (session_id.to_owned(), cfg.name.clone());
        {
            let guard = self.leases.lock().await;
            if let Some(existing) = guard.get(&key) {
                return Ok(Arc::clone(existing));
            }
        }
        let McpTransportConfig::Stdio { command, args, env } = &cfg.transport else {
            return Err(McpTransportError::Transport {
                state: RequestState::NotSent,
                message: "HTTP MCP servers do not use stdio session pool".to_owned(),
            });
        };
        let log_path = self.logs_root.as_ref().map(|root| {
            crate::logging::upstream_log_path(
                &crate::paths::CofferPaths::new(root.parent().unwrap_or(root).to_path_buf()),
                &cfg.name,
            )
        });
        let target = mcp_target(&cfg.name, &cfg.transport);
        let proc = Arc::new(Mutex::new(
            StdioMcpProcess::spawn(
                command,
                args,
                env,
                secrets,
                bindings,
                &target,
                log_path.as_deref(),
            )
            .await?,
        ));
        let mut guard = self.leases.lock().await;
        guard.insert(key, Arc::clone(&proc));
        Ok(proc)
    }

    /// Terminate and remove every active stdio lease.
    pub async fn terminate_all(&self) {
        let mut guard = self.leases.lock().await;
        let drained = std::mem::take(&mut *guard);
        drop(guard);
        for (_, proc) in drained {
            let mut locked = proc.lock().await;
            locked.terminate().await;
        }
    }

    /// Reclaim idle leases older than `idle_ttl`.
    pub async fn reclaim_idle(&self) -> usize {
        let mut stale = Vec::new();
        {
            let mut guard = self.leases.lock().await;
            let keys: Vec<_> = guard.keys().cloned().collect();
            for key in keys {
                let expired = guard
                    .get(&key)
                    .and_then(|entry| entry.try_lock().ok())
                    .is_some_and(|proc| proc.last_used.elapsed() > self.idle_ttl);
                if expired && let Some(removed) = guard.remove(&key) {
                    stale.push(removed);
                }
            }
        }
        let count = stale.len();
        for proc in stale {
            let mut locked = proc.lock().await;
            locked.terminate().await;
        }
        count
    }
}

/// Fail-closed risk classification for upstream MCP tools:
/// - `destructiveHint == true` -> `Destructive`
/// - `readOnlyHint == true` (and not destructive) -> `Read`
/// - Missing/unmarked annotations -> `Write` (never auto-retried, no Touch ID fatigue).
#[must_use]
pub fn parse_mcp_tool(server_name: &str, raw: &Value) -> Option<DiscoveredMcpTool> {
    let name = raw.get("name")?.as_str()?.to_owned();
    let description = raw
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let input_schema = raw.get("inputSchema").cloned();
    let annotations = raw.get("annotations");
    let destructive = annotations
        .and_then(|a| a.get("destructiveHint"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let read_only = annotations
        .and_then(|a| a.get("readOnlyHint"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let risk = if destructive {
        RiskLevel::Destructive
    } else if read_only {
        RiskLevel::Read
    } else {
        RiskLevel::Write
    };
    Some(DiscoveredMcpTool {
        server: server_name.to_owned(),
        name,
        description,
        input_schema,
        risk,
    })
}

#[cfg(test)]
#[path = "mcp_client_tests.rs"]
mod tests;
