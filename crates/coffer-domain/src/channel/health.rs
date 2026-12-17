//! Channel health state machine and attention diagnostics.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelHealthState {
    Stopped,
    Starting,
    Connecting,
    Connected,
    SdkMissing,
    SecretPendingApproval,
    SecretRefused,
    Rejected,
    Kicked,
    NetworkError,
}

impl ChannelHealthState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::SdkMissing => "sdk_missing",
            Self::SecretPendingApproval => "secret_pending_approval",
            Self::SecretRefused => "secret_refused",
            Self::Rejected => "rejected",
            Self::Kicked => "kicked",
            Self::NetworkError => "network_error",
        }
    }

    #[must_use]
    pub const fn is_attention(self) -> bool {
        !matches!(
            self,
            Self::Stopped | Self::Starting | Self::Connecting | Self::Connected
        )
    }
}

/// Backoff delay in seconds before reconnecting from a failure state.
#[must_use]
pub fn backoff_seconds(state: ChannelHealthState, attempt: u32) -> u64 {
    match state {
        ChannelHealthState::Kicked => 60,
        ChannelHealthState::Rejected => 30,
        ChannelHealthState::NetworkError | ChannelHealthState::Connecting => {
            let capped = attempt.min(5);
            1u64.checked_shl(capped).unwrap_or(32).min(30)
        }
        _ => 1,
    }
}

/// A connection healthy for at least 30s resets the exponential backoff ladder.
#[must_use]
pub const fn stable_resets_backoff(alive_seconds: u64) -> bool {
    alive_seconds >= 30
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelAttentionItem {
    pub channel_uid: String,
    pub channel_name: String,
    pub state: ChannelHealthState,
    pub detail: String,
    pub hint: String,
}
