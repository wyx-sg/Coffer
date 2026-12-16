//! Local coding agent subprocess executor (`claude` / `codex` / `gemini`)
//! and generic `ExternalChannelBridge` stdin/stdout NDJSON runner (zero Keychain entitlements).

use std::path::Path;
use std::process::Stdio;

use coffer_ipc::RemoteSessionItem;
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::channels::{BridgeInboundEvent, BridgeOutboundMessage};
use crate::sqlite::RunsDb;

#[derive(Debug, Error)]
pub enum AgentRunnerError {
    #[error("unsupported agent: {0}")]
    UnsupportedAgent(String),
    #[error("failed to execute agent subprocess: {0}")]
    Io(#[from] std::io::Error),
    #[error("agent exited with status {0}")]
    NonZeroExit(i32),
}

#[derive(Debug, Clone)]
pub struct AgentTurnOutput {
    pub native_session_id: String,
    pub reply_text: String,
}

/// Dispatch a single prompt turn to a local coding agent and record the session in `runs.db`.
pub async fn run_agent_turn(
    agent: &str,
    prompt: &str,
    cwd: &Path,
    source: &str,
    db: Option<&RunsDb>,
) -> Result<AgentTurnOutput, AgentRunnerError> {
    let (program, args): (&str, Vec<&str>) = match agent {
        "claude" => ("claude", vec!["-p", prompt, "--output-format", "json"]),
        "codex" => ("codex", vec!["exec", prompt, "--json"]),
        "gemini" => ("gemini", vec!["-p", prompt]),
        other => return Err(AgentRunnerError::UnsupportedAgent(other.to_owned())),
    };

    let output = Command::new(program)
        .args(&args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await?;

    if !output.status.success() {
        return Err(AgentRunnerError::NonZeroExit(
            output.status.code().unwrap_or(-1),
        ));
    }

    let stdout_str = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let (native_session_id, reply_text) = extract_session_and_reply(&stdout_str);

    if let Some(runs_db) = db
        && !native_session_id.is_empty()
    {
        let title: String = prompt.chars().take(60).collect();
        let _ = runs_db.upsert_session(RemoteSessionItem {
            id: format!("{source}-{native_session_id}"),
            source: source.to_owned(),
            agent: agent.to_owned(),
            native_session_id: native_session_id.clone(),
            cwd: cwd.display().to_string(),
            title,
            updated_at: 0,
        });
    }

    Ok(AgentTurnOutput {
        native_session_id,
        reply_text,
    })
}

/// Extract `(session_id, result_text)` from structured JSON output or fall back to raw text.
#[must_use]
pub fn extract_session_and_reply(stdout: &str) -> (String, String) {
    if let Ok(val) = serde_json::from_str::<Value>(stdout) {
        let session = val
            .get("session_id")
            .or_else(|| val.get("thread_id"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let reply = val
            .get("result")
            .or_else(|| val.get("text"))
            .and_then(Value::as_str)
            .unwrap_or(stdout)
            .to_owned();
        return (session, reply);
    }
    (String::new(), stdout.to_owned())
}

/// Run a generic `ExternalChannelBridge` child process exchanging NDJSON over stdin/stdout.
/// Any private IM adapter (e.g., internal SeaTalk bridge) plugs in here with zero Keychain access.
pub async fn run_external_bridge_once<F, Fut>(
    command: &str,
    args: &[String],
    mut on_event: F,
) -> Result<(), std::io::Error>
where
    F: FnMut(BridgeInboundEvent) -> Fut,
    Fut: std::future::Future<Output = Option<BridgeOutboundMessage>>,
{
    let mut child = Command::new(command)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;

    let Some(mut stdin) = child.stdin.take() else {
        return Ok(());
    };
    let Some(stdout) = child.stdout.take() else {
        return Ok(());
    };

    let mut lines = BufReader::new(stdout).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(event) = serde_json::from_str::<BridgeInboundEvent>(line.trim()) else {
            continue;
        };
        if let Some(reply) = on_event(event).await {
            let encoded = format!(
                "{}\n",
                serde_json::to_string(&reply).unwrap_or_else(|_| "{}".to_owned())
            );
            stdin.write_all(encoded.as_bytes()).await?;
            stdin.flush().await?;
        }
    }
    let _ = child.wait().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_session_id_and_reply_from_claude_json() {
        let raw = r#"{"session_id":"sess-99","result":"All tests pass."}"#;
        let (sid, reply) = extract_session_and_reply(raw);
        assert_eq!(sid, "sess-99");
        assert_eq!(reply, "All tests pass.");
    }
}
