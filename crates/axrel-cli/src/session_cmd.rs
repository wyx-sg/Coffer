//! `axrel session start`: mint a `AXREL_TOOL_SESSION` lease token.

use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
use clap::Subcommand;
use serde_json::Value;

use crate::uds_client;

#[derive(Subcommand)]
pub enum SessionCommand {
    /// Start a tool session lease and print `export AXREL_TOOL_SESSION=<token>`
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
                    .map_err(crate::uds_error_envelope)?;
            crate::ensure_ok(code, &body)?;
            if json {
                println!("{body}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                println!(
                    "export AXREL_TOOL_SESSION={}",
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
