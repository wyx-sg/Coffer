//! Zero-Keychain-entitlement `coffer` CLI entrypoint.

mod agents_cmd;
mod approval_cmd;
mod basic_cmd;
mod channel_cmd;
mod channel_cmd_add;
mod extra_cmd;
mod kb_cmd;
mod mcp_shim;
mod provider_cmd;
mod run_cmd;
mod secret_key_cmd;
mod session_cmd;
mod skill_cmd;
mod skill_cmd_common;
mod tool_cmd;
mod uds_client;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use coffer_domain::RequestState;
use coffer_infra::CofferPaths;
use coffer_ipc::AgentErrorEnvelope;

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
    /// Run the local UDS daemon (debug builds optionally accept `--dev-http`)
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
    /// Manage model providers, projections and health
    Provider {
        #[command(subcommand)]
        action: provider_cmd::ProviderCommand,
    },
    /// Local proxy helpers (zero-Keychain bearer token for apiKeyHelper)
    Proxy {
        #[command(subcommand)]
        action: provider_cmd::ProxyCommand,
    },
    /// Run one child process with controlled `secret://` injection and stream masking
    Run {
        #[arg(long = "secret")]
        secrets: Vec<String>,
        #[arg(long = "env-file")]
        env_file: Option<String>,
        #[arg(long = "no-masking")]
        no_masking: bool,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Tool session leases (`coffer session start`)
    Session {
        #[command(subcommand)]
        action: session_cmd::SessionCommand,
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
        action: skill_cmd::SkillCommand,
    },
    /// Knowledge collections, lint and four-signal search
    Kb {
        #[command(subcommand)]
        action: kb_cmd::KbCommand,
    },
    /// Manage five local agent hosts (status/sync/unsync/enable/disable)
    Agents {
        #[command(subcommand)]
        action: agents_cmd::AgentsCommand,
    },
    /// List or hand off recent remote channel sessions to your native terminal
    Resume { session_id: Option<String> },
    /// Back up or restore `~/.coffer/vault/` via Git
    Vault {
        #[command(subcommand)]
        action: extra_cmd::VaultCommand,
    },
    /// Submit, query and verify out-of-band R3 approvals (no approve/reject)
    Approval {
        #[command(subcommand)]
        action: approval_cmd::ApprovalCommand,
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
    /// Master key fingerprint and encrypted `.cfk` backup/import
    Key {
        #[command(subcommand)]
        action: secret_key_cmd::SecretKeyCommand,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let paths = CofferPaths::default_for_build();
    let command = cli.command.unwrap_or(Command::Status);
    if matches!(command, Command::Daemon { .. }) {
        coffer_infra::env_hardening::strip_untrusted_proxy_env();
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("error [runtime_init]: {err}");
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(run(command, &paths, cli.json)) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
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

#[allow(clippy::cognitive_complexity)]
async fn run(command: Command, paths: &CofferPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    match command {
        Command::Status => basic_cmd::cmd_status(paths, json).await.map(|()| 0),
        Command::Doctor => basic_cmd::cmd_doctor(paths, json).await.map(|()| 0),
        Command::Daemon { dev_http } => basic_cmd::cmd_daemon(paths, dev_http).await.map(|()| 0),
        Command::Tool { action } => tool_cmd::run_tool_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Tools { action } => tool_cmd::run_tools_admin_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Secret { action } => basic_cmd::cmd_secret(action, paths, json).await.map(|()| 0),
        Command::Provider { action } => provider_cmd::run_provider_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Proxy { action } => provider_cmd::run_proxy_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Run {
            secrets,
            env_file,
            no_masking,
            command,
        } => {
            run_cmd::run(
                run_cmd::RunOptions {
                    secrets,
                    env_file,
                    no_masking,
                    command,
                },
                paths,
            )
            .await
        }
        Command::Session { action } => session_cmd::run_session_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::McpShim => mcp_shim::run_mcp_shim(&paths.daemon_sock())
            .await
            .map_err(|e| make_err("mcp_shim_failed", e.to_string(), "Ensure daemon is running"))
            .map(|()| 0),
        Command::Usage => extra_cmd::cmd_usage(paths, json).await.map(|()| 0),
        Command::Log { limit } => extra_cmd::cmd_log(paths, limit, json).await.map(|()| 0),
        Command::Skill { action } => skill_cmd::run_skill_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Kb { action } => kb_cmd::run_kb_cmd(action, paths, json).await,
        Command::Agents { action } => agents_cmd::run_agents_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Resume { session_id } => extra_cmd::cmd_resume(paths, session_id, json)
            .await
            .map(|()| 0),
        Command::Vault { action } => extra_cmd::cmd_vault(action, paths, json).map(|()| 0),
        Command::Channel { action } => channel_cmd::run_channel_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Approval { action } => approval_cmd::run_approval_cmd(action, paths, json)
            .await
            .map(|()| 0),
    }
}

pub(crate) fn daemon_offline_err(err: uds_client::UdsClientError) -> AgentErrorEnvelope {
    make_err(
        "daemon_unreachable",
        err.to_string(),
        "Start Coffer.app or run `coffer daemon` first",
    )
}

pub(crate) fn ensure_ok(status: u16, body: &str) -> Result<(), AgentErrorEnvelope> {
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

pub(crate) async fn wait_for_shutdown_signal() {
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

pub(crate) fn make_err(code: &str, message: String, next_action: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next_action.to_owned(),
    }
}
