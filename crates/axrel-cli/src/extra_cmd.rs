//! CLI handlers for `resume` (channel session handoff to native terminal).

use axrel_domain::RequestState;
use axrel_infra::{AxrelPaths, channels};
use axrel_ipc::{AgentErrorEnvelope, RemoteSessionListResponse};

use crate::uds_client;

pub async fn cmd_resume(
    paths: &AxrelPaths,
    session_id: Option<String>,
    channel: Option<String>,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let mut uri = "/v1/sessions?limit=50".to_owned();
    if let Some(channel) = channel.filter(|value| !value.trim().is_empty()) {
        uri.push_str("&channel_uid=");
        uri.push_str(&crate::sync_cmd::url_escape(&channel));
    }
    let (code, body) = uds_client::send_json(&paths.agent_sock(), "GET", &uri, None)
        .await
        .map_err(crate::uds_error_envelope)?;
    ensure_ok(code, &body)?;
    let list: RemoteSessionListResponse = serde_json::from_str(&body)
        .map_err(|e| err("decode_failed", e.to_string(), "Retry `axrel resume`"))?;

    if let Some(target_id) = session_id {
        let Some(sess) = list.sessions.iter().find(|s| s.id == target_id) else {
            return Err(err(
                "session_not_found",
                format!("session not found: {target_id}"),
                "Run `axrel resume` to list recent sessions",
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
        let quoted_args: Vec<String> = args.iter().map(|a| shell_quote(a)).collect();
        let command = format!(
            "cd {} && {} {}",
            shell_quote(&sess.cwd),
            prog,
            quoted_args.join(" ")
        );
        if json {
            println!(
                "{}",
                serde_json::json!({
                    "id": sess.id,
                    "agent": sess.agent,
                    "cwd": sess.cwd,
                    "program": prog,
                    "args": args,
                    "command": command,
                })
            );
        } else {
            println!("{command}");
        }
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

fn shell_quote(raw: &str) -> String {
    if !raw.is_empty()
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':' | '='))
    {
        return raw.to_owned();
    }
    format!("'{}'", raw.replace('\'', "'\"'\"'"))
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
        "Run `axrel doctor --json`",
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
