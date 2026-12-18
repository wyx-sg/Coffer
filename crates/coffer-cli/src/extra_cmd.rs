//! CLI handlers for `resume` (channel session handoff to native terminal).

use coffer_domain::RequestState;
use coffer_infra::{CofferPaths, channels};
use coffer_ipc::{AgentErrorEnvelope, RemoteSessionListResponse};

use crate::uds_client;

pub async fn cmd_resume(
    paths: &CofferPaths,
    session_id: Option<String>,
    channel: Option<String>,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    let mut uri = "/v1/sessions?limit=50".to_owned();
    if let Some(channel) = channel.filter(|value| !value.trim().is_empty()) {
        uri.push_str("&channel_uid=");
        uri.push_str(&channel);
    }
    let (code, body) = uds_client::send_json(&paths.daemon_sock(), "GET", &uri, None)
        .await
        .map_err(offline)?;
    ensure_ok(code, &body)?;
    let list: RemoteSessionListResponse = serde_json::from_str(&body)
        .map_err(|e| err("decode_failed", e.to_string(), "Retry `coffer resume`"))?;

    if let Some(target_id) = session_id {
        let Some(sess) = list.sessions.iter().find(|s| s.id == target_id) else {
            return Err(err(
                "session_not_found",
                format!("session not found: {target_id}"),
                "Run `coffer resume` to list recent sessions",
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
        println!("cd {} && {} {}", sess.cwd, prog, args.join(" "));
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

fn offline(e: uds_client::UdsClientError) -> AgentErrorEnvelope {
    err(
        "daemon_unreachable",
        e.to_string(),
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
    Err(err(
        "daemon_http_error",
        format!("HTTP {status}: {body}"),
        "Run `coffer doctor --json`",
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
