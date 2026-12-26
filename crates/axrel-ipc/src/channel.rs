//! Channel wire contracts shared by daemon, CLI and desktop.

use axrel_domain::channel::ChannelHealthState;
use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn default_agent() -> String {
    "claude".to_owned()
}

fn default_wait_text() -> f64 {
    1.5
}

fn default_wait_forward() -> f64 {
    5.0
}

fn default_idle_hours() -> f64 {
    24.0
}

/// Machine-local channel entry stored in `~/.axrel/local/channels.toml` as
/// `[[channel]]`. Secrets are referenced only via `secret://<name>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelConfig {
    #[serde(default)]
    pub uid: String,
    pub name: String,
    pub channel_type: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_agent")]
    pub default_agent: String,
    #[serde(default = "default_true")]
    pub require_mention: bool,
    #[serde(default)]
    pub others_can_ask: bool,
    #[serde(default = "default_wait_text")]
    pub wait_after_text_seconds: f64,
    #[serde(default = "default_wait_forward")]
    pub wait_after_forward_seconds: f64,
    #[serde(default = "default_idle_hours")]
    pub new_conversation_after_idle_hours: f64,
    #[serde(default)]
    pub directories: Vec<String>,
    #[serde(default)]
    pub direct_reply_style: String,
    #[serde(default)]
    pub group_reply_style: String,
    #[serde(default)]
    pub bot_token_secret: Option<String>,
    #[serde(default)]
    pub api_base_url: Option<String>,
    #[serde(default)]
    pub app_id: Option<String>,
    #[serde(default)]
    pub app_secret_ref: Option<String>,
    #[serde(default)]
    pub sdk_dir: Option<String>,
    #[serde(default)]
    pub bridge_command: Option<String>,
    #[serde(default)]
    pub bridge_args: Vec<String>,
    #[serde(default)]
    pub transcribe_provider: Option<String>,
    #[serde(default)]
    pub transcribe_model: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelsConfigFile {
    #[serde(default)]
    pub channel: Vec<ChannelConfig>,
}

impl ChannelConfig {
    /// Validate config invariants and reject plaintext secret fields.
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("channel name is required".to_owned());
        }
        match self.channel_type.as_str() {
            "telegram" | "seatalk" | "external_bridge" => {}
            other => return Err(format!("unsupported channel_type: {other}")),
        }
        for (field, value) in [
            ("bot_token_secret", self.bot_token_secret.as_deref()),
            ("app_secret_ref", self.app_secret_ref.as_deref()),
        ] {
            if let Some(raw) = value
                && !raw.trim().is_empty()
                && !raw.starts_with("secret://")
            {
                return Err(format!(
                    "{field} must be a secret://<name> reference, never a plaintext secret"
                ));
            }
        }
        if self.channel_type == "telegram"
            && self.bot_token_secret.as_deref().unwrap_or("").is_empty()
        {
            return Err("telegram channel requires bot_token_secret".to_owned());
        }
        if self.channel_type == "seatalk"
            && (self.app_id.as_deref().unwrap_or("").is_empty()
                || self.app_secret_ref.as_deref().unwrap_or("").is_empty())
        {
            return Err("seatalk channel requires app_id and app_secret_ref".to_owned());
        }
        if self.directories.len() > 32 {
            return Err("at most 32 directories are allowed".to_owned());
        }
        for dir in &self.directories {
            if !dir.starts_with('/') || dir.contains("..") {
                return Err(format!(
                    "directory must be an absolute normalized path: {dir}"
                ));
            }
        }
        if !(0.0..=60.0).contains(&self.wait_after_text_seconds)
            || !(0.0..=60.0).contains(&self.wait_after_forward_seconds)
        {
            return Err("burst wait windows must be within 0..=60 seconds".to_owned());
        }
        if !(0.0..=8760.0).contains(&self.new_conversation_after_idle_hours) {
            return Err("idle hours must be within 0..=8760".to_owned());
        }
        if self.direct_reply_style.chars().count() > 6000
            || self.group_reply_style.chars().count() > 6000
        {
            return Err("reply style must be at most 6000 characters".to_owned());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPlaceView {
    pub channel_uid: String,
    pub channel_name: String,
    pub chat_id: String,
    pub chat_kind: String,
    pub thread_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPeerView {
    pub chat_id: String,
    pub sender_id: String,
    pub display_name: String,
    pub paired_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelSummary {
    pub uid: String,
    pub name: String,
    pub channel_type: String,
    pub enabled: bool,
    pub health_state: ChannelHealthState,
    pub health_detail: String,
    pub paired_owners: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelListResponse {
    pub channels: Vec<ChannelSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelStatusResponse {
    pub uid: String,
    pub name: String,
    pub channel_type: String,
    pub enabled: bool,
    pub health_state: ChannelHealthState,
    pub health_detail: String,
    pub diagnostics: Vec<String>,
    pub people: Vec<ChannelPeerView>,
    pub attention: Vec<axrel_domain::channel::ChannelAttentionItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingIssueResponse {
    pub channel_uid: String,
    pub code: String,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingClaimRequest {
    pub text: String,
    pub sender_id: String,
    pub sender_display: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelUnpairRequest {
    pub sender_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelNotifyRequest {
    pub text: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub key: Option<String>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub approval_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelNotifyResponse {
    pub sent: bool,
    pub channel: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelThreadMessage {
    pub message_id: String,
    pub sender: String,
    pub sent_at: Option<i64>,
    pub from_bot: bool,
    pub text: String,
    #[serde(default)]
    pub files: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelReadThreadRequest {
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub chat_id: Option<String>,
    #[serde(default)]
    pub chat_kind: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelReadThreadResponse {
    pub messages: Vec<ChannelThreadMessage>,
    pub has_more: bool,
    pub next_before: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelActionResponse {
    pub ok: bool,
    pub detail: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_plaintext_secret_and_bad_directories() {
        let mut cfg = ChannelConfig {
            uid: "ch-1".to_owned(),
            name: "telegram".to_owned(),
            channel_type: "telegram".to_owned(),
            enabled: true,
            default_agent: "claude".to_owned(),
            require_mention: true,
            others_can_ask: true,
            wait_after_text_seconds: 1.5,
            wait_after_forward_seconds: 5.0,
            new_conversation_after_idle_hours: 24.0,
            directories: vec![],
            direct_reply_style: String::new(),
            group_reply_style: String::new(),
            bot_token_secret: Some("plain-token".to_owned()),
            api_base_url: None,
            app_id: None,
            app_secret_ref: None,
            sdk_dir: None,
            bridge_command: None,
            bridge_args: vec![],
            transcribe_provider: None,
            transcribe_model: None,
        };
        assert!(cfg.validate().is_err());
        cfg.bot_token_secret = Some("secret://tg-token".to_owned());
        assert!(cfg.validate().is_ok());
        cfg.directories = vec!["relative/path".to_owned()];
        assert!(cfg.validate().is_err());
    }
}
