//! Channel pairing hub and runtime id helpers (pure in-memory state machine).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use coffer_domain::channel::pairing::{PairingState, generate_pairing_code, verify_claim};
use rand::RngCore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimOutcome {
    Claimed,
    Failed,
    Expired,
    NoCode,
}

#[derive(Debug, Clone)]
struct PairingRecord {
    code: String,
    expires_at: i64,
    failures: u32,
}

#[derive(Debug, Clone, Default)]
pub struct PairingHub {
    inner: Arc<Mutex<HashMap<String, PairingRecord>>>,
}

impl PairingHub {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Issue a fresh 8-character code for the channel, returning `(code, expires_at)`.
    pub fn issue(&self, channel_uid: &str) -> (String, i64) {
        let mut bytes = [0u8; 8];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let code = generate_pairing_code(&bytes);
        let expires_at = self.issue_at(channel_uid, &code, now_unix());
        (code, expires_at)
    }

    /// Install a specific code at a caller-supplied timestamp (used by tests).
    pub fn issue_at(&self, channel_uid: &str, code: &str, now: i64) -> i64 {
        let expires_at = now.saturating_add(coffer_domain::channel::CLAIM_TTL_SECONDS);
        if let Ok(mut guard) = self.inner.lock() {
            guard.insert(
                channel_uid.to_owned(),
                PairingRecord {
                    code: code.to_owned(),
                    expires_at,
                    failures: 0,
                },
            );
        }
        expires_at
    }

    pub fn claim(&self, channel_uid: &str, candidate: &str) -> ClaimOutcome {
        self.claim_at(channel_uid, candidate, now_unix())
    }

    pub fn claim_at(&self, channel_uid: &str, candidate: &str, now: i64) -> ClaimOutcome {
        let Ok(mut guard) = self.inner.lock() else {
            return ClaimOutcome::NoCode;
        };
        let Some(record) = guard.get(channel_uid).cloned() else {
            return ClaimOutcome::NoCode;
        };
        let (ok, state) = verify_claim(
            &record.code,
            record.expires_at,
            record.failures,
            candidate,
            now,
        );
        match (ok, state) {
            (true, _) => {
                guard.remove(channel_uid);
                ClaimOutcome::Claimed
            }
            (false, PairingState::Destroyed) => {
                guard.remove(channel_uid);
                if now > record.expires_at {
                    ClaimOutcome::Expired
                } else {
                    ClaimOutcome::Failed
                }
            }
            (
                false,
                PairingState::Pending {
                    failures,
                    expires_at,
                },
            ) => {
                if let Some(entry) = guard.get_mut(channel_uid) {
                    entry.failures = failures;
                    entry.expires_at = expires_at;
                }
                ClaimOutcome::Failed
            }
            (false, PairingState::Claimed) => ClaimOutcome::Failed,
        }
    }
}

#[must_use]
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[must_use]
pub fn random_hex(bytes_len: usize) -> String {
    let mut bytes = vec![0u8; bytes_len];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    let mut out = String::with_capacity(bytes_len * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

#[must_use]
pub fn random_id(prefix: &str) -> String {
    format!("{prefix}-{}", random_hex(8))
}

#[must_use]
pub fn random_turn_token() -> String {
    format!("turn-{}", random_hex(16))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_hub_claims_once_and_enforces_expiry() {
        let hub = PairingHub::new();
        assert_eq!(hub.claim_at("ch", "ABCD", 10), ClaimOutcome::NoCode);
        let expires_at = hub.issue_at("ch", "ABCD1234", 100);
        assert_eq!(expires_at, 100 + coffer_domain::channel::CLAIM_TTL_SECONDS);
        assert_eq!(hub.claim_at("ch", "wrong", 101), ClaimOutcome::Failed);
        assert_eq!(hub.claim_at("ch", "abcd1234", 102), ClaimOutcome::Claimed);
        assert_eq!(hub.claim_at("ch", "ABCD1234", 103), ClaimOutcome::NoCode);

        hub.issue_at("ch2", "ABCD1234", 100);
        assert_eq!(
            hub.claim_at("ch2", "ABCD1234", expires_at + 1),
            ClaimOutcome::Expired
        );
    }

    #[test]
    fn ids_have_expected_prefixes_and_lengths() {
        assert!(random_id("ch").starts_with("ch-"));
        assert_eq!(random_turn_token().len(), "turn-".len() + 32);
        assert_eq!(random_hex(4).len(), 8);
    }
}
