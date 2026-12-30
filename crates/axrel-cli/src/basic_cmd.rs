//! Basic CLI handlers: status, doctor, daemon, and secret CRUD.

use std::io::Read;

use axrel_app::collect_status;
use axrel_infra::master_key;
use axrel_infra::{AxrelPaths, HostEnvironment};
use axrel_ipc::{
    AgentErrorEnvelope, SecretListResponse, SecretMutateResponse, SecretSetRequest, StatusSnapshot,
};

use crate::sync_cmd::url_escape;
use crate::uds_client;
use crate::{SecretCommand, make_err};

pub async fn cmd_status(paths: &AxrelPaths, json: bool) -> Result<(), AgentErrorEnvelope> {
    let snapshot =
        match uds_client::send_json(&paths.agent_sock(), "GET", "/v1/status", None).await {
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
        let color = crate::term_style::stdout_color_enabled(false);
        let daemon_label = if snapshot.daemon_running {
            crate::term_style::ok_text("running", color)
        } else {
            crate::term_style::warn_text("stopped", color)
        };
        println!(
            "axrel {}  tier={}  daemon={}  secrets={}  home={}",
            snapshot.version,
            snapshot.security_tier.as_str(),
            daemon_label,
            snapshot.secret_count,
            snapshot.home_dir,
        );
        for item in &snapshot.channel_attention {
            println!(
                "{} channel {} is {}: {} ({})",
                crate::term_style::warn_text("warning:", color),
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
                "{} proxy is degraded: {}",
                crate::term_style::warn_text("warning:", color),
                proxy.degraded_reason.as_deref().unwrap_or("unknown")
            );
        }
    }
    Ok(())
}

pub async fn cmd_daemon(
    paths: &AxrelPaths,
    dev_http: Option<String>,
) -> Result<(), AgentErrorEnvelope> {
    let (master_ikm, _origin) = master_key::load_or_init_master_key(paths).map_err(|err| {
        make_err(
            "master_key_unavailable",
            err.to_string(),
            "Start via signed Axrel.app --daemon for Keychain protection or set AXREL_TEST_KEY_HEX in debug builds",
        )
    })?;
    #[cfg(debug_assertions)]
    if let Some(addr) = dev_http {
        return axrel_daemon::serve_dev_tcp(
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
                "Check port availability and ~/.axrel-v2 permissions",
            )
        });
    }
    #[cfg(not(debug_assertions))]
    let _ = dev_http;

    axrel_daemon::serve_uds(
        paths.clone(),
        master_ikm.as_slice(),
        crate::wait_for_shutdown_signal(),
    )
    .await
    .map_err(|err| {
        if let axrel_daemon::DaemonError::Db(axrel_infra::sqlite::DbError::SchemaTooNew {
            ..
        }) = &err
        {
            make_err(
                "database_schema_too_new",
                err.to_string(),
                "Upgrade Axrel before opening this runs.db",
            )
        } else if matches!(err, axrel_daemon::DaemonError::V1LayoutDetected(_)) {
            make_err(
                "v1_layout_detected",
                err.to_string(),
                "Run `axrel migrate from-v1 --source <v1-dir> --target <v2-dir>` before starting v2 on this home",
            )
        } else if matches!(err, axrel_daemon::DaemonError::AlreadyRunning(_)) {
            make_err(
                "daemon_already_running",
                err.to_string(),
                "Use the existing daemon or stop it first",
            )
        } else {
            make_err(
                "daemon_failed",
                err.to_string(),
                &format!("Check permissions on {} and retry", paths.run_dir().display()),
            )
        }
    })
}

#[cfg(feature = "e2e")]
pub async fn cmd_daemon_e2e(paths: &AxrelPaths, port: u16) -> Result<(), AgentErrorEnvelope> {
    let (master_ikm, _origin) = master_key::load_or_init_master_key(paths).map_err(|err| {
        make_err(
            "master_key_unavailable",
            err.to_string(),
            "Set AXREL_TEST_KEY_HEX or start via Axrel.app",
        )
    })?;
    axrel_daemon::serve_e2e_tcp(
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

#[allow(clippy::cognitive_complexity)]
pub async fn cmd_secret(
    action: SecretCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let sock = paths.admin_sock();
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
                    "Pipe the secret value with `printf '%s' \"$VAL\" | axrel secret set <name> --stdin`",
                ));
            };
            let payload = serde_json::to_string(&SecretSetRequest {
                name,
                value: zeroize::Zeroizing::new(raw_value),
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
            let (code, body) = uds_client::send_json(
                &sock,
                "DELETE",
                &format!("/v1/secrets/{}", url_escape(&name)),
                None,
            )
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
            let (code, body) = uds_client::send_json(
                &sock,
                "GET",
                &format!("/v1/secrets/{}", url_escape(&name)),
                None,
            )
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
            let (code, body) = uds_client::send_json(
                &sock,
                "GET",
                &format!("/v1/secrets/{}", url_escape(&name)),
                None,
            )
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
                &format!(
                    "/v1/secrets/{}/bindings/{}",
                    url_escape(&name),
                    url_escape(&binding_id)
                ),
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
        SecretCommand::RecoverRotation => {
            let (code, body) = uds_client::send_json(
                &sock,
                "POST",
                "/v1/secrets/recover-rotation",
                Some("{}".to_owned()),
            )
            .await
            .map_err(crate::daemon_offline_err)?;
            crate::ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
                if v.get("recovered").and_then(serde_json::Value::as_bool) == Some(true) {
                    println!(
                        "recovered rotation: reencrypted={} already_current={} active_key={}",
                        v.get("reencrypted_count")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0),
                        v.get("already_current_count")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0),
                        v.get("new_fingerprint")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or(""),
                    );
                } else {
                    println!("no interrupted master-key rotation detected");
                }
            }
            Ok(())
        }
    }
}
