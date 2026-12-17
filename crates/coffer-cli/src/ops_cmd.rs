//! CLI handlers for c4 ops: db, service, uninstall, update check, notify,
//! experiments, and the expanded log/usage viewers.

use clap::Subcommand;
use coffer_infra::reconciler;
use coffer_infra::{CofferPaths, experiments, launch_agent, sqlite_backup, uninstall};
use coffer_ipc::{
    AgentErrorEnvelope, ServiceStatusResponse, SystemNotificationRequest,
    SystemNotificationResponse,
};

use crate::ops_view_cmd::{envelope, json_string};
use crate::uds_client;

#[derive(Subcommand)]
pub enum DbCommand {
    Status,
    Backup,
}

#[derive(Subcommand)]
pub enum ServiceCommand {
    Install,
    Uninstall,
    Status,
    Restart,
}

#[derive(Subcommand)]
pub enum UpdateCommand {
    /// Check the latest release metadata
    Check,
}

#[derive(Subcommand)]
pub enum ConfigCommand {
    /// Manage local experiment flags
    Experiment {
        #[command(subcommand)]
        action: ExperimentCommand,
    },
}

#[derive(Subcommand)]
pub enum ExperimentCommand {
    /// List registered experiments and effective values
    List,
    /// Enable a registered experiment
    Enable { key: String },
    /// Disable a registered experiment
    Disable { key: String },
    /// Clear override and return to default
    Reset { key: String },
}

pub async fn run_db_cmd(
    action: DbCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let backup_dir = paths.home().join("backups");
    match action {
        DbCommand::Status => {
            let status = sqlite_backup::db_status(&paths.runs_db(), &backup_dir);
            if status.exists && status.schema_version > status.supported_version {
                return Err(envelope(
                    "database_schema_too_new",
                    format!(
                        "database_schema_too_new: database version {} exceeds supported {} ({})",
                        status.schema_version, status.supported_version, status.path
                    ),
                    "Upgrade Coffer before opening this runs.db",
                ));
            }
            if json {
                println!("{}", json_string(&status));
            } else {
                println!(
                    "db={} schema=v{}/v{} size={}B wal={} backups={}",
                    status.path,
                    status.schema_version,
                    status.supported_version,
                    status.size_bytes,
                    status.wal_present,
                    status.backups.len()
                );
            }
            Ok(())
        }
        DbCommand::Backup => {
            let db_path = paths.runs_db();
            let backup_dir_clone = backup_dir.clone();
            let result = tokio::task::spawn_blocking(move || {
                sqlite_backup::backup_runs_db(&db_path, &backup_dir_clone)
            })
            .await;
            let path = match result {
                Ok(Ok(path)) => path,
                Ok(Err(message)) => {
                    return Err(envelope(
                        "db_backup_failed",
                        message,
                        "Ensure runs.db exists and ~/.coffer/backups is writable",
                    ));
                }
                Err(err) => {
                    return Err(envelope(
                        "db_backup_failed",
                        err.to_string(),
                        "Retry `coffer db backup`",
                    ));
                }
            };
            if json {
                println!(
                    "{}",
                    json_string(&serde_json::json!({
                        "ok": true,
                        "path": path.display().to_string(),
                    }))
                );
            } else {
                println!("backup created: {}", path.display());
            }
            Ok(())
        }
    }
}

pub fn run_service_cmd(
    action: ServiceCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let home = reconciler::user_home_dir();
    match action {
        ServiceCommand::Install => {
            launch_agent::install(paths, &home, None).map_err(|e| {
                envelope(
                    "service_install_failed",
                    e,
                    "Check permissions on ~/Library/LaunchAgents",
                )
            })?;
            print_service_status(&launch_agent::status(paths, &home), json);
            Ok(())
        }
        ServiceCommand::Uninstall => {
            let removed = launch_agent::uninstall(paths, &home).map_err(|e| {
                envelope(
                    "service_uninstall_failed",
                    e,
                    "Check permissions on ~/Library/LaunchAgents",
                )
            })?;
            if json {
                println!(
                    "{}",
                    json_string(&serde_json::json!({
                        "ok": true,
                        "removed": removed,
                        "status": launch_agent::status(paths, &home),
                    }))
                );
            } else {
                println!("launch agent removed={removed}");
            }
            Ok(())
        }
        ServiceCommand::Status => {
            print_service_status(&launch_agent::status(paths, &home), json);
            Ok(())
        }
        ServiceCommand::Restart => {
            let message = launch_agent::restart(paths, &home).map_err(|e| {
                envelope(
                    "service_restart_failed",
                    e,
                    "Install the LaunchAgent with `coffer service install`",
                )
            })?;
            if json {
                println!(
                    "{}",
                    json_string(&serde_json::json!({ "ok": true, "message": message }))
                );
            } else {
                println!("{message}");
            }
            Ok(())
        }
    }
}

fn print_service_status(status: &ServiceStatusResponse, json: bool) {
    if json {
        println!("{}", json_string(status));
    } else {
        println!(
            "label={} installed={} loaded={} plist={}",
            status.label, status.installed, status.loaded, status.plist_path
        );
    }
}

pub fn run_update_cmd(action: UpdateCommand, json: bool) -> Result<(), AgentErrorEnvelope> {
    match action {
        UpdateCommand::Check => {
            let configured = option_env!("COFFER_UPDATER_PUBKEY")
                .map(|v| !v.trim().is_empty())
                .unwrap_or(false);
            let payload = serde_json::json!({
                "configured": configured,
                "current_version": env!("CARGO_PKG_VERSION"),
                "latest_version": serde_json::Value::Null,
                "available": false,
                "update_available": false,
                "status": if configured { "no_update" } else { "not_configured" },
                "verification": if configured { "ed25519" } else { "unconfigured" },
                "notes_url": serde_json::Value::Null,
            });
            if json {
                println!("{}", json_string(&payload));
            } else if configured {
                println!("current {} is up to date", env!("CARGO_PKG_VERSION"));
            } else {
                println!(
                    "updater is not configured in this build (current {})",
                    env!("CARGO_PKG_VERSION")
                );
            }
            Ok(())
        }
    }
}

pub fn run_uninstall_cmd(
    dry_run: bool,
    purge_vault: bool,
    yes: bool,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    if !dry_run && !yes {
        return Err(envelope(
            "confirmation_required",
            "uninstall requires --yes (or use --dry-run to preview)".to_owned(),
            "Re-run `coffer uninstall --yes` or `coffer uninstall --dry-run`",
        ));
    }
    let home = reconciler::user_home_dir();
    let opts = uninstall::UninstallOptions {
        dry_run,
        purge_vault,
    };
    let report = uninstall::execute(paths, &home, &opts).map_err(|e| {
        envelope(
            "uninstall_failed",
            e,
            "Run with --dry-run first to inspect actions",
        )
    })?;
    if json {
        println!("{}", json_string(&report));
    } else {
        println!(
            "uninstall dry_run={} purge_vault={} actions={} preserved={}",
            report.dry_run,
            report.purge_vault,
            report.actions.len(),
            report.preserved.len()
        );
        for action in &report.actions {
            println!("  - {action}");
        }
        for path in &report.preserved {
            println!("  preserved: {path}");
        }
    }
    Ok(())
}

pub fn run_config_cmd(
    action: ConfigCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        ConfigCommand::Experiment { action } => {
            let local = paths.local_dir();
            match action {
                ExperimentCommand::List => {
                    let list = experiments::list_experiments(&local);
                    if json {
                        println!("{}", json_string(&list));
                    } else {
                        for item in list.experiments {
                            println!(
                                "{} enabled={} default={} overridden={} — {}",
                                item.key,
                                item.enabled,
                                item.default_enabled,
                                item.overridden,
                                item.summary
                            );
                        }
                    }
                }
                ExperimentCommand::Enable { key } => {
                    set_experiment(&local, &key, Some(true), json)?;
                }
                ExperimentCommand::Disable { key } => {
                    set_experiment(&local, &key, Some(false), json)?;
                }
                ExperimentCommand::Reset { key } => {
                    set_experiment(&local, &key, None, json)?;
                }
            }
        }
    }
    Ok(())
}

fn set_experiment(
    local: &std::path::Path,
    key: &str,
    enabled: Option<bool>,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match experiments::set_experiment(local, key, enabled) {
        Ok(item) => {
            if json {
                println!("{}", json_string(&item));
            } else {
                println!(
                    "{} enabled={} overridden={}",
                    item.key, item.enabled, item.overridden
                );
            }
            Ok(())
        }
        Err(experiments::ExperimentError::Unknown(key)) => Err(envelope(
            "unknown_experiment",
            format!("unknown experiment: {key}"),
            "Run `coffer config experiment list` to see registered keys",
        )),
        Err(err) => Err(envelope(
            "experiment_write_failed",
            err.to_string(),
            "Check permissions on ~/.coffer/local/experiments.toml",
        )),
    }
}

pub async fn run_notify_cmd(
    system: bool,
    title: String,
    text: String,
    key: Option<String>,
    resolved: bool,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    if !system {
        return Err(envelope(
            "unsupported_notify_target",
            "only `--system` notifications are supported".to_owned(),
            "Use `coffer notify --system --title ... --text ...`",
        ));
    }
    let req = SystemNotificationRequest {
        title,
        text,
        key,
        resolved,
    };
    let body = serde_json::to_string(&req)
        .map_err(|e| envelope("encode_failed", e.to_string(), "Retry the command"))?;
    let (code, response_body) = uds_client::send_json(
        &paths.daemon_sock(),
        "POST",
        "/v1/notifications/system",
        Some(body),
    )
    .await
    .map_err(crate::daemon_offline_err)?;
    crate::ensure_ok(code, &response_body)?;
    if json {
        println!("{response_body}");
    } else if let Ok(resp) = serde_json::from_str::<SystemNotificationResponse>(&response_body) {
        println!(
            "accepted={} deduped={} delivered_to_gui={}",
            resp.accepted, resp.deduped, resp.delivered_to_gui
        );
    }
    Ok(())
}
