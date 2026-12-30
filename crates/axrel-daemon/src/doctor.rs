//! Unified `/v1/doctor` diagnostics: knowledge health checks plus sync/agents state.

use std::sync::Arc;

use axrel_infra::agent_sync::agents_status;
use axrel_infra::global_hosts::global_status_with_hosts;
use axrel_infra::kb_lint::lint_knowledge;
use axrel_infra::kb_summary::{list_collection_summaries, today_epoch_days};
use axrel_infra::reconciler::user_home_dir;
use axum::Json;
use axum::extract::State;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::DaemonState;

fn check(
    id: &str,
    category: &str,
    severity: &str,
    message: impl Into<String>,
    next_action: Option<&str>,
) -> Value {
    json!({
        "id": id,
        "category": category,
        "severity": severity,
        "status": severity,
        "message": message.into(),
        "next_action": next_action,
    })
}

fn knowledge_checks(state: &DaemonState) -> (Vec<Value>, Value) {
    let paths = &state.paths;
    let user_home = user_home_dir();
    let trash_purged = axrel_infra::kb_trash::purge_expired_trash(paths, 30);
    let mut checks = Vec::new();
    let global = global_status_with_hosts(paths, &user_home);
    let malformed_hosts: Vec<String> = global
        .hosts
        .iter()
        .filter(|h| h.status == "malformed")
        .map(|h| h.display_name.clone())
        .collect();
    let outdated_hosts: Vec<String> = global
        .hosts
        .iter()
        .filter(|h| matches!(h.status.as_str(), "missing" | "outdated") && h.installed && h.enabled)
        .map(|h| format!("{} ({})", h.display_name, h.status))
        .collect();
    if !malformed_hosts.is_empty() {
        checks.push(check(
            "knowledge.global_delivery",
            "knowledge",
            "error",
            format!(
                "Malformed global instruction blocks: {}",
                malformed_hosts.join(", ")
            ),
            Some("Repair the Axrel managed markers manually, then run Sync to agents"),
        ));
    } else if !outdated_hosts.is_empty() {
        checks.push(check(
            "knowledge.global_delivery",
            "knowledge",
            "warn",
            format!(
                "Global instructions need delivery: {}",
                outdated_hosts.join(", ")
            ),
            Some("Open Knowledge or run `axrel agents sync`"),
        ));
    } else {
        checks.push(check(
            "knowledge.global_delivery",
            "knowledge",
            "ok",
            if global.exists {
                "Global instructions are delivered to detected hosts"
            } else {
                "global.md is not created yet"
            },
            None,
        ));
    }
    if global.too_long {
        checks.push(check(
            "knowledge.global_too_long",
            "knowledge",
            "warn",
            global
                .warning
                .clone()
                .unwrap_or_else(|| "global.md is longer than 80 lines".to_owned()),
            Some("Shorten vault/instructions/global.md to <= 80 lines"),
        ));
    }
    let summaries = list_collection_summaries(paths);
    let invalid: Vec<String> = summaries
        .iter()
        .filter(|c| c.config_error.is_some())
        .map(|c| c.name.clone())
        .collect();
    if invalid.is_empty() {
        checks.push(check(
            "knowledge.readme_invalid",
            "knowledge",
            "ok",
            "All collection README frontmatter parses",
            None,
        ));
    } else {
        checks.push(check(
            "knowledge.readme_invalid",
            "knowledge",
            "error",
            format!(
                "Invalid collection README frontmatter: {}",
                invalid.join(", ")
            ),
            Some("Open the collection README and fix the YAML frontmatter"),
        ));
    }
    let lint = lint_knowledge(paths, None, today_epoch_days());
    if lint.error_count > 0 {
        checks.push(check(
            "knowledge.lint_errors",
            "knowledge",
            "error",
            format!(
                "{} knowledge lint error(s) (broken links, malformed frontmatter)",
                lint.error_count
            ),
            Some("Open Knowledge → collection → Problems to review and fix"),
        ));
    } else {
        checks.push(check(
            "knowledge.lint_errors",
            "knowledge",
            "ok",
            "No knowledge lint errors",
            None,
        ));
    }
    if lint.warning_count > 0 {
        checks.push(check(
            "knowledge.lint_warnings",
            "knowledge",
            "info",
            format!("{} knowledge lint warning(s)", lint.warning_count),
            Some("Review Problems per collection and copy a fix prompt"),
        ));
    }
    let knowledge = json!({
        "global_delivery": global,
        "readme_invalid_count": invalid.len(),
        "lint_errors": lint.error_count,
        "lint_warnings": lint.warning_count,
        "collections": summaries.len(),
        "trash_purged": trash_purged,
    });
    (checks, knowledge)
}

pub async fn handle_doctor(State(state): State<Arc<DaemonState>>) -> Response {
    let paths = state.paths.clone();
    let daemon_state = Arc::clone(&state);
    let computed = tokio::task::spawn_blocking(move || knowledge_checks(&daemon_state)).await;
    let (mut checks, knowledge) = match computed {
        Ok((checks, knowledge)) => (checks, knowledge),
        Err(err) => (
            vec![check(
                "knowledge.check_failed",
                "knowledge",
                "error",
                format!("Failed to compute knowledge checks: {err}"),
                Some("Run `axrel doctor --json`"),
            )],
            json!({}),
        ),
    };
    let sync_checks = crate::sync_doctor::doctor_checks(&state).await;
    checks.extend(sync_checks);
    if let Some(marker) = axrel_infra::sync::rotate::read_rotation_marker(&paths) {
        checks.push(check(
            "secrets.rotation_in_progress",
            "secrets",
            "error",
            format!(
                "Interrupted master-key rotation detected ({} -> {}, {} secret(s))",
                marker.old_fingerprint,
                marker.new_fingerprint,
                marker.secrets.len()
            ),
            Some("Run `axrel secret recover-rotation` to finish re-encrypting remaining secrets"),
        ));
    }
    let agents = agents_status(&paths, &user_home_dir(), None).ok();
    let snapshot = axrel_app::collect_status(
        &axrel_infra::HostEnvironment::from_paths(paths.clone()),
        state.secrets.list().map(|l| l.len()).unwrap_or(0),
    );
    let untrusted = axrel_infra::env_hardening::detect_untrusted_proxy_env();
    if !untrusted.is_empty() {
        checks.push(check(
            "security.untrusted_proxy_env",
            "security",
            "warn",
            format!("Untrusted proxy/CA env vars set: {}", untrusted.join(", ")),
            Some("Unset untrusted proxy/CA variables before launching agents"),
        ));
    }
    let worst = checks.iter().any(|c| c["severity"] == "error");
    let ok = !worst;
    let report: Value = json!({
        "version": env!("CARGO_PKG_VERSION"),
        "home_dir": paths.home().display().to_string(),
        "security_tier": snapshot.security_tier.as_str(),
        "daemon_reachable": true,
        "vault_git_initialized": paths.vault_dir().join(".git").exists(),
        "untrusted_proxy_env": untrusted,
        "proxy": snapshot.proxy,
        "agents": agents.as_ref().map(|a| &a.agents),
        "skill_drift": agents.as_ref().map(|a| &a.skill_drift),
        "global_md": agents.as_ref().map(|a| &a.global_md),
        "ok": ok,
        "checks": checks,
        "knowledge": knowledge,
    });
    Json(report).into_response()
}
