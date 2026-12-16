//! Outbound-only Telegram adapter, generic `ExternalChannelBridge` NDJSON protocol,
//! and native terminal session resume command builder.

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ChannelError {
    #[error("telegram transport error: {0}")]
    Transport(String),
    #[error("unsupported agent for terminal resume: {0}")]
    UnsupportedAgent(String),
}

/// Generic inbound event from any external channel bridge plugin (stdin/stdout NDJSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeInboundEvent {
    pub channel: String,
    pub thread_id: String,
    pub sender_id: String,
    pub text: String,
}

/// Generic outbound reply sent to an external channel bridge plugin (stdin/stdout NDJSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeOutboundMessage {
    pub channel: String,
    pub thread_id: String,
    pub text: String,
}

/// Minimal outbound-only Telegram Bot API client (zero inbound ports required).
pub struct TelegramClient {
    token: String,
    client: reqwest::Client,
}

impl TelegramClient {
    pub fn new(token: String) -> Result<Self, ChannelError> {
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        Ok(Self { token, client })
    }

    pub async fn send_message(&self, chat_id: &str, text: &str) -> Result<(), ChannelError> {
        let url = format!("https://api.telegram.org/bot{}/sendMessage", self.token);
        let resp = self
            .client
            .post(&url)
            .json(&serde_json::json!({ "chat_id": chat_id, "text": text }))
            .send()
            .await
            .map_err(|e| ChannelError::Transport(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(ChannelError::Transport(format!(
                "telegram returned HTTP {}",
                resp.status().as_u16()
            )));
        }
        Ok(())
    }
}

/// Build the native terminal command (`program`, `args`) to resume a Coffer-tracked session.
pub fn build_resume_command(
    agent: &str,
    native_session_id: &str,
) -> Result<(&'static str, Vec<String>), ChannelError> {
    match agent {
        "claude" => Ok((
            "claude",
            vec!["--resume".to_owned(), native_session_id.to_owned()],
        )),
        "codex" => Ok((
            "codex",
            vec!["resume".to_owned(), native_session_id.to_owned()],
        )),
        "gemini" => Ok((
            "gemini",
            vec!["--resume".to_owned(), native_session_id.to_owned()],
        )),
        other => Err(ChannelError::UnsupportedAgent(other.to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_native_resume_commands_for_supported_agents() {
        assert_eq!(
            build_resume_command("claude", "sess-1").unwrap(),
            ("claude", vec!["--resume".to_owned(), "sess-1".to_owned()])
        );
        assert_eq!(
            build_resume_command("codex", "thr-2").unwrap(),
            ("codex", vec!["resume".to_owned(), "thr-2".to_owned()])
        );
        assert!(build_resume_command("unknown", "x").is_err());
    }

    #[test]
    fn external_bridge_ndjson_roundtrips() {
        let ev = BridgeInboundEvent {
            channel: "custom-im".to_owned(),
            thread_id: "t-42".to_owned(),
            sender_id: "u-1".to_owned(),
            text: "status?".to_owned(),
        };
        let line = serde_json::to_string(&ev).unwrap();
        let parsed: BridgeInboundEvent = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed, ev);
    }
}
