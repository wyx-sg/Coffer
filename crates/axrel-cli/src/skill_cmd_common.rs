//! Shared helpers for `axrel skill` CLI commands.

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_infra::reconciler::user_home_dir;
use axrel_infra::skill_config::set_skill_enabled;
use axrel_infra::vault_git::{skill_history, skill_rollback};
use axrel_ipc::{
    AgentErrorEnvelope, SkillCheckResponse, SkillHistoryEntry, SkillHistoryResponse,
    SkillRollbackRequest, SkillRollbackResponse, SkillToggleRequest,
};
use serde_json::json;

use crate::sync_cmd::url_escape;
use crate::uds_client;

pub(crate) fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

pub(crate) fn from_body(code: u16, body: &str) -> AgentErrorEnvelope {
    serde_json::from_str::<AgentErrorEnvelope>(body).unwrap_or_else(|_| {
        envelope(
            "daemon_http_error",
            format!("HTTP {code}: {body}"),
            "Run `axrel doctor --json`",
        )
    })
}

pub(crate) async fn call(
    paths: &AxrelPaths,
    method: &str,
    uri: &str,
    body: Option<String>,
) -> Result<Result<String, (u16, String)>, AgentErrorEnvelope> {
    let result = uds_client::send_json(&paths.admin_sock(), method, uri, body).await;
    match result {
        Ok((code, body)) => {
            if (200..300).contains(&code) {
                Ok(Ok(body))
            } else {
                Ok(Err((code, body)))
            }
        }
        Err(err) => Err(crate::uds_error_envelope(err)),
    }
}

pub(crate) fn output_json<T: serde::Serialize>(value: &T) -> Result<(), AgentErrorEnvelope> {
    let text = serde_json::to_string(value)
        .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
    println!("{text}");
    Ok(())
}

pub(crate) async fn run_toggle_skill(
    paths: &AxrelPaths,
    json: bool,
    name: &str,
    enabled: bool,
) -> Result<(), AgentErrorEnvelope> {
    let req = SkillToggleRequest { enabled };
    let payload = serde_json::to_string(&req)
        .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
    match call(
        paths,
        "POST",
        &format!("/v1/skills/{}/toggle", url_escape(name)),
        Some(payload),
    )
    .await
    {
        Ok(Ok(body)) => {
            if json {
                println!("{body}");
            } else {
                println!("skill {name} enabled={enabled}");
            }
            let sync_payload = serde_json::to_string(&axrel_ipc::AgentsSyncRequest::default())
                .unwrap_or_else(|_| "{}".to_owned());
            let _ = call(paths, "POST", "/v1/agents/sync", Some(sync_payload)).await;
            Ok(())
        }
        Ok(Err((code, body))) => Err(from_body(code, &body)),
        Err(_) => {
            set_skill_enabled(&paths.vault_dir(), name, enabled)
                .map_err(|e| envelope("skill_toggle_failed", e.to_string(), "Check vault"))?;
            let _ = axrel_infra::agent_sync::agents_sync(
                paths,
                &user_home_dir(),
                &axrel_ipc::AgentsSyncRequest::default(),
                &axrel_infra::agent_manifest::default_axrel_bin(),
            );
            if json {
                return output_json(&json!({"name": name, "enabled": enabled}));
            }
            println!("skill {name} enabled={enabled}");
            Ok(())
        }
    }
}

pub(crate) fn print_check(resp: &SkillCheckResponse) {
    for skill in &resp.skills {
        println!(
            "{}  valid={}  {}",
            skill.name, skill.valid, skill.description
        );
    }
    if !resp.missing_commands.is_empty() {
        println!("missing commands: {}", resp.missing_commands.join(", "));
    }
    if !resp.missing_secrets.is_empty() {
        println!("missing secrets: {}", resp.missing_secrets.join(", "));
    }
    if !resp.missing_tools.is_empty() {
        println!("missing tools: {}", resp.missing_tools.join(", "));
    }
    for warning in &resp.warnings {
        println!("warning: {warning}");
    }
}

pub(crate) async fn run_history(
    paths: &AxrelPaths,
    json: bool,
    name: &str,
    limit: usize,
) -> Result<(), AgentErrorEnvelope> {
    let uri = format!("/v1/skills/{}/history?limit={limit}", url_escape(name));
    match call(paths, "GET", &uri, None).await {
        Ok(Ok(body)) => {
            if json {
                println!("{body}");
            } else if let Ok(response) = serde_json::from_str::<SkillHistoryResponse>(&body) {
                for e in response.entries {
                    println!("{} {} {} {}", e.short_commit, e.date, e.author, e.subject);
                }
            }
            Ok(())
        }
        Ok(Err((code, body))) => Err(from_body(code, &body)),
        Err(_) => {
            let history = skill_history(&paths.vault_dir(), name, limit)
                .map_err(|e| envelope("skill_history_failed", e.to_string(), "Init vault git"))?;
            let response = SkillHistoryResponse {
                name: name.to_owned(),
                dirty: history.dirty,
                entries: history
                    .entries
                    .into_iter()
                    .map(|e| SkillHistoryEntry {
                        commit: e.commit,
                        short_commit: e.short_commit,
                        date: e.date,
                        author: e.author,
                        subject: e.subject,
                    })
                    .collect(),
            };
            if json {
                return output_json(&response);
            }
            for e in response.entries {
                println!("{} {} {} {}", e.short_commit, e.date, e.author, e.subject);
            }
            Ok(())
        }
    }
}

pub(crate) async fn run_rollback(
    paths: &AxrelPaths,
    json: bool,
    name: &str,
    rev: &str,
    force: bool,
) -> Result<(), AgentErrorEnvelope> {
    let req = SkillRollbackRequest {
        rev: rev.to_owned(),
        force,
    };
    let payload = serde_json::to_string(&req)
        .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
    match call(
        paths,
        "POST",
        &format!("/v1/skills/{}/rollback", url_escape(name)),
        Some(payload),
    )
    .await
    {
        Ok(Ok(body)) => {
            if json {
                println!("{body}");
            } else if let Ok(response) = serde_json::from_str::<SkillRollbackResponse>(&body) {
                println!("{}", response.message);
            }
            Ok(())
        }
        Ok(Err((code, body))) => Err(from_body(code, &body)),
        Err(_) => {
            let res = skill_rollback(&paths.vault_dir(), name, rev, force).map_err(|e| {
                envelope(
                    "skill_rollback_failed",
                    e.to_string(),
                    "Check revision and git state",
                )
            })?;
            let response = SkillRollbackResponse {
                name: res.name,
                rev: res.rev,
                short_rev: res.short_rev,
                changed: res.changed,
                message: res.message,
            };
            if json {
                return output_json(&response);
            }
            println!("{}", response.message);
            Ok(())
        }
    }
}
