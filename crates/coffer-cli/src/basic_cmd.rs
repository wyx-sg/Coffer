//! Basic CLI handlers: status, doctor, daemon, and secret CRUD.

use std::io::Read;
use std::process::ExitCode;

use coffer_app::collect_status;
use coffer_domain::RequestState;
use coffer_infra::env_hardening::detect_untrusted_proxy_env;
use coffer_infra::master_key;
use coffer_infra::{CofferPaths, HostEnvironment};
use coffer_ipc::{
    AgentErrorEnvelope, SecretListResponse, SecretMutateResponse, SecretSetRequest, StatusSnapshot,
};

use crate::uds_client;
use crate::{SecretCommand, make_err};

pub async fn cmd_status(paths: &CofferPaths, json: bool) -> Result<(), AgentErrorEnvelope> {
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
        if let Some(proxy) = &snapshot.proxy
            && proxy.status == "degraded"
        {
            println!(
                "warning: proxy is degraded: {}",
                proxy.degraded_reason.as_deref().unwrap_or("unknown")
            );
        }
    }
    Ok(())
}

pub async fn cmd_doctor(paths: &CofferPaths, json: bool) -> Result<(), AgentErrorEnvelope> {
    let daemon_ok = matches!(
        uds_client::send_json(&paths.daemon_sock(), "GET", "/v1/status", None).await,
        Ok((200, _))
    );
    let proxy_status = uds_client::send_json(&paths.daemon_sock(), "GET", "/v1/status", None)
        .await
        .ok()
        .and_then(|(code, body)| {
            if code == 200 {
                serde_json::from_str::<StatusSnapshot>(&body).ok()
            } else {
                None
            }
        })
        .and_then(|s| s.proxy);
    let untrusted_env = detect_untrusted_proxy_env();
    let tier = coffer_infra::detect_security_tier().as_str();
    let git_ok = paths.vault_dir().join(".git").exists();
    let agents = coffer_infra::agent_sync::agents_status(
        paths,
        &coffer_infra::reconciler::user_home_dir(),
        None,
    )
    .ok();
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
                "proxy": proxy_status,
                "agents": agents.as_ref().map(|a| &a.agents),
                "skill_drift": agents.as_ref().map(|a| &a.skill_drift),
                "global_md": agents.as_ref().map(|a| &a.global_md),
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
        if let Some(proxy) = proxy_status
            && proxy.status == "degraded"
        {
            println!(
                "warning: proxy degraded: {}",
                proxy
                    .degraded_reason
                    .unwrap_or_else(|| "unknown".to_owned())
            );
        }
    }
    Ok(())
}

pub async fn cmd_daemon(
    paths: &CofferPaths,
    dev_http: Option<String>,
) -> Result<(), AgentErrorEnvelope> {
    let (master_ikm, _origin) = master_key::load_or_init_master_key(paths).map_err(|err| {
        make_err(
            "master_key_unavailable",
            err.to_string(),
            "Start via signed Coffer.app --daemon for Keychain protection or set COFFER_TEST_KEY_HEX in debug builds",
        )
    })?;
    #[cfg(debug_assertions)]
    if let Some(addr) = dev_http {
        return coffer_daemon::serve_dev_tcp(
            paths.clone(),
            master_ikm.as_slice(),
            &addr,
            crate::wait_for_shutdown_signal(),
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

    coffer_daemon::serve_uds(
        paths.clone(),
        master_ikm.as_slice(),
        crate::wait_for_shutdown_signal(),
    )
    .await
    .map_err(|err| {
        if let coffer_daemon::DaemonError::Db(coffer_infra::sqlite::DbError::SchemaTooNew {
            ..
        }) = &err
        {
            make_err(
                "database_schema_too_new",
                err.to_string(),
                "Upgrade Coffer before opening this runs.db",
            )
        } else if matches!(err, coffer_daemon::DaemonError::V1LayoutDetected(_)) {
            make_err(
                "v1_layout_detected",
                err.to_string(),
                "Run `coffer migrate` to copy v1 data to an isolated v2 target before starting v2 on this home",
            )
        } else if matches!(err, coffer_daemon::DaemonError::AlreadyRunning(_)) {
            make_err(
                "daemon_already_running",
                err.to_string(),
                "Use the existing daemon or stop it first",
            )
        } else {
            make_err(
                "daemon_failed",
                err.to_string(),
                "Check permissions on ~/.coffer-v2/run and retry",
            )
        }
    })
}

#[cfg(feature = "e2e")]
pub async fn cmd_daemon_e2e(paths: &CofferPaths, port: u16) -> Result<(), AgentErrorEnvelope> {
    let (master_ikm, _origin) = master_key::load_or_init_master_key(paths).map_err(|err| {
        make_err(
            "master_key_unavailable",
            err.to_string(),
            "Set COFFER_TEST_KEY_HEX or start via Coffer.app",
        )
    })?;
    coffer_daemon::serve_e2e_tcp(
        paths.clone(),
        master_ikm.as_slice(),
        port,
        crate::wait_for_shutdown_signal(),
    )
    .await
    .map_err(|err| {
        make_err(
            "daemon_failed",
            err.to_string(),
            "Check 127.0.0.1 port availability",
        )
    })
}

#[cfg(not(feature = "e2e"))]
pub async fn cmd_daemon_e2e(_paths: &CofferPaths, _port: u16) -> Result<(), AgentErrorEnvelope> {
    Err(make_err(
        "e2e_feature_disabled",
        "build with `--features e2e` to enable --e2e-tcp-port".to_owned(),
        "Re-run `make verify-e2e`",
    ))
}

#[allow(clippy::cognitive_complexity)]
pub async fn cmd_secret(
    action: SecretCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let sock = paths.daemon_sock();
    match action {
        SecretCommand::List => {
            let (code, body) = uds_client::send_json(&sock, "GET", "/v1/secrets", None)
                .await
                .map_err(crate::daemon_offline_err)?;
            crate::ensure_ok(code, &body)?;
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
                label: None,
                description: None,
            })
            .map_err(|e| make_err("encode_failed", e.to_string(), "Retry command"))?;
            let (code, body) = uds_client::send_json(&sock, "POST", "/v1/secrets", Some(payload))
                .await
                .map_err(crate::daemon_offline_err)?;
            crate::ensure_ok(code, &body)?;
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
                    .map_err(crate::daemon_offline_err)?;
            crate::ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(resp) = serde_json::from_str::<SecretMutateResponse>(&body) {
                println!("removed {}", resp.uri);
            }
            Ok(())
        }
        SecretCommand::Show { name } => {
            let (code, body) =
                uds_client::send_json(&sock, "GET", &format!("/v1/secrets/{name}"), None)
                    .await
                    .map_err(crate::daemon_offline_err)?;
            crate::ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
                let label = value
                    .get("label")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&name);
                println!(
                    "{label}  uri={}  bindings={}",
                    value
                        .get("uri")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or(""),
                    value
                        .get("bindings")
                        .and_then(serde_json::Value::as_array)
                        .map(Vec::len)
                        .unwrap_or(0)
                );
            }
            Ok(())
        }
        SecretCommand::Bindings { name } => {
            let (code, body) =
                uds_client::send_json(&sock, "GET", &format!("/v1/secrets/{name}"), None)
                    .await
                    .map_err(crate::daemon_offline_err)?;
            crate::ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(value) = serde_json::from_str::<serde_json::Value>(&body) {
                for binding in value
                    .get("bindings")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    println!(
                        "{}  {}  {}",
                        binding
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or(""),
                        binding
                            .get("kind")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or(""),
                        binding
                            .get("target")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                    );
                }
            }
            Ok(())
        }
        SecretCommand::Revoke { name, binding_id } => {
            let (code, body) = uds_client::send_json(
                &sock,
                "DELETE",
                &format!("/v1/secrets/{name}/bindings/{binding_id}"),
                None,
            )
            .await
            .map_err(crate::daemon_offline_err)?;
            crate::ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else {
                println!("revoked binding {binding_id} for secret://{name}");
            }
            Ok(())
        }
        SecretCommand::Key { action } => {
            crate::secret_key_cmd::run_key_cmd(action, paths, json).await
        }
    }
}

#[allow(dead_code)]
fn _keep_state(_: RequestState, _: ExitCode) {}
