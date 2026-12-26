//! `axrel session start`: mint a `AXREL_TOOL_SESSION` lease token.

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
use clap::Subcommand;
use serde_json::Value;

use crate::uds_client;

#[derive(Subcommand)]
pub enum SessionCommand {
    /// Start a tool session lease and print `AXREL_TOOL_SESSION=<token>`
    Start,
}

pub async fn run_session_cmd(
    action: SessionCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        SessionCommand::Start => {
            let (code, body) =
                uds_client::send_json(&paths.agent_sock(), "POST", "/v1/sessions/tool", None)
                    .await
                    .map_err(|err| AgentErrorEnvelope {
                        error_code: "daemon_unreachable".to_owned(),
                        message: err.to_string(),
                        request_state: RequestState::NotSent,
                        next_action: "Start Axrel.app or run `axrel daemon` first".to_owned(),
                    })?;
            if !(200..300).contains(&code) {
                return Err(AgentErrorEnvelope {
                    error_code: "session_start_failed".to_owned(),
                    message: body,
                    request_state: RequestState::NotSent,
                    next_action: "Retry after checking daemon status".to_owned(),
                });
            }
            if json {
                println!("{body}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                println!(
                    "AXREL_TOOL_SESSION={}",
                    parsed
                        .get("session_token")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                );
            }
            Ok(())
        }
    }
}
