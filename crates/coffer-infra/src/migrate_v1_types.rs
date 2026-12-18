//! Shared types for v1 → v2 migration.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MigrateError {
    #[error("target_overlaps_source: target {0} overlaps source {1}")]
    TargetOverlapsSource(String, String),
    #[error("unsafe_target: refusing unsafe migration target {0}")]
    UnsafeTarget(String),
    #[error("target_not_empty: target directory {0} is not empty")]
    TargetNotEmpty(String),
    #[error("missing_source_key: v1 master.key not found (pass --source-key-file)")]
    MissingSourceKey,
    #[error("invalid_source_key: {0}")]
    InvalidSourceKey(String),
    #[error("decrypt_failed: failed to decrypt v1 secrets: {0}")]
    DecryptFailed(String),
    #[error("invalid_source: {0}")]
    InvalidSource(String),
    #[error("keychain_unavailable: {0}")]
    KeychainUnavailable(String),
    #[error(
        "keychain_key_exists: a Coffer v2 master key already exists in the Keychain; refusing to overwrite it"
    )]
    KeychainKeyExists,
    #[error("migration_failed: {0}")]
    Failed(String),
}

impl MigrateError {
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::TargetOverlapsSource(_, _) => "target_overlaps_source",
            Self::UnsafeTarget(_) => "unsafe_target",
            Self::TargetNotEmpty(_) => "target_not_empty",
            Self::MissingSourceKey => "missing_source_key",
            Self::InvalidSourceKey(_) => "invalid_source_key",
            Self::DecryptFailed(_) => "decrypt_failed",
            Self::InvalidSource(_) => "invalid_source",
            Self::KeychainUnavailable(_) => "keychain_unavailable",
            Self::KeychainKeyExists => "keychain_key_exists",
            Self::Failed(_) => "migration_failed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MigrateOptions {
    pub source: PathBuf,
    pub target: PathBuf,
    pub source_key_file: Option<PathBuf>,
    pub target_key_mode: String,
    pub import_active_threads: bool,
    pub dry_run: bool,
    pub force_empty_target: bool,
    pub target_key_file: Option<PathBuf>,
    pub allow_keychain: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecretMapping {
    pub old_ref: String,
    pub new_ref: String,
    pub label: String,
    pub description: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MigrationCounts {
    pub secrets: usize,
    pub providers: usize,
    pub mcp_servers: usize,
    pub channels: usize,
    pub channel_peers: usize,
    pub skills: usize,
    pub knowledge_docs: usize,
    pub http_tools: usize,
    pub active_threads_imported: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationReport {
    pub dry_run: bool,
    pub source: String,
    pub target: String,
    pub target_key_mode: String,
    pub migrated_at: String,
    pub duration_ms: u64,
    pub secret_mappings: Vec<SecretMapping>,
    pub secrets: Vec<SecretMapping>,
    pub old_to_new: BTreeMap<String, String>,
    pub counts: MigrationCounts,
    pub providers: usize,
    pub mcp_servers: usize,
    pub channels: usize,
    pub channel_peers: usize,
    pub skills: usize,
    pub knowledge_docs: usize,
    pub http_tools: usize,
    pub active_threads_imported: usize,
    pub whitelist: Vec<String>,
    pub skipped: Vec<String>,
    pub checksum: String,
}

#[derive(Debug, Clone, Default)]
pub struct NoteInfo {
    pub label: String,
    pub description: String,
}

#[cfg(test)]
mod tests {
    use super::MigrateError;

    #[test]
    fn keychain_replace_refusal_has_stable_error_code() {
        assert_eq!(
            MigrateError::KeychainKeyExists.code(),
            "keychain_key_exists"
        );
    }
}
