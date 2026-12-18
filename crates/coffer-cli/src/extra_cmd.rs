//! CLI handlers for `usage`, `log`, `vault`, and `resume`.

use clap::Subcommand;
use coffer_domain::RequestState;
use coffer_infra::{CofferPaths, channels, vault_git};
use coffer_ipc::{AgentErrorEnvelope, RemoteSessionListResponse, VaultSyncResponse};

use crate::uds_client;

#[derive(Subcommand)]
pub enum VaultCommand {
    /// Initialize `~/.coffer/vault/` locally or clone from a Git remote
    Init {
        #[arg(long)]
        from: Option<String>,
    },
    /// Commit and push vault snapshot to configured Git remote
    Push,
    /// Fast-forward pull vault updates from Git remote
    Pull,
    /// Set or clear the vault Git remote URL
    Remote { url: Option<String> },
}

pub fn cmd_vault(
    action: VaultCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let outcome = match action {
        VaultCommand::Init { from: Some(url) } => {
            vault_git::init_from_remote(&paths.vault_dir(), &url).map(|o| ("init", o))
        }
        VaultCommand::Init { from: None } => {
            vault_git::init_local(&paths.vault_dir()).map(|o| ("init", o))
        }
        VaultCommand::Push => vault_git::vault_push(&paths.vault_dir()).map(|o| ("push", o)),
        VaultCommand::Pull => vault_git::vault_pull(&paths.vault_dir()).map(|o| ("pull", o)),
        VaultCommand::Remote { url } => {
            let value = url.unwrap_or_default();
            vault_git::set_remote_url(&paths.vault_dir(), &value).map(|o| ("remote", o))
        }
    }
    .map_err(|e| {
        err(
            "vault_git_failed",
            e.to_string(),
            "Verify git is installed and check ~/.coffer/vault",
        )
    })?;
    let resp = VaultSyncResponse {
        action: outcome.0.to_owned(),
        changed: outcome.1.changed,
        detail: outcome.1.detail,
    };
    if json {
        println!(
            "{}",
            serde_json::to_string(&resp).unwrap_or_else(|_| "{}".to_owned())
        );
    } else {
        println!("{}: {}", resp.action, resp.detail);
    }
    Ok(())
}

pub async fn cmd_resume(
    paths: &CofferPaths,
    session_id: Option<String>,
    channel: Option<String>,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let mut uri = "/v1/sessions?limit=50".to_owned();
    if let Some(channel) = channel.filter(|value| !value.trim().is_empty()) {
        uri.push_str("&channel_uid=");
        uri.push_str(&channel);
    }
    let (code, body) = uds_client::send_json(&paths.daemon_sock(), "GET", &uri, None)
        .await
        .map_err(offline)?;
    ensure_ok(code, &body)?;
    let list: RemoteSessionListResponse = serde_json::from_str(&body)
        .map_err(|e| err("decode_failed", e.to_string(), "Retry `coffer resume`"))?;

    if let Some(target_id) = session_id {
        let Some(sess) = list.sessions.iter().find(|s| s.id == target_id) else {
            return Err(err(
                "session_not_found",
                format!("session not found: {target_id}"),
                "Run `coffer resume` to list recent sessions",
            ));
        };
        let (prog, args) = channels::build_resume_command(&sess.agent, &sess.native_session_id)
            .map_err(|e| {
                err(
                    "unsupported_agent",
                    e.to_string(),
                    "Resume manually in your terminal",
                )
            })?;
        println!("cd {} && {} {}", sess.cwd, prog, args.join(" "));
        return Ok(());
    }

    if json {
        println!("{body}");
    } else if list.sessions.is_empty() {
        println!("No remote sessions recorded yet.");
    } else {
        for s in list.sessions {
            println!(
                "{}  [{} · {}]  {}  ({})",
                s.id, s.source, s.agent, s.title, s.cwd
            );
        }
    }
    Ok(())
}

fn offline(e: uds_client::UdsClientError) -> AgentErrorEnvelope {
    err(
        "daemon_unreachable",
        e.to_string(),
        "Start Coffer.app or run `coffer daemon` first",
    )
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
        format!("HTTP {status}: {body}"),
        "Run `coffer doctor --json`",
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
