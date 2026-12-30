#![forbid(unsafe_code)]

//! Pure domain types, crypto framing, CJK BM25 ranking, HTTP tool definitions, and risk policy.
//! Zero I/O, zero platform cfg, zero wall-clock access.

pub mod approval;
pub mod bm25;
mod bm25_synonyms;
pub mod bm25_tool;
pub mod channel;
pub mod crypto;
pub mod experiments;
pub mod global_block;
pub mod http_render;
mod http_render_json;
pub mod http_tool;
pub mod kb_frontmatter;
pub mod kb_links;
pub mod kb_markdown;
pub mod kb_search;
pub mod kb_search_index;
pub mod kb_verify;
pub mod key_backup;
pub mod mini_yaml;
pub mod mini_yaml_flow;
pub mod mini_yaml_value;
pub mod policy;
pub mod provider_health;
pub mod provider_projection;
mod schema_util;
pub mod schema_validate;
mod schema_validate_kinds;
mod schema_validate_logic;
pub mod secret_masking;
pub mod skill_frontmatter;
pub mod skill_git_url;
pub mod sse_usage;
pub mod trace;
pub mod types;

pub use approval::{
    ApprovalKind, GrantError, PendingApprovalFields, PresenceGrant, compute_pending_approval_mac,
    sign_presence_grant, verify_presence_grant,
};

pub use bm25::{Bm25Document, Bm25Hit, TokenizerMode, rank_bm25, tokenize_cjk, tokenize_with_mode};
pub use bm25_tool::{
    Bm25ToolDoc, PreparedToolDoc, PreparedToolIndex, extract_schema_text, prepare_tool_index,
    rank_bm25_tools, rank_prepared_tools,
};
pub use crypto::{
    CF2_MAGIC, CryptoError, KeySet, NONCE_LEN, decrypt_secret_v2, encrypt_secret_v2, seal_bytes,
    verify_seal,
};
pub use http_render::{
    render_body_template, render_header_template, render_http_request_target, render_path_template,
    template_holes,
};
pub use http_tool::{
    HttpAuthConfig, HttpEnvConfig, HttpGroupMeta, HttpMethod, HttpToolDef, HttpToolError,
    HttpToolGroup,
};
pub use key_backup::{
    Argon2Params, BackupEnvelope, BackupError, BackupPreview, create_backup, decrypt_backup,
    master_key_fingerprint, preview_backup,
};
pub use policy::{
    PolicyDecision, PolicyDocument, canonical_call_digest, evaluate_risk, observe_upstream_risk,
    stricter_risk,
};
pub use provider_health::{
    HealthSource, ProviderHealthRecord, ProviderHealthStatus, classify_probe_http,
    classify_request_observation, merge_health, sanitize_message,
};
pub use schema_validate::validate_tool_arguments;
pub use secret_masking::{MIN_MASKED_LENGTH, StreamMasker};
pub use sse_usage::{ParsedUsage, SseUsageAccumulator};
pub use types::{RequestState, RiskLevel, SecretRef, SecretRefError, SecurityTier};
pub mod sync_breaker;
pub mod sync_conflict;
pub mod sync_layout;
pub mod sync_plaintext;
pub mod sync_toml_merge;
