//! CLI handlers for `coffer provider ...` and `coffer proxy token`.

use clap::Subcommand;
use coffer_domain::RequestState;
use coffer_infra::CofferPaths;
use coffer_ipc::AgentErrorEnvelope;
use serde_json::Value;

use crate::uds_client;

#[derive(Subcommand)]
pub enum ProviderCommand {
    /// List configured model providers
    List,
    /// Add or update a model provider
    Add {
        #[arg(long)]
        name: String,
        #[arg(long)]
        kind: String,
        #[arg(long = "base-url")]
        base_url: String,
        #[arg(long)]
        secret: String,
        #[arg(long = "secret-value")]
        secret_value: Option<String>,
        #[arg(long)]
        model: Vec<String>,
        #[arg(long)]
        disabled: bool,
    },
    /// Remove a provider
    Rm { name: String },
    /// Toggle a provider enabled state
    Toggle { name: String },
    /// Probe or read cached provider health
    Health {
        name: Option<String>,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        refresh: bool,
    },
    /// Non-invasively project a provider into a host agent config
    Project {
        #[arg(long)]
        agent: String,
        #[arg(long)]
        provider: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        haiku: Option<String>,
        #[arg(long)]
        sonnet: Option<String>,
        #[arg(long)]
        opus: Option<String>,
    },
    /// Remove Coffer provider projection from one or all agent configs
    Deproject {
        #[arg(long)]
        agent: Option<String>,
    },
    /// Show per-agent provider bindings
    Bindings,
}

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

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

async fn call(
    paths: &CofferPaths,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> Result<(u16, String), AgentErrorEnvelope> {
    let sock = if method == "GET" && uri.starts_with("/v1/proxy/token") {
        paths.agent_sock()
    } else {
        paths.admin_sock()
    };
    uds_client::send_json(&sock, method, uri, body)
        .await
        .map_err(|err| {
            envelope(
                "daemon_unreachable",
                err.to_string(),
                "Start Coffer.app or run `coffer daemon` first",
            )
        })
}

fn ok_body(code: u16, body: String, fallback_code: &str) -> Result<String, AgentErrorEnvelope> {
    if (200..300).contains(&code) {
        return Ok(body);
    }
    if let Ok(env) = serde_json::from_str::<AgentErrorEnvelope>(&body) {
        return Err(env);
    }
    Err(envelope(
        fallback_code,
        format!("HTTP {code}: {body}"),
        "Run `coffer doctor --json`",
    ))
}

fn print_pretty(body: &str, json: bool) {
    if json {
        println!("{body}");
        return;
    }
    match serde_json::from_str::<Value>(body) {
        Ok(value) => println!(
            "{}",
            serde_json::to_string_pretty(&value).unwrap_or_else(|_| body.to_owned())
        ),
        Err(_) => println!("{body}"),
    }
}

pub async fn run_provider_cmd(
    action: ProviderCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        ProviderCommand::List => {
            let (code, body) = call(paths, "GET", "/v1/providers", None).await?;
            let body = ok_body(code, body, "providers_list_failed")?;
            if json {
                println!("{body}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&body)
                && let Some(items) = parsed.get("providers").and_then(Value::as_array)
            {
                for item in items {
                    println!(
                        "{}  {}  {}  enabled={}",
                        item.get("name").and_then(Value::as_str).unwrap_or(""),
                        item.get("kind").and_then(Value::as_str).unwrap_or(""),
                        item.get("base_url").and_then(Value::as_str).unwrap_or(""),
                        item.get("enabled").and_then(Value::as_bool).unwrap_or(true)
                    );
                }
            }
            Ok(())
        }
        ProviderCommand::Add {
            name,
            kind,
            base_url,
            secret,
            secret_value,
            model,
            disabled,
        } => {
            let payload = serde_json::json!({
                "name": name,
                "kind": kind,
                "base_url": base_url,
                "secret": secret,
                "secret_value": secret_value,
                "models": model,
                "enabled": !disabled,
            })
            .to_string();
            let (code, body) = call(paths, "POST", "/v1/providers", Some(payload)).await?;
            let body = ok_body(code, body, "provider_save_failed")?;
            if json {
                println!("{body}");
            } else {
                println!("saved provider {name}");
            }
            Ok(())
        }
        ProviderCommand::Rm { name } => {
            let (code, body) =
                call(paths, "DELETE", &format!("/v1/providers/{name}"), None).await?;
            let body = ok_body(code, body, "provider_delete_failed")?;
            if json {
                println!("{body}");
            } else {
                println!("removed provider {name}");
            }
            Ok(())
        }
        ProviderCommand::Toggle { name } => {
            let (code, body) =
                call(paths, "POST", &format!("/v1/providers/{name}/toggle"), None).await?;
            let body = ok_body(code, body, "provider_toggle_failed")?;
            print_pretty(&body, json);
            Ok(())
        }
        ProviderCommand::Health { name, all, refresh } => {
            cmd_health(paths, json, name, all, refresh).await
        }
        ProviderCommand::Project {
            agent,
            provider,
            model,
            haiku,
            sonnet,
            opus,
        } => cmd_project(paths, json, &agent, &provider, model, [haiku, sonnet, opus]).await,

        ProviderCommand::Deproject { agent } => {
            let payload = serde_json::json!({ "agent_id": agent }).to_string();
            let (code, body) =
                call(paths, "POST", "/v1/providers/deproject", Some(payload)).await?;
            let body = ok_body(code, body, "provider_deproject_failed")?;
            print_pretty(&body, json);
            Ok(())
        }
        ProviderCommand::Bindings => {
            let (code, body) = call(paths, "GET", "/v1/providers/bindings", None).await?;
            let body = ok_body(code, body, "provider_bindings_failed")?;
            print_pretty(&body, json);
            Ok(())
        }
    }
}

pub async fn run_proxy_cmd(
    action: ProxyCommand,
    paths: &CofferPaths,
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
            let uri = format!("/v1/proxy/token?agent={agent}");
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

async fn cmd_health(
    paths: &CofferPaths,
    json: bool,
    name: Option<String>,
    all: bool,
    refresh: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (method, uri) = match name {
        Some(name) if !all => (
            if refresh { "POST" } else { "GET" },
            format!("/v1/providers/{name}/health"),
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

async fn cmd_project(
    paths: &CofferPaths,
    json: bool,
    agent: &str,
    provider: &str,
    model: Option<String>,
    pins: [Option<String>; 3],
) -> Result<(), AgentErrorEnvelope> {
    let mut tiers = serde_json::Map::new();
    for (key, value) in ["haiku", "sonnet", "opus"].into_iter().zip(pins) {
        if let Some(v) = value {
            tiers.insert(key.to_owned(), Value::String(v));
        }
    }
    let payload = serde_json::json!({
        "agent_id": agent,
        "provider": provider,
        "model": model,
        "tiers": tiers,
    })
    .to_string();
    let (code, body) = call(paths, "POST", "/v1/providers/project", Some(payload)).await?;
    let body = ok_body(code, body, "provider_project_failed")?;
    print_pretty(&body, json);
    Ok(())
}
