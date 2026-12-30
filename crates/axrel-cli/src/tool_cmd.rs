//! CLI handlers for `axrel tool search|call` and `axrel tools list|env`.

use std::io::Read;

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::{
    AgentErrorEnvelope, EnvSwitchRequest, EnvSwitchResponse, ToolCallRequest, ToolCallResponse,
    ToolListResponse, ToolSearchRequest, ToolSearchResponse,
};
use clap::Subcommand;

use crate::sync_cmd::url_escape;
use crate::uds_client;

#[derive(Subcommand)]
pub enum ToolCommand {
    /// Search tools via CJK BM25 (returns Top-3 with schemas by default)
    Search {
        query: String,
        /// Omit input schemas for compact listing
        #[arg(long)]
        brief: bool,
        #[arg(long, default_value_t = 3)]
        limit: usize,
        /// Agent host id for tool_reach filtering (defaults to AXREL_AGENT_ID)
        #[arg(long)]
        agent: Option<String>,
    },
    /// Execute a tool (`--stdin` reads JSON args from stdin)
    Call {
        name: String,
        #[arg(long, conflicts_with = "args")]
        stdin: bool,
        #[arg(long)]
        args: Option<String>,
        #[arg(long)]
        env: Option<String>,
        /// Render resolved URL & redacted headers without sending network traffic
        #[arg(long)]
        dry_run: bool,
        /// Approved one-time approval id for destructive calls
        #[arg(long)]
        approval_id: Option<String>,
        /// Agent host id for tool_reach filtering (defaults to AXREL_AGENT_ID)
        #[arg(long)]
        agent: Option<String>,
    },
}

#[derive(Subcommand)]
pub enum ToolsAdminCommand {
    /// List all configured tools and their active environments
    List,
    /// Switch active environment (e.g. `test` / `live`) for a tool group
    Env { group: String, env: String },
    /// Enable one tool in the sealed policy store
    Enable { name: String },
    /// Disable one tool (hidden from search and refused on call)
    Disable { name: String },
    /// Override one tool's risk (upgrades immediate; downgrades require approval)
    Risk { name: String, risk: String },
    /// Restrict a tool to named agent hosts (comma separated; empty resets to all)
    Reach {
        name: String,
        #[arg(long, default_value = "")]
        agents: String,
    },
}

pub async fn run_tool_cmd(
    action: ToolCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let sock = paths.agent_sock();
    match action {
        ToolCommand::Search {
            query,
            brief,
            limit,
            agent,
        } => {
            let payload = serde_json::to_string(&ToolSearchRequest {
                query,
                brief,
                limit: Some(limit),
            })
            .map_err(|e| err("encode_failed", e.to_string(), "Retry search"))?;
            let (code, body) = uds_client::send_json_with_headers(
                &sock,
                "POST",
                "/v1/tools/search",
                Some(payload),
                &tool_headers(agent.as_deref()),
            )
            .await
            .map_err(offline)?;
            ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<ToolSearchResponse>(&body) {
                for hit in resp.hits {
                    println!(
                        "{}  [{} | {}]  {}",
                        hit.name,
                        hit.active_env,
                        hit.risk.as_str(),
                        hit.description
                    );
                }
            }
            Ok(())
        }
        ToolCommand::Call {
            name,
            stdin,
            args,
            env,
            dry_run,
            approval_id,
            agent,
        } => {
            let parsed_args = read_tool_args(stdin, args)?;
            let payload = serde_json::to_string(&ToolCallRequest {
                name,
                args: parsed_args,
                env,
                dry_run,
                approval_id,
            })
            .map_err(|e| err("encode_failed", e.to_string(), "Check JSON arguments"))?;
            let (code, body) = uds_client::send_json_with_headers(
                &sock,
                "POST",
                "/v1/tools/call",
                Some(payload),
                &tool_headers(agent.as_deref()),
            )
            .await
            .map_err(offline)?;
            ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<ToolCallResponse>(&body) {
                if let Some(preview) = resp.dry_run_preview {
                    println!(
                        "DRY-RUN {} {} (env={})",
                        preview.method, preview.url, resp.env
                    );
                    for (k, v) in preview.headers {
                        println!("  {k}: {v}");
                    }
                    if let Some(body) = preview.body {
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&body).unwrap_or_default()
                        );
                    }
                } else {
                    println!(
                        "{} [{}] state={} status={}",
                        resp.name,
                        resp.env,
                        resp.request_state.as_str(),
                        resp.status_code.unwrap_or(0)
                    );
                    if let Some(out) = resp.output {
                        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
                    }
                    if resp.truncated {
                        let color = crate::term_style::stdout_color_enabled(false);
                        let label = crate::term_style::warn_text("truncated:", color);
                        if let Some(path) = resp.full_output_path {
                            println!("{label} full redacted output saved to {path}");
                        } else if let Some(next) = resp.next_action {
                            println!("{label} {next}");
                        }
                    }
                }
            }
            Ok(())
        }
    }
}

pub async fn run_tools_admin_cmd(
    action: ToolsAdminCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let sock = paths.admin_sock();
    match action {
        ToolsAdminCommand::List => {
            let (code, body) = uds_client::send_json(&sock, "GET", "/v1/tools", None)
                .await
                .map_err(offline)?;
            ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<ToolListResponse>(&body) {
                if resp.tools.is_empty() {
                    println!(
                        "No tools configured under {} (or via `axrel mcp add`).",
                        paths.http_tools_dir().display()
                    );
                } else {
                    for t in resp.tools {
                        println!(
                            "{}  [{} | {}]  {}",
                            t.name,
                            t.active_env,
                            t.risk.as_str(),
                            t.description
                        );
                    }
                }
            }
            Ok(())
        }
        ToolsAdminCommand::Enable { name } => {
            post_tool_policy(&sock, &name, serde_json::json!({"enabled": true}), json).await
        }
        ToolsAdminCommand::Disable { name } => {
            post_tool_policy(&sock, &name, serde_json::json!({"enabled": false}), json).await
        }
        ToolsAdminCommand::Risk { name, risk } => {
            let risk = risk.trim().to_ascii_lowercase();
            post_tool_policy(&sock, &name, serde_json::json!({"risk": risk}), json).await
        }
        ToolsAdminCommand::Reach { name, agents } => {
            let list: Vec<String> = agents
                .split(',')
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .collect();
            post_tool_policy(&sock, &name, serde_json::json!({"reach": list}), json).await
        }
        ToolsAdminCommand::Env { group, env } => {
            let payload = serde_json::to_string(&EnvSwitchRequest { env })
                .map_err(|e| err("encode_failed", e.to_string(), "Retry command"))?;
            let (code, body) = uds_client::send_json(
                &sock,
                "POST",
                &format!("/v1/tools/{}/env", url_escape(&group)),
                Some(payload),
            )
            .await
            .map_err(offline)?;
            ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<EnvSwitchResponse>(&body) {
                println!("switched {} -> {}", resp.group, resp.active_env);
            }
            Ok(())
        }
    }
}

async fn post_tool_policy(
    sock: &std::path::Path,
    name: &str,
    body: serde_json::Value,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let (code, text) = uds_client::send_json(
        sock,
        "POST",
        &format!("/v1/tools/{}/policy", url_escape(name)),
        Some(body.to_string()),
    )
    .await
    .map_err(offline)?;
    ensure_ok(code, &text)?;
    if json {
        println!("{text}");
    } else if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&text) {
        if let Some(id) = parsed
            .get("approval_id")
            .and_then(serde_json::Value::as_str)
        {
            println!("pending approval: {id}");
        } else {
            println!("updated policy for {name}");
        }
    }
    Ok(())
}

fn read_tool_args(
    stdin: bool,
    args: Option<String>,
) -> Result<serde_json::Value, AgentErrorEnvelope> {
    let raw = if stdin {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| err("stdin_failed", e.to_string(), "Pipe valid JSON to stdin"))?;
        buf
    } else if let Some(s) = args {
        s
    } else {
        return Ok(serde_json::json!({}));
    };
    if raw.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    serde_json::from_str(&raw).map_err(|e| {
        err(
            "invalid_json_args",
            e.to_string(),
            "Pass valid JSON via `--stdin` or `--args '{...}'`",
        )
    })
}

fn offline(e: uds_client::UdsClientError) -> AgentErrorEnvelope {
    crate::uds_error_envelope(e)
}

fn ensure_ok(status: u16, body: &str) -> Result<(), AgentErrorEnvelope> {
    if (200..300).contains(&status) {
        return Ok(());
    }
    if let Ok(env) = serde_json::from_str::<AgentErrorEnvelope>(body) {
        return Err(env);
    }
    Err(err(
        "daemon_http_error",
        format!("daemon returned HTTP {status}: {body}"),
        "Run `axrel doctor --json` for diagnostics",
    ))
}

fn err(code: &str, message: String, next_action: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next_action.to_owned(),
    }
}

fn tool_headers(agent_override: Option<&str>) -> Vec<(&'static str, String)> {
    let mut headers = Vec::new();
    let agent = agent_override
        .map(str::to_owned)
        .or_else(|| std::env::var("AXREL_AGENT_ID").ok())
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());
    if let Some(agent) = agent {
        headers.push(("x-axrel-agent", agent));
    }
    if let Ok(token) = std::env::var("AXREL_CHANNEL_TURN_TOKEN")
        && !token.trim().is_empty()
    {
        headers.push(("x-axrel-channel-turn-token", token));
    }
    if let Ok(session) = std::env::var("AXREL_TOOL_SESSION")
        && !session.trim().is_empty()
    {
        headers.push(("x-axrel-tool-session", session));
    }
    headers
}

#[cfg(test)]
mod tests {
    use super::*;
    use axrel_domain::RequestState;

    #[test]
    fn maps_transport_errors_to_honest_request_state() {
        let http = offline(uds_client::UdsClientError::Http(
            "connection reset".to_owned(),
        ));
        assert_eq!(http.request_state, RequestState::SentUnknown);
        let connect = offline(uds_client::UdsClientError::Connect(
            "/tmp/missing.sock".to_owned(),
        ));
        assert_eq!(connect.request_state, RequestState::NotSent);
    }
}
