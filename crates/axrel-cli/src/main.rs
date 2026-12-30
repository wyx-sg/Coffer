//! Zero-Keychain-entitlement `axrel` CLI entrypoint.

mod agents_cmd;
mod approval_cmd;
mod basic_cmd;
mod channel_cmd;
mod channel_cmd_add;
mod channel_config_cmd;
mod cli_defs;
mod doctor_cmd;
mod doctor_fix;
mod extra_cmd;
mod kb_cmd;
mod kb_cmd_util;
mod mcp_cmd;
mod mcp_shim;
mod mcp_shim_schema;
mod migrate_cmd;
mod ops_cmd;
mod ops_view_cmd;
mod provider_cmd;
mod provider_proxy_cmd;
mod run_cmd;
mod secret_key_cmd;
mod session_cmd;
mod skill_cmd;
mod skill_cmd_common;
mod support_bundle;
mod sync_cmd;
mod sync_cmd_extra;
mod sync_cmd_local;
mod sync_pair_cmd;
mod term_style;
mod tool_cmd;
mod uds_client;
mod update_cmd;
mod update_minisign;

use std::process::ExitCode;

use clap::{CommandFactory, Parser};

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
pub(crate) use cli_defs::SecretCommand;
use cli_defs::{Cli, Command, CompletionShell, DaemonSubcommand};

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            if matches!(
                err.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) {
                let _ = err.print();
                return ExitCode::from(term_style::EXIT_OK);
            }
            let wants_json = std::env::args().any(|a| a == "--json");
            if wants_json {
                let value = serde_json::json!({
                    "error_code": "usage_error",
                    "message": err.to_string().trim(),
                    "request_state": RequestState::NotSent,
                    "next_action": "Run `axrel --help` to check command syntax",
                    "trace_id": uds_client::process_trace_id(),
                });
                if let Ok(text) = serde_json::to_string(&value) {
                    eprintln!("{text}");
                }
            } else {
                let _ = err.print();
            }
            return ExitCode::from(term_style::EXIT_USAGE);
        }
    };
    let paths = AxrelPaths::default_for_build();
    let command = cli.command.unwrap_or(Command::Status);
    if let Command::Completions { shell } = command {
        let target = match shell {
            CompletionShell::Zsh => clap_complete::Shell::Zsh,
            CompletionShell::Bash => clap_complete::Shell::Bash,
            CompletionShell::Fish => clap_complete::Shell::Fish,
        };
        let mut cmd = Cli::command();
        let mut buf = Vec::new();
        clap_complete::generate(target, &mut cmd, "axrel", &mut buf);
        let _ = std::io::Write::write_all(&mut std::io::stdout(), &buf);
        return ExitCode::from(term_style::EXIT_OK);
    }
    let is_daemon = matches!(command, Command::Daemon { .. });
    if is_daemon {
        axrel_infra::env_hardening::strip_untrusted_proxy_env();
    }
    let runtime = if is_daemon {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
    } else {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
    };
    let runtime = match runtime {
        Ok(rt) => rt,
        Err(err) => {
            if cli.json {
                let value = serde_json::json!({
                    "error_code": "runtime_init",
                    "message": err.to_string(),
                    "request_state": RequestState::NotSent,
                    "next_action": "Check OS thread/FD limits and retry",
                    "trace_id": uds_client::process_trace_id(),
                });
                if let Ok(text) = serde_json::to_string(&value) {
                    eprintln!("{text}");
                }
            } else {
                eprintln!("error [runtime_init]: {err}");
            }
            return ExitCode::from(term_style::EXIT_ERROR);
        }
    };
    match runtime.block_on(run(command, &paths, cli.json)) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(term_style::EXIT_ERROR)),
        Err(err) => {
            let exit_code = term_style::exit_code_for_error(&err);
            if cli.json {
                let mut value =
                    serde_json::to_value(&err).unwrap_or_else(|_| serde_json::json!({}));
                if let Some(obj) = value.as_object_mut() {
                    obj.insert(
                        "trace_id".to_owned(),
                        serde_json::Value::String(uds_client::process_trace_id().to_owned()),
                    );
                }
                let text = serde_json::to_string(&value)
                    .unwrap_or_else(|_| "{\"error_code\":\"encode_error\"}".to_owned());
                eprintln!("{text}");
            } else {
                let color = term_style::stderr_color_enabled(false);
                eprintln!(
                    "{} [{}]: {} ({})",
                    term_style::err_text("error", color),
                    err.error_code,
                    err.message,
                    err.next_action
                );
            }
            ExitCode::from(exit_code)
        }
    }
}

#[allow(clippy::cognitive_complexity)]
async fn run(command: Command, paths: &AxrelPaths, json: bool) -> Result<i32, AgentErrorEnvelope> {
    match command {
        Command::Status => basic_cmd::cmd_status(paths, json).await.map(|()| 0),
        Command::Doctor { fix, dry_run } => doctor_cmd::cmd_doctor(paths, fix, dry_run, json)
            .await
            .map(|()| 0),
        Command::Completions { .. } => Ok(0),
        Command::SupportBundle { out } => support_bundle::cmd_support_bundle(paths, out, json)
            .await
            .map(|()| 0),
        Command::Daemon {
            #[cfg(debug_assertions)]
            dev_http,
            #[cfg(feature = "e2e")]
            e2e_tcp_port,
            action,
        } => {
            if matches!(action, Some(DaemonSubcommand::Status)) {
                return basic_cmd::cmd_status(paths, json).await.map(|()| 0);
            }
            #[cfg(feature = "e2e")]
            if let Some(port) = e2e_tcp_port {
                return basic_cmd::cmd_daemon_e2e(paths, port).await.map(|()| 0);
            }
            #[cfg(debug_assertions)]
            {
                basic_cmd::cmd_daemon(paths, dev_http).await.map(|()| 0)
            }
            #[cfg(not(debug_assertions))]
            {
                basic_cmd::cmd_daemon(paths, None).await.map(|()| 0)
            }
        }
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
        Command::Mcp { action } => mcp_cmd::run_mcp_cmd(action, paths, json).await.map(|()| 0),
        Command::McpShim { agent } => mcp_shim::run_mcp_shim(&paths.agent_sock(), agent)
            .await
            .map_err(|e| make_err("mcp_shim_failed", e.to_string(), "Ensure daemon is running"))
            .map(|()| 0),
        Command::Usage {
            by_task,
            task,
            since,
        } => ops_view_cmd::cmd_usage_v2(by_task, task, since, paths, json)
            .await
            .map(|()| 0),
        Command::Log {
            daemon,
            mcp,
            stderr,
            server,
            level,
            trace,
            limit,
            since,
        } => ops_view_cmd::cmd_log_v2(
            daemon, mcp, stderr, server, level, trace, limit, since, paths, json,
        )
        .await
        .map(|()| 0),
        Command::Skill { action } => skill_cmd::run_skill_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Kb { action } => kb_cmd::run_kb_cmd(action, paths, json).await,
        Command::Agents { action } => agents_cmd::run_agents_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Resume {
            session_id,
            channel,
        } => extra_cmd::cmd_resume(paths, session_id, channel, json)
            .await
            .map(|()| 0),
        Command::Sync { action } => sync_cmd::run_sync_cmd(action, paths, json).await,
        Command::Channel { action } => channel_cmd::run_channel_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Approval { action } => approval_cmd::run_approval_cmd(action, paths, json)
            .await
            .map(|()| 0),
        Command::Db { action } => ops_cmd::run_db_cmd(action, paths, json).await.map(|()| 0),
        Command::Config { action } => ops_cmd::run_config_cmd(action, paths, json).map(|()| 0),
        Command::Service { action } => ops_cmd::run_service_cmd(action, paths, json).map(|()| 0),
        Command::Update { action } => update_cmd::run_update_cmd(action, json).await.map(|()| 0),
        Command::Uninstall {
            dry_run,
            purge_vault,
            yes,
        } => ops_cmd::run_uninstall_cmd(dry_run, purge_vault, yes, paths, json).map(|()| 0),
        Command::Migrate { action } => {
            migrate_cmd::run_migrate_cmd(action, paths, json).map(|()| 0)
        }
        Command::Notify {
            system,
            title,
            text,
            key,
            resolved,
        } => ops_cmd::run_notify_cmd(system, title, text, key, resolved, paths, json)
            .await
            .map(|()| 0),
    }
}

pub(crate) fn uds_request_state(err: &uds_client::UdsClientError) -> RequestState {
    match err {
        uds_client::UdsClientError::Connect(_) => RequestState::NotSent,
        uds_client::UdsClientError::Http(_) => RequestState::SentUnknown,
    }
}

pub(crate) fn uds_error_envelope(err: uds_client::UdsClientError) -> AgentErrorEnvelope {
    let state = uds_request_state(&err);
    match state {
        RequestState::NotSent => AgentErrorEnvelope {
            error_code: "daemon_unreachable".to_owned(),
            message: err.to_string(),
            request_state: state,
            next_action: "Start Axrel.app or run `axrel daemon` first".to_owned(),
        },
        _ => AgentErrorEnvelope {
            error_code: "daemon_transport_error".to_owned(),
            message: err.to_string(),
            request_state: state,
            next_action: "Check `axrel status`; do not retry mutating calls automatically"
                .to_owned(),
        },
    }
}

pub(crate) fn daemon_offline_err(err: uds_client::UdsClientError) -> AgentErrorEnvelope {
    uds_error_envelope(err)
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
        "Run `axrel doctor --json` for diagnostics",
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
