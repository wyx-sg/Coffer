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
use coffer_app::secret_policy::{secret_names_in, validate_outbound_url};

const PROTOCOL_VERSION: &str = "2025-03-26";

fn transport_err(state: RequestState, message: impl Into<String>) -> McpTransportError {
    McpTransportError::Transport {
        state,
        message: message.into(),
    }
}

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
        Self::connect_with_policy(url, headers, secrets, bindings, target, false, None).await
    }

    pub async fn connect_with_policy(
        url: &str,
        headers: &std::collections::BTreeMap<String, String>,
        secrets: &SecretStore,
        bindings: &BindingsStore,
        target: &str,
        allow_insecure_http: bool,
        proxy_listen_addr: Option<&str>,
    ) -> Result<Self, McpTransportError> {
        let mut has_secrets = false;
        for raw in headers.values() {
            for name in secret_names_in(raw) {
                has_secrets = true;
                if !bindings.is_bound(&name, target) {
                    return Err(McpTransportError::BindingRequired {
                        secret: name,
                        target: target.to_owned(),
                    });
                }
            }
        }
        validate_outbound_url(url, has_secrets, allow_insecure_http, proxy_listen_addr)
            .map_err(|e| transport_err(RequestState::NotSent, e.to_string()))?;
        let client = reqwest::Client::builder()
            .no_proxy()
            .dns_resolver(crate::outbound_dns::SafeDnsResolver::for_url(
                url,
                proxy_listen_addr,
            ))
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(30))
            .build()
            .map_err(|e| transport_err(RequestState::NotSent, e.to_string()))?;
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
            .build_request(&body, secrets)?
            .timeout(Duration::from_secs(30))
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
        let params = json!({ "name": name, "arguments": arguments });
        Ok(self.send_rpc("tools/call", params, secrets, false).await?.0)
    }

    pub async fn json_rpc(
        &mut self,
        method: &str,
        params: Value,
        secrets: &SecretStore,
    ) -> Result<Value, McpTransportError> {
        Ok(self.send_rpc(method, params, secrets, false).await?.0)
    }

    fn build_request(
        &self,
        body: &str,
        secrets: &SecretStore,
    ) -> Result<reqwest::RequestBuilder, McpTransportError> {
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
            let value = resolve_secret_header(raw, secrets)?;
            req = req.header(name, value);
        }
        Ok(req)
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
        .map_err(|e| transport_err(RequestState::NotSent, e.to_string()))?;
        let timeout = Duration::from_secs(if method == "tools/call" { 120 } else { 30 });
        let req = self.build_request(&payload, secrets)?;
        let resp = match req.timeout(timeout).send().await {
            Ok(r) => r,
            Err(err) => {
                let state = if err.is_connect() || err.is_builder() {
                    RequestState::NotSent
                } else {
                    RequestState::SentUnknown
                };
                return Err(transport_err(state, format!("mcp http error: {err}")));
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
            let snippet: String = text.chars().take(300).collect();
            return Err(transport_err(
                RequestState::SentUnknown,
                format!("mcp http HTTP {}: {snippet}", status.as_u16()),
            ));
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
                .map_err(|e| transport_err(RequestState::SentUnknown, e.to_string()))?;
            parse_json_rpc(&text)?
        };
        Ok((result, session_id))
    }
}

const MAX_SSE_BYTES: usize = 16 * 1024 * 1024;

async fn parse_sse_response(
    resp: reqwest::Response,
    target_id: u64,
) -> Result<Value, McpTransportError> {
    let mut pending: Vec<u8> = Vec::new();
    let mut data_lines: Vec<Vec<u8>> = Vec::new();
    let mut event_bytes = 0usize;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| McpTransportError::Transport {
            state: RequestState::SentUnknown,
            message: format!("sse stream error: {e}"),
        })?;
        if pending.len().saturating_add(bytes.len()) > MAX_SSE_BYTES {
            return Err(McpTransportError::Transport {
                state: RequestState::SentUnknown,
                message: "sse response exceeded maximum buffered size".to_owned(),
            });
        }
        pending.extend_from_slice(&bytes);
        while let Some(pos) = pending.iter().position(|&b| b == b'\n') {
            let tail = pending.split_off(pos + 1);
            let mut line = std::mem::replace(&mut pending, tail);
            if line.last() == Some(&b'\n') {
                line.pop();
            }
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.is_empty() {
                event_bytes = 0;
                if let Some(value) = take_sse_event(&mut data_lines, target_id)? {
                    return Ok(value);
                }
                continue;
            }
            if let Some(rest) = line.strip_prefix(b"data:") {
                let data = rest.strip_prefix(b" ").unwrap_or(rest);
                event_bytes = event_bytes.saturating_add(data.len().saturating_add(1));
                if event_bytes > MAX_SSE_BYTES {
                    return Err(McpTransportError::Transport {
                        state: RequestState::SentUnknown,
                        message: "sse response exceeded maximum buffered size".to_owned(),
                    });
                }
                data_lines.push(data.to_vec());
            }
        }
    }
    if let Some(value) = take_sse_event(&mut data_lines, target_id)? {
        return Ok(value);
    }
    Err(McpTransportError::Transport {
        state: RequestState::SentUnknown,
        message: "sse stream ended before JSON-RPC response".to_owned(),
    })
}

fn take_sse_event(
    data_lines: &mut Vec<Vec<u8>>,
    target_id: u64,
) -> Result<Option<Value>, McpTransportError> {
    if data_lines.is_empty() {
        return Ok(None);
    }
    let mut joined = Vec::new();
    for (index, line) in data_lines.iter().enumerate() {
        if index > 0 {
            joined.push(b'\n');
        }
        joined.extend_from_slice(line);
    }
    data_lines.clear();
    let Ok(text) = std::str::from_utf8(&joined) else {
        return Ok(None);
    };
    let text = text.trim();
    if text.is_empty() || text == "[DONE]" {
        return Ok(None);
    }
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return Ok(None);
    };
    if value.get("id").and_then(Value::as_u64) != Some(target_id) {
        return Ok(None);
    }
    if let Some(err) = value.get("error") {
        return Err(McpTransportError::RpcError(err.to_string()));
    }
    Ok(Some(value.get("result").cloned().unwrap_or(Value::Null)))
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

#[cfg(test)]
#[path = "mcp_http_tests.rs"]
mod tests;
