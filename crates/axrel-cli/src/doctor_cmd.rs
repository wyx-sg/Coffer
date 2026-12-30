//! `axrel doctor` handler: daemon `/v1/doctor` first with local fallback diagnostics.

use axrel_infra::AxrelPaths;
use axrel_infra::env_hardening::detect_untrusted_proxy_env;
use axrel_ipc::{AgentErrorEnvelope, StatusSnapshot};

use crate::term_style;

pub async fn cmd_doctor(
    paths: &AxrelPaths,
    fix: bool,
    dry_run: bool,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    if fix {
        return crate::doctor_fix::cmd_doctor_fix(paths, dry_run, json);
    }
    if let Ok((200, body)) =
        crate::uds_client::send_json(&paths.agent_sock(), "GET", "/v1/doctor", None).await
        && let Ok(report) = serde_json::from_str::<serde_json::Value>(&body)
    {
        if json {
            println!(
                "{}",
                serde_json::to_string(&report).unwrap_or_else(|_| "{}".to_owned())
            );
        } else {
            println!(
                "home={}  tier={}  ok={}",
                report
                    .get("home_dir")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                report
                    .get("security_tier")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
                report.get("ok").and_then(|v| v.as_bool()).unwrap_or(true)
            );
            for check in report
                .get("checks")
                .and_then(|v| v.as_array())
                .map(Vec::as_slice)
                .unwrap_or(&[])
            {
                let severity = check
                    .get("severity")
                    .and_then(|v| v.as_str())
                    .unwrap_or("ok");
                if severity != "ok" {
                    let color = term_style::stdout_color_enabled(false);
                    let badge = if severity == "error" {
                        term_style::err_text(&format!("[{severity}]"), color)
                    } else {
                        term_style::warn_text(&format!("[{severity}]"), color)
                    };
                    println!(
                        "{badge} {}: {}",
                        check.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                        check.get("message").and_then(|v| v.as_str()).unwrap_or("")
                    );
                    if let Some(next) = check
                        .get("next_action")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                    {
                        println!("       next: {next}");
                    }
                }
            }
        }
        return Ok(());
    }
    let status_snap = crate::uds_client::send_json(&paths.agent_sock(), "GET", "/v1/status", None)
        .await
        .ok()
        .and_then(|(code, body)| {
            if code == 200 {
                serde_json::from_str::<StatusSnapshot>(&body).ok()
            } else {
                None
            }
        });
    let daemon_ok = status_snap.is_some();
    let proxy_status = status_snap.and_then(|s| s.proxy);
    let untrusted_env = detect_untrusted_proxy_env();
    let tier = axrel_infra::detect_security_tier().as_str();
    let git_ok = paths.vault_dir().join(".git").exists();
    let agents = axrel_infra::agent_sync::agents_status(
        paths,
        &axrel_infra::reconciler::user_home_dir(),
        None,
    )
    .ok();
    let mut checks = Vec::new();
    if !daemon_ok {
        checks.push(serde_json::json!({
            "id": "daemon_unreachable",
            "category": "daemon",
            "severity": "error",
            "status": "error",
            "message": "Axrel daemon is not running",
            "next_action": "Open Axrel.app or run `axrel daemon`"
        }));
    } else {
        checks.push(serde_json::json!({
            "id": "daemon_doctor_unavailable",
            "category": "daemon",
            "severity": "error",
            "status": "error",
            "message": "Daemon responded on /v1/status but /v1/doctor failed",
            "next_action": "Inspect `axrel log --daemon --since 1h` and restart the daemon"
        }));
    }
    if axrel_infra::sync::rotate::rotation_marker_path(paths).exists() {
        checks.push(serde_json::json!({
            "id": "secrets.rotation_in_progress",
            "category": "secrets",
            "severity": "error",
            "status": "error",
            "message": "Interrupted master-key rotation detected",
            "next_action": "Recover in Axrel.app Settings › Security"
        }));
    }
    if !untrusted_env.is_empty() {
        checks.push(serde_json::json!({
            "id": "security.untrusted_proxy_env",
            "category": "security",
            "severity": "warn",
            "status": "warn",
            "message": format!("Untrusted proxy/CA env vars set: {}", untrusted_env.join(", ")),
            "next_action": "Unset untrusted proxy/CA variables before launching agents"
        }));
    }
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
                "ok": false,
                "checks": checks,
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
        for check in &checks {
            let severity = check
                .get("severity")
                .and_then(|v| v.as_str())
                .unwrap_or("warn");
            println!(
                "[{severity}] {}: {}",
                check.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                check.get("message").and_then(|v| v.as_str()).unwrap_or("")
            );
            if let Some(next) = check.get("next_action").and_then(|v| v.as_str()) {
                println!("       next: {next}");
            }
        }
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
