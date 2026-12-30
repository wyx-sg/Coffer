//! Cryptographic single-use `PresenceGrant` tokens signed with `K_grant_v2`
//! binding `(approval_id, kind, target_digest, nonce, expires_at)`.

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use thiserror::Error;

use crate::KeySet;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    DestructiveToolCall,
    SecretDestinationBinding,
    PolicyDowngrade,
    AgentProposal,
    ExternalR3,
}

impl ApprovalKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DestructiveToolCall => "destructive_tool_call",
            Self::SecretDestinationBinding => "secret_destination_binding",
            Self::PolicyDowngrade => "policy_downgrade",
            Self::AgentProposal => "agent_proposal",
            Self::ExternalR3 => "external_r3",
        }
    }

    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "destructive_tool_call" => Some(Self::DestructiveToolCall),
            "secret_destination_binding" => Some(Self::SecretDestinationBinding),
            "policy_downgrade" => Some(Self::PolicyDowngrade),
            "agent_proposal" => Some(Self::AgentProposal),
            "external_r3" => Some(Self::ExternalR3),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceGrant {
    pub approval_id: String,
    pub kind: ApprovalKind,
    pub target_digest: String,
    pub nonce: String,
    pub expires_at: u64,
    pub mac_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GrantError {
    #[error("presence grant has expired")]
    Expired,
    #[error("presence grant target digest mismatch (possible TOCTOU swap)")]
    DigestMismatch,
    #[error("presence grant signature invalid")]
    InvalidSignature,
}

/// Sign a single-use `PresenceGrant` with `K_grant_v2`.
pub fn sign_presence_grant(
    keys: &KeySet,
    approval_id: &str,
    kind: ApprovalKind,
    target_digest: &str,
    nonce: &str,
    expires_at: u64,
) -> Result<PresenceGrant, GrantError> {
    let tag = compute_grant_mac(keys, approval_id, kind, target_digest, nonce, expires_at)?;
    Ok(PresenceGrant {
        approval_id: approval_id.to_owned(),
        kind,
        target_digest: target_digest.to_owned(),
        nonce: nonce.to_owned(),
        expires_at,
        mac_hex: encode_hex(&tag),
    })
}

/// Verify a `PresenceGrant` against the expected digest and current Unix timestamp.
pub fn verify_presence_grant(
    keys: &KeySet,
    grant: &PresenceGrant,
    expected_digest: &str,
    now_secs: u64,
) -> Result<(), GrantError> {
    if now_secs > grant.expires_at {
        return Err(GrantError::Expired);
    }
    if grant.target_digest != expected_digest {
        return Err(GrantError::DigestMismatch);
    }
    let expected = compute_grant_mac(
        keys,
        &grant.approval_id,
        grant.kind,
        &grant.target_digest,
        &grant.nonce,
        grant.expires_at,
    )?;
    let expected_hex = encode_hex(&expected);
    if constant_time_eq(grant.mac_hex.as_bytes(), expected_hex.as_bytes()) {
        Ok(())
    } else {
        Err(GrantError::InvalidSignature)
    }
}

fn update_len_prefixed(mac: &mut HmacSha256, bytes: &[u8]) {
    let len = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
    mac.update(&len.to_be_bytes());
    mac.update(bytes);
}

fn compute_grant_mac(
    keys: &KeySet,
    approval_id: &str,
    kind: ApprovalKind,
    target_digest: &str,
    nonce: &str,
    expires_at: u64,
) -> Result<[u8; 32], GrantError> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(keys.grant_key())
        .map_err(|_| GrantError::InvalidSignature)?;
    mac.update(b"axrel-grant-v2-lp\x00");
    update_len_prefixed(&mut mac, approval_id.as_bytes());
    update_len_prefixed(&mut mac, kind.as_str().as_bytes());
    update_len_prefixed(&mut mac, target_digest.as_bytes());
    update_len_prefixed(&mut mac, nonce.as_bytes());
    mac.update(&expires_at.to_be_bytes());
    let bytes = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Ok(out)
}

/// Immutable fields of a pending approval sealed with `K_seal_v2`.
#[derive(Debug, Clone, Copy)]
pub struct PendingApprovalFields<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub tool: &'a str,
    pub env: &'a str,
    pub summary: &'a str,
    pub target_digest: &'a str,
    pub nonce: &'a str,
    pub expires_at: i64,
}

/// Compute a length-prefixed HMAC-SHA256 tag over a pending approval's immutable fields
/// using `K_seal_v2`, defending against same-UID SQLite row forgery or tampering.
pub fn compute_pending_approval_mac(
    keys: &KeySet,
    fields: &PendingApprovalFields<'_>,
) -> Result<String, GrantError> {
    let mut mac = <HmacSha256 as Mac>::new_from_slice(keys.seal_key())
        .map_err(|_| GrantError::InvalidSignature)?;
    mac.update(b"axrel-pending-approval-v1\x00");
    update_len_prefixed(&mut mac, fields.id.as_bytes());
    update_len_prefixed(&mut mac, fields.kind.as_bytes());
    update_len_prefixed(&mut mac, fields.tool.as_bytes());
    update_len_prefixed(&mut mac, fields.env.as_bytes());
    update_len_prefixed(&mut mac, fields.summary.as_bytes());
    update_len_prefixed(&mut mac, fields.target_digest.as_bytes());
    update_len_prefixed(&mut mac, fields.nonce.as_bytes());
    mac.update(&fields.expires_at.to_be_bytes());
    let bytes = mac.finalize().into_bytes();
    Ok(encode_hex(&bytes))
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presence_grant_verifies_and_rejects_expiry_or_digest_swap() {
        let keys = KeySet::derive(b"grant-test-master-key-32-bytes!!").unwrap();
        let grant = sign_presence_grant(
            &keys,
            "apr-1",
            ApprovalKind::DestructiveToolCall,
            "sha256-abc",
            "nonce-1",
            2000,
        )
        .unwrap();

        assert!(verify_presence_grant(&keys, &grant, "sha256-abc", 1500).is_ok());
        assert_eq!(
            verify_presence_grant(&keys, &grant, "sha256-abc", 2001),
            Err(GrantError::Expired)
        );
        assert_eq!(
            verify_presence_grant(&keys, &grant, "sha256-swapped", 1500),
            Err(GrantError::DigestMismatch)
        );
    }
}
