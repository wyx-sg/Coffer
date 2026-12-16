#![forbid(unsafe_code)]

//! Pure domain types and invariants for Coffer.
//! Zero I/O, zero platform cfg, zero wall-clock access.

use std::fmt;

/// Risk classification for a tool operation.
/// Unmarked upstream MCP tools default to `Write` (never auto-retried, no Touch ID fatigue).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RiskLevel {
    Read,
    Write,
    Destructive,
}

impl RiskLevel {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Destructive => "destructive",
        }
    }

    /// Only explicitly read-only calls may retry automatically on `RequestState::NotSent`.
    #[must_use]
    pub const fn allows_auto_retry(self, state: RequestState) -> bool {
        matches!((self, state), (Self::Read, RequestState::NotSent))
    }

    /// Only destructive calls require parameter-bound human approval.
    #[must_use]
    pub const fn requires_human_approval(self) -> bool {
        matches!(self, Self::Destructive)
    }
}

/// Explicit wire-level failure semantics for tool invocations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestState {
    NotSent,
    SentUnknown,
    Completed,
}

impl RequestState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotSent => "not_sent",
            Self::SentUnknown => "sent_unknown",
            Self::Completed => "completed",
        }
    }
}

/// Honest cross-platform security boundary tier reported by `coffer status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecurityTier {
    MacosHardened,
    LinuxSecretService,
    HeadlessPassphrase,
}

impl SecurityTier {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MacosHardened => "macos-hardened",
            Self::LinuxSecretService => "linux-secret-service",
            Self::HeadlessPassphrase => "headless-passphrase",
        }
    }
}

/// Validated `secret://<name>` credential reference.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SecretRef(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretRefError {
    MissingScheme,
    EmptyName,
    InvalidCharacter(char),
}

impl fmt::Display for SecretRefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingScheme => f.write_str("secret reference must start with 'secret://'"),
            Self::EmptyName => f.write_str("secret name must not be empty"),
            Self::InvalidCharacter(ch) => write!(f, "invalid character '{ch}' in secret name"),
        }
    }
}

impl std::error::Error for SecretRefError {}

impl SecretRef {
    pub const SCHEME: &'static str = "secret://";

    pub fn parse(raw: &str) -> Result<Self, SecretRefError> {
        let name = raw
            .strip_prefix(Self::SCHEME)
            .ok_or(SecretRefError::MissingScheme)?;
        if name.is_empty() {
            return Err(SecretRefError::EmptyName);
        }
        for ch in name.chars() {
            if !(ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')) {
                return Err(SecretRefError::InvalidCharacter(ch));
            }
        }
        Ok(Self(name.to_owned()))
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn uri(&self) -> String {
        format!("{}{}", Self::SCHEME, self.0)
    }

    /// Canonical AAD bytes for `CF2\x01` AEAD encryption:
    /// `"CF2\x01" || u32_be(len(ref)) || ref_bytes`.
    #[must_use]
    pub fn aead_aad_v2(&self) -> Vec<u8> {
        let ref_bytes = self.0.as_bytes();
        let len = u32::try_from(ref_bytes.len()).unwrap_or(u32::MAX);
        let mut aad = Vec::with_capacity(8 + ref_bytes.len());
        aad.extend_from_slice(b"CF2\x01");
        aad.extend_from_slice(&len.to_be_bytes());
        aad.extend_from_slice(ref_bytes);
        aad
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_policy_only_allows_read_when_not_sent() {
        assert!(RiskLevel::Read.allows_auto_retry(RequestState::NotSent));
        assert!(!RiskLevel::Read.allows_auto_retry(RequestState::SentUnknown));
        assert!(!RiskLevel::Write.allows_auto_retry(RequestState::NotSent));
        assert!(!RiskLevel::Destructive.allows_auto_retry(RequestState::NotSent));
    }

    #[test]
    fn approval_required_only_for_destructive() {
        assert!(!RiskLevel::Read.requires_human_approval());
        assert!(!RiskLevel::Write.requires_human_approval());
        assert!(RiskLevel::Destructive.requires_human_approval());
    }

    #[test]
    fn secret_ref_parses_and_builds_v2_aad() {
        let parsed = SecretRef::parse("secret://jira-live.token_1").unwrap();
        assert_eq!(parsed.name(), "jira-live.token_1");
        assert_eq!(parsed.uri(), "secret://jira-live.token_1");
        let aad = parsed.aead_aad_v2();
        assert_eq!(&aad[..4], b"CF2\x01");
        assert_eq!(&aad[4..8], &(17u32.to_be_bytes()));
        assert_eq!(&aad[8..], b"jira-live.token_1");
    }

    #[test]
    fn secret_ref_rejects_bad_inputs() {
        assert_eq!(
            SecretRef::parse("jira-token"),
            Err(SecretRefError::MissingScheme)
        );
        assert_eq!(
            SecretRef::parse("secret://"),
            Err(SecretRefError::EmptyName)
        );
        assert_eq!(
            SecretRef::parse("secret://bad/slash"),
            Err(SecretRefError::InvalidCharacter('/'))
        );
    }
}
