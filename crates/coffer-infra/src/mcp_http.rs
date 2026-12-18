//! Streamable HTTP MCP client (`2025-03-26` with `2024-11-05` compatibility),
//! supporting JSON and SSE responses, `Mcp-Session-Id` reuse, `secret://` header
//! expansion in memory only, and honest `RequestState` failure semantics.

use std::time::{Duration, Instant};

use coffer_domain::RequestState;
use futures_util::StreamExt;
use serde_json::{Value, json};

use crate::bindings_store::BindingsStore;
use crate::mcp_client::{DiscoveredMcpTool, McpTransportError, parse_mcp_tool};
use crate::secret_store::SecretStore;
use coffer_app::secret_policy::secret_names_in;

const PROTOCOL_VERSION: &str = "2025-03-26";

pub struct HttpMcpSession {
    url: String,
    raw_headers: std::collections::BTreeMap<String, String>,
    session_id: Option<String>,
    next_id: u64,
    client: reqwest::Client,
    pub(crate) last_used: Instant,
}

impl HttpMcpSession {
    pub async fn connect(
        url: &str,
        headers: &std::collections::BTreeMap<String, String>,
        secrets: &SecretStore,
        bindings: &BindingsStore,
        target: &str,
    ) -> Result<Self, McpTransportError> {
        for raw in headers.values() {
            for name in secret_names_in(raw) {
                if !bindings.is_bound(&name, target) {
                    return Err(McpTransportError::BindingRequired {
                        secret: name,
                        target: target.to_owned(),
                    });
                }
            }
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| McpTransportError::Transport {
                state: RequestState::NotSent,
                message: e.to_string(),
            })?;
        let mut session = Self {
            url: url.to_owned(),
            raw_headers: headers.clone(),
            session_id: None,
            next_id: 1,
            client,
            last_used: Instant::now(),
        };
        session.initialize(secrets).await?;
        Ok(session)
    }

    async fn initialize(&mut self, secrets: &SecretStore) -> Result<(), McpTransportError> {
        let init = json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "coffer", "version": env!("CARGO_PKG_VERSION") }
        });
        let (result, session_id) = self.send_rpc("initialize", init, secrets, true).await?;
        let _ = result;
        if let Some(sid) = session_id {
            self.session_id = Some(sid);
        }
        // notifications/initialized (no response expected; tolerate 202/204).
        let body = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }))
        .unwrap_or_default();
        let req = self
            .build_request(&body, secrets)
            .await
            .header("Mcp-Protocol-Version", PROTOCOL_VERSION);
        let _ = req.send().await;
        Ok(())
    }

    pub async fn list_tools(
        &mut self,
        server_name: &str,
        secrets: &SecretStore,
    ) -> Result<Vec<DiscoveredMcpTool>, McpTransportError> {
        let (result, _) = self
            .send_rpc("tools/list", json!({}), secrets, false)
            .await?;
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
        name: &str,
        arguments: Value,
        secrets: &SecretStore,
    ) -> Result<Value, McpTransportError> {
        let (result, _) = self
            .send_rpc(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
                secrets,
                false,
            )
            .await?;
        Ok(result)
    }

    pub async fn json_rpc(
        &mut self,
        method: &str,
        params: Value,
        secrets: &SecretStore,
    ) -> Result<Value, McpTransportError> {
        let (result, _) = self.send_rpc(method, params, secrets, false).await?;
        Ok(result)
    }

    async fn build_request(&self, body: &str, secrets: &SecretStore) -> reqwest::RequestBuilder {
        let mut req = self
            .client
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("Mcp-Protocol-Version", PROTOCOL_VERSION)
            .body(body.to_owned());
        if let Some(sid) = &self.session_id {
            req = req.header("Mcp-Session-Id", sid);
        }
        for (name, raw) in &self.raw_headers {
            match resolve_secret_header(raw, secrets) {
                Ok(value) => {
                    req = req.header(name, value);
                }
                Err(_) => {
                    // Unresolvable secret header: omit rather than sending literal `secret://`.
                }
            }
        }
        req
    }

    async fn send_rpc(
        &mut self,
        method: &str,
        params: Value,
        secrets: &SecretStore,
        return_session: bool,
    ) -> Result<(Value, Option<String>), McpTransportError> {
        self.last_used = Instant::now();
        let id = self.next_id;
        self.next_id += 1;
        let payload = serde_json::to_string(&json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params,
        }))
        .map_err(|e| McpTransportError::Transport {
            state: RequestState::NotSent,
            message: e.to_string(),
        })?;
        let timeout = if method == "tools/call" {
            Duration::from_secs(120)
        } else {
            Duration::from_secs(30)
        };
        let req = self.build_request(&payload, secrets).await;
        let resp = match req.timeout(timeout).send().await {
            Ok(r) => r,
            Err(err) => {
                let state = if err.is_connect() || err.is_builder() {
                    RequestState::NotSent
                } else {
                    RequestState::SentUnknown
                };
                return Err(McpTransportError::Transport {
                    state,
                    message: format!("mcp http error: {err}"),
                });
            }
        };
        let status = resp.status();
        if matches!(status.as_u16(), 401 | 403) {
            return Err(McpTransportError::AuthRejected(format!(
                "mcp_auth_rejected (HTTP {})",
                status.as_u16()
            )));
        }
        if status.as_u16() == 404 {
            return Err(McpTransportError::SessionExpired(format!(
                "mcp session expired (HTTP 404) for {method}"
            )));
        }
        let session_id = if return_session {
            resp.headers()
                .get("mcp-session-id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        } else {
            None
        };
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(McpTransportError::Transport {
                state: RequestState::SentUnknown,
                message: format!(
                    "mcp http HTTP {}: {}",
                    status.as_u16(),
                    truncate(&text, 300)
                ),
            });
        }
        let content_type = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let result = if content_type.contains("text/event-stream") {
            parse_sse_response(resp, id).await?
        } else {
            let text = resp
                .text()
                .await
                .map_err(|e| McpTransportError::Transport {
                    state: RequestState::SentUnknown,
                    message: e.to_string(),
                })?;
            parse_json_rpc(&text)?
        };
        Ok((result, session_id))
    }
}

async fn parse_sse_response(
    resp: reqwest::Response,
    target_id: u64,
) -> Result<Value, McpTransportError> {
    let mut buffer = String::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| McpTransportError::Transport {
            state: RequestState::SentUnknown,
            message: format!("sse stream error: {e}"),
        })?;
        buffer.push_str(&String::from_utf8_lossy(&bytes));
        while let Some(pos) = buffer.find('\n') {
            let line = buffer[..pos].trim().to_owned();
            buffer = buffer[pos + 1..].to_owned();
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data = data.trim();
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            let Ok(value) = serde_json::from_str::<Value>(data) else {
                continue;
            };
            if value.get("id").and_then(Value::as_u64) == Some(target_id) {
                if let Some(err) = value.get("error") {
                    return Err(McpTransportError::RpcError(err.to_string()));
                }
                return Ok(value.get("result").cloned().unwrap_or(Value::Null));
            }
        }
    }
    Err(McpTransportError::Transport {
        state: RequestState::SentUnknown,
        message: "sse stream ended before JSON-RPC response".to_owned(),
    })
}

fn parse_json_rpc(text: &str) -> Result<Value, McpTransportError> {
    let value: Value = serde_json::from_str(text).map_err(|e| McpTransportError::Transport {
        state: RequestState::SentUnknown,
        message: format!("invalid JSON-RPC response: {e}"),
    })?;
    if let Some(err) = value.get("error") {
        return Err(McpTransportError::RpcError(err.to_string()));
    }
    Ok(value.get("result").cloned().unwrap_or(Value::Null))
}

fn resolve_secret_header(raw: &str, secrets: &SecretStore) -> Result<String, McpTransportError> {
    let Some(idx) = raw.find("secret://") else {
        return Ok(raw.to_owned());
    };
    let prefix = raw.get(..idx).unwrap_or("");
    let rest = raw.get(idx + "secret://".len()..).unwrap_or("");
    let name_end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(rest.len());
    let name = rest.get(..name_end).unwrap_or("");
    let suffix = rest.get(name_end..).unwrap_or("");
    let bytes = secrets
        .get(name)
        .map_err(|e| McpTransportError::Transport {
            state: RequestState::NotSent,
            message: format!("secret header resolution failed: {e}"),
        })?;
    let value = String::from_utf8_lossy(&bytes);
    Ok(format!("{prefix}{value}{suffix}"))
}

/// Redact `secret://` header values for dry-run display.
#[must_use]
pub fn redact_header_value(raw: &str) -> String {
    let Some(idx) = raw.find("secret://") else {
        return raw.to_owned();
    };
    let prefix = raw.get(..idx).unwrap_or("");
    let after_scheme = raw.get(idx + "secret://".len()..).unwrap_or("");
    let name_len = after_scheme
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')))
        .unwrap_or(after_scheme.len());
    let end = idx + "secret://".len() + name_len;
    let uri = raw.get(idx..end).unwrap_or("secret://");
    format!("{prefix}[REDACTED {uri}]")
}

fn truncate(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secret_headers_preserving_scheme_prefix() {
        assert_eq!(
            redact_header_value("Bearer secret://api-token"),
            "Bearer [REDACTED secret://api-token]"
        );
        assert_eq!(redact_header_value("static"), "static");
    }
}
