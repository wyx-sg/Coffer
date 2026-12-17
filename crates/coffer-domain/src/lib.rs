#![forbid(unsafe_code)]

//! Pure domain types, crypto framing, CJK BM25 ranking, HTTP tool definitions, and risk policy.
//! Zero I/O, zero platform cfg, zero wall-clock access.

pub mod approval;
pub mod bm25;
pub mod channel;
pub mod crypto;
pub mod http_tool;
pub mod policy;
pub mod sse_usage;
pub mod types;

pub use approval::{
    ApprovalKind, GrantError, PresenceGrant, sign_presence_grant, verify_presence_grant,
};

pub use bm25::{Bm25Document, Bm25Hit, rank_bm25, tokenize_cjk};
pub use crypto::{
    CF2_MAGIC, CryptoError, KeySet, NONCE_LEN, decrypt_secret_v2, encrypt_secret_v2, seal_bytes,
    verify_seal,
};
pub use http_tool::{
    HttpAuthConfig, HttpEnvConfig, HttpMethod, HttpToolDef, HttpToolError, HttpToolGroup,
    render_path_template,
};
pub use policy::{PolicyDecision, PolicyDocument, canonical_call_digest, evaluate_risk};
pub use sse_usage::{ParsedUsage, SseUsageAccumulator};
pub use types::{RequestState, RiskLevel, SecretRef, SecretRefError, SecurityTier};
