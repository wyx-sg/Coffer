//! Zero-Keychain-entitlement `coffer` CLI entrypoint.

mod channel_cmd;
mod channel_cmd_add;
mod extra_cmd;
mod mcp_shim;
mod tool_cmd;
mod uds_client;

use std::io::Read;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use coffer_app::collect_status;
use coffer_domain::RequestState;
use coffer_infra::env_hardening::detect_untrusted_proxy_env;
use coffer_infra::{CofferPaths, HostEnvironment};
use coffer_ipc::{
    AgentErrorEnvelope, SecretListResponse, SecretMutateResponse, SecretSetRequest, StatusSnapshot,
};

#[derive(Parser)]
#[command(
    name = "coffer",
    version,
    about = "Local-first AI agent control plane & secret vault"
)]
struct Cli {
    /// Emit machine-readable JSON output
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum Command {
    /// Show daemon status and active security tier
    Status,
    /// Run environment and security boundary diagnostics
    Doctor,
    /// Run the local UDS daemon (in debug builds, optionally pass `--dev-http 127.0.0.1:38479`)
    Daemon {
        #[arg(long)]
        dev_http: Option<String>,
    },
    /// Search and invoke tools (`coffer tool search|call`)
    Tool {
        #[command(subcommand)]
        action: tool_cmd::ToolCommand,
    },
    /// Inspect tool groups and switch active environments (`coffer tools list|env`)
    Tools {
        #[command(subcommand)]
        action: tool_cmd::ToolsAdminCommand,
    },
    /// Manage encrypted `secret://<name>` credential references
    Secret {
        #[command(subcommand)]
        action: SecretCommand,
    },
    /// Optional thin stdio MCP bridge (`coffer mcp-shim`)
    McpShim,
    /// Show raw token & cache-hit proxy usage telemetry
    Usage,
    /// Query recent SQLite security audit log entries
    Log {
        #[arg(long, default_value_t = 30)]
        limit: i64,
    },
    /// Manage shared skills under `~/.coffer/vault/skills/`
    Skill {
        #[command(subcommand)]
        action: extra_cmd::SkillCommand,
    },
    /// List pure Markdown knowledge docs under `~/.coffer/vault/knowledge/`
    Kb {
        #[command(subcommand)]
        action: extra_cmd::KbCommand,
    },
    /// Sync shared skills to installed Claude Code / Codex / Gemini
    Agents {
        #[command(subcommand)]
        action: extra_cmd::AgentsCommand,
    },
    /// List or hand off recent remote channel sessions to your native terminal
    Resume { session_id: Option<String> },
    /// Back up or restore `~/.coffer/vault/` via Git
    Vault {
        #[command(subcommand)]
        action: extra_cmd::VaultCommand,
    },
    /// Manage chat channels (Telegram / SeaTalk / external bridge)
    Channel {
        #[command(subcommand)]
        action: channel_cmd::ChannelCommand,
    },
}

#[derive(Subcommand)]
enum SecretCommand {
    /// List stored `secret://<name>` references
    List,
    /// Encrypt and store a secret (reads value from `--stdin` or `--value`)
    Set {
        name: String,
        #[arg(long)]
        value: Option<String>,
        #[arg(long)]
        stdin: bool,
    },
    /// Delete a stored secret reference
    Rm { name: String },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let paths = CofferPaths::default_for_build();
    let command = cli.command.unwrap_or(Command::Status);

    match run(command, &paths, cli.json).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            if cli.json {
                let text = serde_json::to_string(&err)
                    .unwrap_or_else(|_| "{\"error_code\":\"encode_error\"}".to_owned());
                eprintln!("{text}");
            } else {
                eprintln!(
                    "error [{}]: {} ({})",
                    err.error_code, err.message, err.next_action
                );
            }
            ExitCode::from(1)
        }
    }
}

async fn run(command: Command, paths: &CofferPaths, json: bool) -> Result<(), AgentErrorEnvelope> {
    match command {
        Command::Status => cmd_status(paths, json).await,
        Command::Doctor => cmd_doctor(paths, json).await,
        Command::Daemon { dev_http } => cmd_daemon(paths, dev_http).await,
        Command::Tool { action } => tool_cmd::run_tool_cmd(action, paths, json).await,
        Command::Tools { action } => tool_cmd::run_tools_admin_cmd(action, paths, json).await,
        Command::McpShim => mcp_shim::run_mcp_shim(&paths.daemon_sock())
            .await
            .map_err(|e| make_err("mcp_shim_failed", e.to_string(), "Ensure daemon is running")),
        Command::Usage => extra_cmd::cmd_usage(paths, json).await,
        Command::Log { limit } => extra_cmd::cmd_log(paths, limit, json).await,
        Command::Skill { action } => extra_cmd::cmd_skill(action, paths, json),
        Command::Kb { action } => extra_cmd::cmd_kb(action, paths, json).await,
        Command::Agents { action } => extra_cmd::cmd_agents(action, paths, json),
        Command::Resume { session_id } => extra_cmd::cmd_resume(paths, session_id, json).await,
        Command::Secret { action } => cmd_secret(action, paths, json).await,
        Command::Vault { action } => extra_cmd::cmd_vault(action, paths, json),
        Command::Channel { action } => channel_cmd::run_channel_cmd(action, paths, json).await,
    }
}

async fn cmd_status(paths: &CofferPaths, json: bool) -> Result<(), AgentErrorEnvelope> {
    let snapshot =
        match uds_client::send_json(&paths.daemon_sock(), "GET", "/v1/status", None).await {
            Ok((200, body)) => serde_json::from_str::<StatusSnapshot>(&body).ok(),
            _ => None,
        }
        .unwrap_or_else(|| {
            let env = HostEnvironment::from_paths(paths.clone());
            collect_status(&env, 0)
        });

    if json {
        println!(
            "{}",
            serde_json::to_string(&snapshot).unwrap_or_else(|_| "{}".to_owned())
        );
    } else {
        println!(
            "coffer {}  tier={}  daemon={}  secrets={}  home={}",
            snapshot.version,
            snapshot.security_tier.as_str(),
            if snapshot.daemon_running {
                "running"
            } else {
                "stopped"
            },
            snapshot.secret_count,
            snapshot.home_dir,
        );
        for item in &snapshot.channel_attention {
            println!(
                "warning: channel {} is {}: {} ({})",
                item.channel_name,
                item.state.as_str(),
                item.detail,
                item.hint
            );
        }
    }
    Ok(())
}

async fn cmd_doctor(paths: &CofferPaths, json: bool) -> Result<(), AgentErrorEnvelope> {
    let daemon_ok = matches!(
        uds_client::send_json(&paths.daemon_sock(), "GET", "/v1/status", None).await,
        Ok((200, _))
    );
    let untrusted_env = detect_untrusted_proxy_env();
    let tier = coffer_infra::detect_security_tier().as_str();
    let git_ok = paths.vault_dir().join(".git").exists();
    if json {
        println!(
            "{}",
            serde_json::json!({
                "version": env!("CARGO_PKG_VERSION"),
                "home_dir": paths.home().display().to_string(),
                "security_tier": tier,
                "daemon_reachable": daemon_ok,
                "vault_git_initialized": git_ok,
                "untrusted_proxy_env": untrusted_env,
            })
        );
    } else {
        println!(
            "home={}  tier={}  daemon={}  vault_git={}",
            paths.home().display(),
            tier,
            if daemon_ok { "reachable" } else { "stopped" },
            if git_ok { "ok" } else { "uninitialized" }
        );
    }
    Ok(())
}

async fn cmd_daemon(
    paths: &CofferPaths,
    dev_http: Option<String>,
) -> Result<(), AgentErrorEnvelope> {
    // Dev/standalone ephemeral master key placeholder; macOS Tier 1 Keychain / Linux Tier 2-3 land next.
    let dev_key = b"coffer-v2-dev-ephemeral-key-32b!";
    #[cfg(debug_assertions)]
    if let Some(addr) = dev_http {
        return coffer_daemon::serve_dev_tcp(
            paths.clone(),
            dev_key,
            &addr,
            wait_for_shutdown_signal(),
        )
        .await
        .map_err(|err| {
            make_err(
                "daemon_failed",
                err.to_string(),
                "Check port availability and ~/.coffer-v2 permissions",
            )
        });
    }
    #[cfg(not(debug_assertions))]
    let _ = dev_http;

    coffer_daemon::serve_uds(paths.clone(), dev_key, wait_for_shutdown_signal())
        .await
        .map_err(|err| {
            make_err(
                "daemon_failed",
                err.to_string(),
                "Check permissions on ~/.coffer-v2/run and retry",
            )
        })
}

async fn cmd_secret(
    action: SecretCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let sock = paths.daemon_sock();
    match action {
        SecretCommand::List => {
            let (code, body) = uds_client::send_json(&sock, "GET", "/v1/secrets", None)
                .await
                .map_err(daemon_offline_err)?;
            ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(list) = serde_json::from_str::<SecretListResponse>(&body) {
                if list.secrets.is_empty() {
                    println!("No secrets stored.");
                } else {
                    for uri in list.secrets {
                        println!("{uri}");
                    }
                }
            }
            Ok(())
        }
        SecretCommand::Set { name, value, stdin } => {
            let raw_value = if stdin {
                let mut buf = String::new();
                std::io::stdin().read_to_string(&mut buf).map_err(|e| {
                    make_err("stdin_failed", e.to_string(), "Pipe secret via stdin")
                })?;
                buf.trim_end_matches(['\r', '\n']).to_owned()
            } else if let Some(v) = value {
                v
            } else {
                return Err(make_err(
                    "missing_secret_value",
                    "pass --stdin or --value <secret>".to_owned(),
                    "Pipe the secret value with `printf '%s' \"$VAL\" | coffer secret set <name> --stdin`",
                ));
            };
            let payload = serde_json::to_string(&SecretSetRequest {
                name,
                value: raw_value,
            })
            .map_err(|e| make_err("encode_failed", e.to_string(), "Retry command"))?;
            let (code, body) = uds_client::send_json(&sock, "POST", "/v1/secrets", Some(payload))
                .await
                .map_err(daemon_offline_err)?;
            ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<SecretMutateResponse>(&body) {
                println!("stored {}", resp.uri);
            }
            Ok(())
        }
        SecretCommand::Rm { name } => {
            let (code, body) =
                uds_client::send_json(&sock, "DELETE", &format!("/v1/secrets/{name}"), None)
                    .await
                    .map_err(daemon_offline_err)?;
            ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<SecretMutateResponse>(&body) {
                println!("removed {}", resp.uri);
            }
            Ok(())
        }
    }
}

fn daemon_offline_err(err: uds_client::UdsClientError) -> AgentErrorEnvelope {
    make_err(
        "daemon_unreachable",
        err.to_string(),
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
    Err(make_err(
        "daemon_http_error",
        format!("daemon returned HTTP {status}: {body}"),
        "Run `coffer doctor --json` for diagnostics",
    ))
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

fn make_err(code: &str, message: String, next_action: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next_action.to_owned(),
    }
}
