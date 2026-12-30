//! CLI handlers for `axrel agents status|sync|unsync|enable|disable`.

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_infra::agent_manifest::{default_axrel_bin, manifest_by_id};
use axrel_infra::agent_sync::{agents_status, agents_sync, agents_unsync};
use axrel_infra::reconciler::user_home_dir;
use axrel_infra::skill_config::set_agent_enabled;
use axrel_ipc::{
    AgentErrorEnvelope, AgentToggleRequest, AgentsStatusResponse, AgentsSyncRequest,
    AgentsSyncResponse, AgentsUnsyncRequest, AgentsUnsyncResponse,
};
use clap::Subcommand;
use serde_json::json;

use crate::sync_cmd::url_escape;
use crate::uds_client;

#[derive(Subcommand)]
pub enum AgentsCommand {
    /// Show host install, skills drift, MCP, provider and global.md status
    Status {
        #[arg(long)]
        agent: Option<String>,
    },
    /// Deliver skills, axrel-guide, MCP gateway entries and global.md
    Sync {
        #[arg(long)]
        agent: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Non-invasively remove Axrel deliveries from hosts
    Unsync {
        #[arg(long)]
        agent: Option<String>,
    },
    /// Enable syncing for one host
    Enable { id: String },
    /// Disable syncing for one host and unsync it
    Disable { id: String },
}

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

fn from_body(code: u16, body: &str) -> AgentErrorEnvelope {
    serde_json::from_str::<AgentErrorEnvelope>(body).unwrap_or_else(|_| {
        envelope(
            "daemon_http_error",
            format!("HTTP {code}: {body}"),
            "Run `axrel doctor --json`",
        )
    })
}

async fn call(
    paths: &AxrelPaths,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> Result<Result<String, (u16, String)>, AgentErrorEnvelope> {
    match uds_client::send_json(&paths.admin_sock(), method, uri, body).await {
        Ok((code, body)) if (200..300).contains(&code) => Ok(Ok(body)),
        Ok((code, body)) => Ok(Err((code, body))),
        Err(_) => Err(envelope(
            "offline",
            "daemon unavailable".to_owned(),
            "Start Axrel.app or run `axrel daemon` first",
        )),
    }
}

pub async fn run_agents_cmd(
    action: AgentsCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        AgentsCommand::Status { agent } => {
            let uri = match &agent {
                Some(a) => format!("/v1/agents?agent={}", url_escape(a)),
                None => "/v1/agents".to_owned(),
            };
            match call(paths, "GET", &uri, None).await {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) = serde_json::from_str::<AgentsStatusResponse>(&body) {
                        print_status(&resp);
                    }
                    Ok(())
                }
                Ok(Err((code, body))) => Err(from_body(code, &body)),
                Err(_) => {
                    let resp = agents_status(paths, &user_home_dir(), agent.as_deref())
                        .map_err(|e| envelope("agent_status_failed", e, "Use a valid agent id"))?;
                    if json {
                        return print_json(&resp);
                    }
                    print_status(&resp);
                    Ok(())
                }
            }
        }
        AgentsCommand::Sync { agent, dry_run } => {
            let req = AgentsSyncRequest { agent, dry_run };
            let payload = serde_json::to_string(&req)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            match call(paths, "POST", "/v1/agents/sync", Some(payload)).await {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) = serde_json::from_str::<AgentsSyncResponse>(&body) {
                        print_sync(&resp);
                    }
                    Ok(())
                }
                Ok(Err((code, body))) => Err(from_body(code, &body)),
                Err(_) => {
                    let resp = agents_sync(paths, &user_home_dir(), &req, &default_axrel_bin())
                        .map_err(|e| envelope("agents_sync_failed", e, "Check host directories"))?;
                    if json {
                        return print_json(&resp);
                    }
                    print_sync(&resp);
                    Ok(())
                }
            }
        }
        AgentsCommand::Unsync { agent } => {
            let req = AgentsUnsyncRequest { agent };
            let payload = serde_json::to_string(&req)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            match call(paths, "POST", "/v1/agents/unsync", Some(payload)).await {
                Ok(Ok(body)) => {
                    if json {
                        println!("{body}");
                    } else if let Ok(resp) = serde_json::from_str::<AgentsUnsyncResponse>(&body) {
                        println!(
                            "removed skills={} mcp={} global={}",
                            resp.removed_skills.len(),
                            resp.removed_mcp.len(),
                            resp.removed_global_blocks.len()
                        );
                    }
                    Ok(())
                }
                Ok(Err((code, body))) => Err(from_body(code, &body)),
                Err(_) => {
                    let resp = agents_unsync(paths, &user_home_dir(), &req, &default_axrel_bin())
                        .map_err(|e| {
                        envelope("agents_unsync_failed", e, "Check host directories")
                    })?;
                    if json {
                        return print_json(&resp);
                    }
                    println!(
                        "removed skills={} mcp={} global={}",
                        resp.removed_skills.len(),
                        resp.removed_mcp.len(),
                        resp.removed_global_blocks.len()
                    );
                    Ok(())
                }
            }
        }
        AgentsCommand::Enable { id } => run_toggle_agents(paths, json, &id, true).await,
        AgentsCommand::Disable { id } => run_toggle_agents(paths, json, &id, false).await,
    }
}

async fn run_toggle_agents(
    paths: &AxrelPaths,
    json: bool,
    id: &str,
    enabled: bool,
) -> Result<(), AgentErrorEnvelope> {
    let req = AgentToggleRequest { enabled };
    let payload = serde_json::to_string(&req)
        .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
    match call(
        paths,
        "POST",
        &format!("/v1/agents/{}/toggle", url_escape(id)),
        Some(payload),
    )
    .await
    {
        Ok(Ok(body)) => {
            if json {
                println!("{body}");
            } else {
                println!("agent {id} enabled={enabled}");
            }
            Ok(())
        }
        Ok(Err((code, body))) => Err(from_body(code, &body)),
        Err(_) => {
            if manifest_by_id(id).is_none() {
                return Err(envelope(
                    "agent_not_found",
                    format!("unknown agent id: {id}"),
                    "Use claude, codex, antigravity or opencode",
                ));
            }
            set_agent_enabled(&paths.local_dir(), id, enabled)
                .map_err(|e| envelope("agent_toggle_failed", e.to_string(), "Check local dir"))?;
            if !enabled {
                let _ = agents_unsync(
                    paths,
                    &user_home_dir(),
                    &AgentsUnsyncRequest {
                        agent: Some(id.to_owned()),
                    },
                    &default_axrel_bin(),
                );
            }
            if json {
                return print_json(&json!({"id": id, "enabled": enabled}));
            }
            println!("agent {id} enabled={enabled}");
            Ok(())
        }
    }
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<(), AgentErrorEnvelope> {
    println!(
        "{}",
        serde_json::to_string(value).map_err(|e| envelope(
            "encode_failed",
            e.to_string(),
            "Retry"
        ))?
    );
    Ok(())
}

fn print_status(resp: &AgentsStatusResponse) {
    for agent in &resp.agents {
        println!(
            "{:<12} installed={:<5} enabled={:<5} skills={} drift={} mcp={} provider={} global={}",
            agent.id,
            agent.installed,
            agent.enabled,
            agent.synced_skills,
            agent.drift_count,
            agent.mcp_status,
            agent.provider_status,
            agent.global_instructions_status
        );
    }
    if let Some(warning) = &resp.global_md.warning {
        println!("warning: {warning}");
    }
    for warning in &resp.warnings {
        println!("warning: {warning}");
    }
}

fn print_sync(resp: &AgentsSyncResponse) {
    for agent in &resp.agents {
        println!(
            "{:<12} synced_skills={} mcp={} global={}",
            agent.display_name,
            agent.synced_skills,
            agent.mcp_status,
            agent.global_instructions_status
        );
    }
    println!(
        "axrel-guide updated={} (knowledge_docs={})",
        resp.guide_updated, resp.knowledge_docs
    );
    for warning in &resp.warnings {
        println!("warning: {warning}");
    }
}
