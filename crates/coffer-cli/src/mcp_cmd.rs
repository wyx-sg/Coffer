//! CLI handlers for `coffer mcp list|add|rm|enable|disable|refresh`.

use clap::Subcommand;
use coffer_domain::RequestState;
use coffer_infra::CofferPaths;
use coffer_ipc::AgentErrorEnvelope;
use serde_json::{Value, json};

use crate::uds_client;

#[derive(Subcommand)]
pub enum McpCommand {
    /// List configured MCP servers
    List,
    /// Add or update a stdio/HTTP MCP server from flags or a JSON config
    Add {
        #[arg(long)]
        name: Option<String>,
        #[arg(long, default_value = "stdio")]
        transport: String,
        #[arg(long)]
        command: Option<String>,
        #[arg(long = "arg")]
        args: Vec<String>,
        #[arg(long = "env")]
        env: Vec<String>,
        #[arg(long)]
        url: Option<String>,
        #[arg(long = "header")]
        headers: Vec<String>,
        /// Full server JSON from stdin (`--stdin-json`)
        #[arg(long)]
        stdin_json: bool,
    },
    /// Remove one MCP server
    Rm { name: String },
    /// Enable one MCP server
    Enable { name: String },
    /// Disable one MCP server
    Disable { name: String },
    /// Refresh the discovered tool cache for one server
    Refresh { name: String },
}

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        request_state: RequestState::NotSent,
        message,
        next_action: next.to_owned(),
    }
}

fn parse_pairs(
    items: &[String],
    flag: &str,
) -> Result<serde_json::Map<String, Value>, AgentErrorEnvelope> {
    let mut map = serde_json::Map::new();
    for item in items {
        let Some((key, value)) = item.split_once('=') else {
            return Err(envelope(
                "invalid_pair",
                format!("{flag} expects KEY=VALUE, got `{item}`"),
                "Pass `KEY=VALUE`",
            ));
        };
        map.insert(key.trim().to_owned(), Value::String(value.to_owned()));
    }
    Ok(map)
}

async fn call(
    paths: &CofferPaths,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> Result<(u16, String), AgentErrorEnvelope> {
    uds_client::send_json(&paths.daemon_sock(), method, uri, body)
        .await
        .map_err(|err| {
            envelope(
                "daemon_unreachable",
                err.to_string(),
                "Start Coffer.app or run `coffer daemon` first",
            )
        })
}

fn ok_or_err(code: u16, body: String) -> Result<String, AgentErrorEnvelope> {
    if (200..300).contains(&code) {
        return Ok(body);
    }
    if let Ok(env) = serde_json::from_str::<AgentErrorEnvelope>(&body) {
        return Err(env);
    }
    Err(envelope(
        "daemon_http_error",
        format!("daemon returned HTTP {code}: {body}"),
        "Run `coffer doctor --json` for diagnostics",
    ))
}

pub async fn run_mcp_cmd(
    action: McpCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        McpCommand::List => {
            let (code, body) = call(paths, "GET", "/v1/mcp", None).await?;
            let body = ok_or_err(code, body)?;
            if json {
                println!("{body}");
            } else if let Ok(value) = serde_json::from_str::<Value>(&body) {
                for server in value
                    .get("servers")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let name = server.get("name").and_then(Value::as_str).unwrap_or("");
                    let transport = server
                        .get("transport")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let enabled = server
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(true);
                    println!("{name}  [{transport}]  enabled={enabled}");
                }
            }
            Ok(())
        }
        McpCommand::Add {
            name,
            transport,
            command,
            args,
            env,
            url,
            headers,
            stdin_json,
        } => {
            let payload: Value = if stdin_json {
                let mut raw = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut raw)
                    .map_err(|e| envelope("stdin_failed", e.to_string(), "Pipe server JSON"))?;
                serde_json::from_str(&raw)
                    .map_err(|e| envelope("invalid_json", e.to_string(), "Fix JSON"))?
            } else {
                let name = name.ok_or_else(|| {
                    envelope(
                        "missing_name",
                        "--name is required".to_owned(),
                        "Pass `--name`",
                    )
                })?;
                match transport.trim().to_ascii_lowercase().as_str() {
                    "stdio" => json!({
                        "name": name,
                        "transport": "stdio",
                        "command": command.unwrap_or_default(),
                        "args": args,
                        "env": parse_pairs(&env, "--env")?,
                    }),
                    "http" | "streamable_http" => json!({
                        "name": name,
                        "transport": "http",
                        "url": url.unwrap_or_default(),
                        "headers": parse_pairs(&headers, "--header")?,
                    }),
                    other => {
                        return Err(envelope(
                            "invalid_transport",
                            format!("unsupported transport: {other}"),
                            "Use `stdio` or `http`",
                        ));
                    }
                }
            };
            let (code, body) = call(paths, "POST", "/v1/mcp", Some(payload.to_string())).await?;
            let body = ok_or_err(code, body)?;
            if json {
                println!("{body}");
            } else {
                println!("saved MCP server");
            }
            Ok(())
        }
        McpCommand::Rm { name } => {
            let (code, body) = call(paths, "DELETE", &format!("/v1/mcp/{name}"), None).await?;
            let body = ok_or_err(code, body)?;
            if json {
                println!("{body}");
            } else {
                println!("removed MCP server {name}");
            }
            Ok(())
        }
        McpCommand::Enable { name } => toggle_mcp(paths, &name, true, json).await,
        McpCommand::Disable { name } => toggle_mcp(paths, &name, false, json).await,
        McpCommand::Refresh { name } => {
            let (code, body) = call(
                paths,
                "POST",
                &format!("/v1/mcp/{name}/refresh"),
                Some("{}".to_owned()),
            )
            .await?;
            let body = ok_or_err(code, body)?;
            if json {
                println!("{body}");
            } else {
                println!("refreshed MCP server {name}");
            }
            Ok(())
        }
    }
}

async fn toggle_mcp(
    paths: &CofferPaths,
    name: &str,
    desired: bool,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (code, body) = call(paths, "GET", "/v1/mcp", None).await?;
    let body = ok_or_err(code, body)?;
    let parsed: Value = serde_json::from_str(&body)
        .map_err(|e| envelope("decode_failed", e.to_string(), "Retry"))?;
    let current = parsed
        .get("servers")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find(|item| item.get("name").and_then(Value::as_str) == Some(name))
        })
        .ok_or_else(|| {
            envelope(
                "mcp_not_found",
                format!("MCP server not found: {name}"),
                "Run `coffer mcp list`",
            )
        })?;
    let enabled = current
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if enabled != desired {
        let (code, body) = call(
            paths,
            "POST",
            &format!("/v1/mcp/{name}/toggle"),
            Some("{}".to_owned()),
        )
        .await?;
        let _ = ok_or_err(code, body)?;
    }
    if json {
        println!("{}", json!({"ok": true, "name": name, "enabled": desired}));
    } else {
        println!("MCP server {name} enabled={desired}");
    }
    Ok(())
}
