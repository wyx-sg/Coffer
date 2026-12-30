//! CLI handlers for `axrel proxy token` and `axrel provider enable|disable|health`.

use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
use clap::Subcommand;
use serde_json::Value;

use crate::provider_cmd::{call, envelope, ok_body};
use crate::sync_cmd::url_escape;

#[derive(Subcommand)]
pub enum ProxyCommand {
    /// Print the local proxy bearer token for an agent (used by apiKeyHelper)
    Token {
        #[arg(long)]
        agent: Option<String>,
        /// Rotate every stored agent proxy token and re-project bound agents
        #[arg(long)]
        rotate: bool,
    },
}

pub async fn run_proxy_cmd(
    action: ProxyCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        ProxyCommand::Token { agent, rotate } => {
            if rotate {
                let (code, body) = call(
                    paths,
                    "POST",
                    "/v1/proxy/token/rotate",
                    Some("{}".to_owned()),
                )
                .await?;
                let body = ok_body(code, body, "proxy_token_rotate_failed")?;
                if json {
                    println!("{body}");
                } else if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                    let agents = parsed
                        .get("rotated_agents")
                        .and_then(Value::as_array)
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(", ")
                        })
                        .unwrap_or_default();
                    println!("rotated proxy tokens for: {agents}");
                }
                return Ok(());
            }
            let Some(agent) = agent.filter(|a| !a.trim().is_empty()) else {
                return Err(envelope(
                    "invalid_agent",
                    "agent must not be empty".to_owned(),
                    "Pass `--agent claude|codex|opencode` or `--rotate`",
                ));
            };
            let uri = format!("/v1/proxy/token?agent={}", url_escape(&agent));
            let (code, body) = call(paths, "GET", &uri, None).await?;
            let body = ok_body(code, body, "proxy_token_failed")?;
            if json {
                println!("{body}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                println!(
                    "{}",
                    parsed.get("token").and_then(Value::as_str).unwrap_or("")
                );
            }
            Ok(())
        }
    }
}

pub(crate) async fn set_provider_enabled(
    paths: &AxrelPaths,
    name: &str,
    desired: bool,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (code, body) = call(paths, "GET", "/v1/providers", None).await?;
    let body = ok_body(code, body, "providers_list_failed")?;
    let parsed: Value = serde_json::from_str(&body)
        .map_err(|e| envelope("decode_failed", e.to_string(), "Retry"))?;
    let current = parsed
        .get("providers")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find(|item| item.get("name").and_then(Value::as_str) == Some(name))
        })
        .ok_or_else(|| {
            envelope(
                "provider_not_found",
                format!("Provider not found: {name}"),
                "Run `axrel provider list`",
            )
        })?;
    if current
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(true)
        != desired
    {
        let uri = format!("/v1/providers/{}/toggle", url_escape(name));
        let (c, b) = call(paths, "POST", &uri, None).await?;
        let _ = ok_body(c, b, "provider_toggle_failed")?;
    }
    if json {
        println!(
            "{}",
            serde_json::json!({"ok": true, "name": name, "enabled": desired})
        );
    } else {
        println!("provider {name} enabled={desired}");
    }
    Ok(())
}

pub(crate) async fn cmd_health(
    paths: &AxrelPaths,
    json: bool,
    name: Option<String>,
    all: bool,
    refresh: bool,
) -> Result<(), AgentErrorEnvelope> {
    if (all || name.is_none()) && refresh {
        let (code, list_body) = call(paths, "GET", "/v1/providers", None).await?;
        let list_body = ok_body(code, list_body, "providers_list_failed")?;
        if let Ok(parsed) = serde_json::from_str::<Value>(&list_body) {
            for item in parsed
                .get("providers")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(p_name) = item.get("name").and_then(Value::as_str) {
                    let uri = format!("/v1/providers/{}/health", url_escape(p_name));
                    let _ = call(paths, "POST", &uri, None).await;
                }
            }
        }
    }
    let (method, uri) = match name {
        Some(name) if !all => (
            if refresh { "POST" } else { "GET" },
            format!("/v1/providers/{}/health", url_escape(&name)),
        ),
        _ => ("GET", "/v1/providers/health".to_owned()),
    };
    let (code, response) = call(paths, method, &uri, None).await?;
    let response = ok_body(code, response, "provider_health_failed")?;
    if json {
        println!("{response}");
        return Ok(());
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(&response) {
        let items = parsed
            .get("health")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_else(|| vec![parsed]);
        for item in items {
            println!(
                "{}  {}  source={}  since={}  {}",
                item.get("provider").and_then(Value::as_str).unwrap_or(""),
                item.get("status").and_then(Value::as_str).unwrap_or(""),
                item.get("source").and_then(Value::as_str).unwrap_or(""),
                item.get("since").and_then(Value::as_i64).unwrap_or(0),
                item.get("message").and_then(Value::as_str).unwrap_or("")
            );
        }
    }
    Ok(())
}
