//! Lightweight custom MCP JSON-RPC 2.0 transport (stdio & Streamable HTTP)
//! with `AXREL_TOOL_SESSION` lease isolation and idle TTL reclamation.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::time::{Duration, Instant};

use axrel_domain::{RequestState, RiskLevel};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};

use crate::bindings_store::BindingsStore;
use crate::env_hardening::STRIPPED_PROXY_ENV_VARS;
pub use crate::mcp_tool_parse::parse_mcp_tool;
use crate::secret_store::SecretStore;

const DEFAULT_RPC_TIMEOUT_SECS: u64 = 60;
const MAX_RPC_LINE_BYTES: usize = 16 * 1024 * 1024;
pub const MCP_STDIO_EXEC_BINDING: &str = "__mcp_stdio_exec__";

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

fn transport(state: RequestState, message: impl Into<String>) -> McpTransportError {
    McpTransportError::Transport {
        state,
        message: message.into(),
    }
}

fn is_denied_env_key(key: &str) -> bool {
    matches!(
        key,
        "PATH" | "NODE_OPTIONS" | "RUBYOPT" | "PERL5OPT" | "BASH_ENV" | "ENV" | "IFS"
    ) || key.starts_with("DYLD_")
        || key.starts_with("LD_")
        || key.starts_with("PYTHON")
        || STRIPPED_PROXY_ENV_VARS
            .iter()
            .any(|var| var.eq_ignore_ascii_case(key))
}

fn rpc_timeout() -> Duration {
    let secs = ["AXREL_MCP_CALL_TIMEOUT_SECS", "AXREL_MCP_TIMEOUT_SECS"]
        .iter()
        .find_map(|name| std::env::var(name).ok())
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(DEFAULT_RPC_TIMEOUT_SECS);
    Duration::from_secs(secs.max(1))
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
    stderr_task: Option<tokio::task::JoinHandle<()>>,
    next_id: u64,
    last_used: Instant,
    dead: bool,
    timeout_override: Option<Duration>,
}

impl Drop for StdioMcpProcess {
    fn drop(&mut self) {
        if let Some(handle) = self.stderr_task.take() {
            handle.abort();
        }
    }
}

impl StdioMcpProcess {
    #[allow(clippy::too_many_arguments)]
    pub async fn spawn(
        command: &str,
        args: &[String],
        env_map: &BTreeMap<String, String>,
        secrets: &SecretStore,
        bindings: &BindingsStore,
        target: &str,
        log_path: Option<&std::path::Path>,
    ) -> Result<Self, McpTransportError> {
        for key in env_map.keys() {
            if is_denied_env_key(key) {
                return Err(transport(
                    RequestState::NotSent,
                    format!("environment variable '{key}' is not allowed for stdio MCP servers"),
                ));
            }
        }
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
        for (key, _) in std::env::vars_os() {
            if let Some(name) = key.to_str()
                && name != "PATH"
                && is_denied_env_key(name)
            {
                cmd.env_remove(name);
            }
        }
        let mut secret_patterns: Vec<Vec<u8>> = Vec::new();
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
                    .map_err(|e| transport(RequestState::NotSent, e.to_string()))?;
                secret_patterns.push(bytes.to_vec());
                cmd.env(k, String::from_utf8_lossy(&bytes).as_ref());
            } else {
                cmd.env(k, v);
            }
        }
        if secret_patterns.is_empty() && !bindings.is_bound(MCP_STDIO_EXEC_BINDING, target) {
            return Err(McpTransportError::BindingRequired {
                secret: MCP_STDIO_EXEC_BINDING.to_owned(),
                target: target.to_owned(),
            });
        }
        for var in STRIPPED_PROXY_ENV_VARS {
            cmd.env_remove(var);
        }

        let mut child = cmd.spawn().map_err(|e| {
            transport(
                RequestState::NotSent,
                format!("failed to spawn '{command}': {e}"),
            )
        })?;
        let stderr_task = log_path.and_then(|p| {
            let path = p.to_path_buf();
            child.stderr.take().map(|stderr| {
                tokio::spawn(crate::logging::pump_upstream_stderr(
                    stderr,
                    path,
                    secret_patterns,
                ))
            })
        });
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| transport(RequestState::NotSent, "child stdin unavailable"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| transport(RequestState::NotSent, "child stdout unavailable"))?;

        let mut proc = Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
            stderr_task,
            next_id: 1,
            last_used: Instant::now(),
            dead: false,
            timeout_override: None,
        };
        proc.initialize().await?;
        Ok(proc)
    }

    #[must_use]
    pub fn is_dead(&self) -> bool {
        self.dead
    }

    #[must_use]
    pub(crate) fn should_reclaim(&self, idle_ttl: Duration) -> bool {
        self.dead || self.last_used.elapsed() > idle_ttl
    }

    async fn initialize(&mut self) -> Result<(), McpTransportError> {
        let _ = self
            .rpc_call(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "axrel", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
        let notif = "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n";
        self.stdin
            .write_all(notif.as_bytes())
            .await
            .map_err(|e| transport(RequestState::SentUnknown, format!("stdio write error: {e}")))?;
        self.stdin
            .flush()
            .await
            .map_err(|e| transport(RequestState::SentUnknown, format!("stdio flush error: {e}")))?;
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

    pub async fn json_rpc(
        &mut self,
        method: &str,
        params: Value,
    ) -> Result<Value, McpTransportError> {
        self.rpc_call(method, params).await
    }

    async fn rpc_call(&mut self, method: &str, params: Value) -> Result<Value, McpTransportError> {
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
            .map_err(|e| transport(RequestState::NotSent, e.to_string()))?
        );
        let timeout = self.timeout_override.unwrap_or_else(rpc_timeout);
        let call = async {
            // Once bytes enter the OS pipe, any subsequent failure is conservatively `SentUnknown`.
            self.stdin
                .write_all(payload.as_bytes())
                .await
                .map_err(|e| {
                    transport(RequestState::SentUnknown, format!("stdio write error: {e}"))
                })?;
            self.stdin.flush().await.map_err(|e| {
                transport(RequestState::SentUnknown, format!("stdio flush error: {e}"))
            })?;
            loop {
                let Some(line) = read_bounded_line(&mut self.stdout, MAX_RPC_LINE_BYTES).await?
                else {
                    return Err(transport(
                        RequestState::SentUnknown,
                        "upstream MCP server closed stdout",
                    ));
                };
                if line.is_empty() {
                    continue;
                }
                let resp: Value = serde_json::from_slice(&line).map_err(|e| {
                    transport(
                        RequestState::SentUnknown,
                        format!("invalid JSON-RPC response: {e}"),
                    )
                })?;
                if resp.get("id").and_then(Value::as_u64) != Some(id) {
                    continue;
                }
                if let Some(err) = resp.get("error") {
                    return Err(McpTransportError::RpcError(err.to_string()));
                }
                return Ok(resp.get("result").cloned().unwrap_or(Value::Null));
            }
        };
        let result = match tokio::time::timeout(timeout, call).await {
            Ok(result) => result,
            Err(_) => Err(transport(
                RequestState::SentUnknown,
                format!("mcp stdio call timed out after {}s", timeout.as_secs()),
            )),
        };
        match result {
            Ok(value) => {
                self.last_used = Instant::now();
                Ok(value)
            }
            Err(err) => {
                if matches!(&err, McpTransportError::Transport { .. }) {
                    self.dead = true;
                }
                Err(err)
            }
        }
    }

    pub async fn terminate(&mut self) {
        if let Some(handle) = self.stderr_task.take() {
            handle.abort();
        }
        let _ = self.child.kill().await;
    }
}

async fn read_bounded_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    max: usize,
) -> Result<Option<Vec<u8>>, McpTransportError> {
    let mut out = Vec::new();
    loop {
        let (consume_len, saw_newline) = {
            let buf = reader.fill_buf().await.map_err(|e| {
                transport(RequestState::SentUnknown, format!("stdio read error: {e}"))
            })?;
            if buf.is_empty() {
                if out.is_empty() {
                    return Ok(None);
                }
                return Ok(Some(out));
            }
            let newline = buf.iter().position(|&b| b == b'\n');
            let len = newline.unwrap_or(buf.len());
            if out.len().saturating_add(len) > max {
                return Err(transport(
                    RequestState::SentUnknown,
                    format!("stdio response line exceeded {max} bytes"),
                ));
            }
            if let Some(chunk) = buf.get(..len) {
                out.extend_from_slice(chunk);
            }
            (if newline.is_some() { len + 1 } else { len }, newline)
        };
        reader.consume(consume_len);
        if saw_newline.is_some() {
            if out.ends_with(b"\r") {
                out.pop();
            }
            return Ok(Some(out));
        }
    }
}

pub use crate::mcp_http_pool::McpSessionPool;

#[cfg(test)]
#[path = "mcp_client_tests.rs"]
mod tests;
