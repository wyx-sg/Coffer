//! Channel wire/envelope types shared between adapters and the channel engine.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatKind {
    Direct,
    Group,
}

impl ChatKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Group => "group",
        }
    }

    #[must_use]
    pub const fn parse(value: &str) -> Option<Self> {
        match value.as_bytes() {
            b"direct" => Some(Self::Direct),
            b"group" => Some(Self::Group),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaAttachment {
    pub path: String,
    pub filename: String,
    pub mime: String,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundMessage {
    pub channel_uid: String,
    pub chat_id: String,
    pub chat_kind: ChatKind,
    pub sender_id: String,
    pub sender_display: String,
    pub sender_mention_id: String,
    pub sender_mention_email: String,
    pub text: String,
    pub platform_message_id: String,
    pub thread_id: String,
    pub addressed: bool,
    #[serde(default)]
    pub quoted_message_id: String,
    #[serde(default)]
    pub quoted_text: String,
    #[serde(default)]
    pub forwarded_texts: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<MediaAttachment>,
    #[serde(default)]
    pub is_forward: bool,
    #[serde(default)]
    pub is_voice: bool,
    #[serde(default)]
    pub timestamp: i64,
}

impl InboundMessage {
    #[must_use]
    pub fn has_media_only(&self) -> bool {
        !self.attachments.is_empty() && self.text.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundCallback {
    pub channel_uid: String,
    pub chat_id: String,
    pub chat_kind: ChatKind,
    pub sender_id: String,
    pub sender_display: String,
    pub sender_mention_id: String,
    pub data: String,
    pub platform_message_id: String,
    pub thread_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChoiceButton {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub own_row: bool,
}

impl ChoiceButton {
    #[must_use]
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            own_row: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentMessage {
    pub message_id: String,
    #[serde(default)]
    pub message_ids: Vec<String>,
}

impl SentMessage {
    #[must_use]
    pub fn single(message_id: String) -> Self {
        Self {
            message_ids: vec![message_id.clone()],
            message_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LifecycleKind {
    RemovedFromGroup,
    GroupBecameExternal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InboundLifecycle {
    pub channel_uid: String,
    pub chat_id: String,
    pub kind: LifecycleKind,
    pub actor_display: String,
}
