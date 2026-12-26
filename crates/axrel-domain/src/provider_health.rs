//! Pure provider health decision model (three-state cache + passive request observation).

use serde::{Deserialize, Serialize};

pub const MAX_MESSAGE_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderHealthStatus {
    Reachable,
    KeyRejected,
    Unreachable,
    PendingApproval,
}

impl ProviderHealthStatus {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Reachable => "reachable",
            Self::KeyRejected => "key_rejected",
            Self::Unreachable => "unreachable",
            Self::PendingApproval => "pending_approval",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "reachable" => Some(Self::Reachable),
            "key_rejected" => Some(Self::KeyRejected),
            "unreachable" => Some(Self::Unreachable),
            "pending_approval" => Some(Self::PendingApproval),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthSource {
    Check,
    Request,
}

impl HealthSource {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Request => "request",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "check" => Some(Self::Check),
            "request" => Some(Self::Request),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderHealthRecord {
    pub provider: String,
    pub status: ProviderHealthStatus,
    pub checked_at: i64,
    pub since: i64,
    pub source: HealthSource,
    pub latency_ms: Option<i64>,
    pub message: String,
}

impl ProviderHealthRecord {
    #[must_use]
    pub fn from_row(
        provider: String,
        status: String,
        checked_at: i64,
        since: i64,
        source: String,
        latency_ms: Option<i64>,
        message: String,
    ) -> Option<Self> {
        Some(Self {
            provider,
            status: ProviderHealthStatus::parse(&status)?,
            checked_at,
            since,
            source: HealthSource::parse(&source)?,
            latency_ms,
            message,
        })
    }
}

/// Classify an active model-list probe HTTP response.
#[must_use]
pub fn classify_probe_http(status: u16, body_hints_auth_error: bool) -> ProviderHealthStatus {
    if (200..300).contains(&status) {
        ProviderHealthStatus::Reachable
    } else if matches!(status, 401 | 403) || (body_hints_auth_error && matches!(status, 400 | 404))
    {
        ProviderHealthStatus::KeyRejected
    } else {
        ProviderHealthStatus::Unreachable
    }
}

/// Passive observation from a real proxied request; only 2xx/401/403/connect errors update state.
#[must_use]
pub fn classify_request_observation(
    status: Option<u16>,
    connect_error: bool,
) -> Option<ProviderHealthStatus> {
    if connect_error {
        return Some(ProviderHealthStatus::Unreachable);
    }
    match status {
        Some(code) if (200..300).contains(&code) => Some(ProviderHealthStatus::Reachable),
        Some(401 | 403) => Some(ProviderHealthStatus::KeyRejected),
        _ => None,
    }
}

/// Truncate a diagnostic message to 200 chars without splitting UTF-8 boundaries.
#[must_use]
pub fn sanitize_message(message: &str) -> String {
    let trimmed = message.trim();
    if trimmed.chars().count() <= MAX_MESSAGE_CHARS {
        return trimmed.to_owned();
    }
    let mut out: String = trimmed.chars().take(MAX_MESSAGE_CHARS).collect();
    out.push('…');
    out
}

/// Merge a new observation into the previous record, preserving `since` while state is unchanged.
#[must_use]
pub fn merge_health(
    provider: &str,
    previous: Option<&ProviderHealthRecord>,
    status: ProviderHealthStatus,
    checked_at: i64,
    source: HealthSource,
    latency_ms: Option<i64>,
    message: &str,
) -> ProviderHealthRecord {
    let since = match previous {
        Some(prev) if prev.checked_at > checked_at => prev.since,
        Some(prev) if prev.status == status => prev.since,
        _ => checked_at,
    };
    ProviderHealthRecord {
        provider: provider.to_owned(),
        status,
        checked_at,
        since,
        source,
        latency_ms,
        message: sanitize_message(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn probe_and_request_classification_rules() {
        assert_eq!(
            classify_probe_http(200, false),
            ProviderHealthStatus::Reachable
        );
        assert_eq!(
            classify_probe_http(401, false),
            ProviderHealthStatus::KeyRejected
        );
        assert_eq!(
            classify_probe_http(500, false),
            ProviderHealthStatus::Unreachable
        );
        assert_eq!(classify_request_observation(Some(429), false), None);
        assert_eq!(
            classify_request_observation(Some(200), false),
            Some(ProviderHealthStatus::Reachable)
        );
        assert_eq!(
            classify_request_observation(None, true),
            Some(ProviderHealthStatus::Unreachable)
        );
    }

    #[test]
    fn merge_preserves_since_for_same_status_and_resets_on_change() {
        let first = merge_health(
            "p",
            None,
            ProviderHealthStatus::Reachable,
            100,
            HealthSource::Check,
            Some(12),
            "ok",
        );
        assert_eq!(first.since, 100);
        let second = merge_health(
            "p",
            Some(&first),
            ProviderHealthStatus::Reachable,
            150,
            HealthSource::Request,
            Some(5),
            "ok",
        );
        assert_eq!(second.since, 100);
        let third = merge_health(
            "p",
            Some(&second),
            ProviderHealthStatus::Unreachable,
            200,
            HealthSource::Check,
            None,
            &"x".repeat(300),
        );
        assert_eq!(third.since, 200);
        assert_eq!(third.message.chars().count(), MAX_MESSAGE_CHARS + 1);
    }
}
