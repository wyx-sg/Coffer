//! Wire DTOs for knowledge collections/docs/lint/search and global instructions.

use coffer_domain::kb_search::KbSearchHit;
use serde::{Deserialize, Serialize};

use crate::skill_kb_types::SkillDriftItem;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbCollectionSummary {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<String>,
    pub uploads: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_days: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow_group_chat: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat_scope: Option<String>,
    pub private_for_group: bool,
    #[serde(default)]
    pub readme_exists: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_error: Option<String>,
    #[serde(default)]
    pub entry_exists: bool,
    #[serde(default)]
    pub rules_exists: bool,
    pub doc_count: usize,
    #[serde(default)]
    pub source_count: usize,
    #[serde(default)]
    pub stale_count: usize,
    #[serde(default)]
    pub unverified_count: usize,
    #[serde(default)]
    pub error_count: usize,
    #[serde(default)]
    pub warning_count: usize,
    #[serde(default)]
    pub broken_link_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbDocItem {
    pub path: String,
    pub collection: String,
    pub folder: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub doc_type: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_at: Option<String>,
    pub verification: String,
    pub stale_after_days: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age_days: Option<i64>,
    pub mtime: i64,
    pub size: i64,
    pub is_source: bool,
    #[serde(default)]
    pub out_links: Vec<String>,
    #[serde(default)]
    pub in_links: Vec<String>,
    #[serde(default)]
    pub errors: usize,
    #[serde(default)]
    pub warnings: usize,
    pub malformed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retrieved_at: Option<String>,
    #[serde(default)]
    pub attachments: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbDocsResponse {
    pub docs: Vec<KbDocItem>,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbDocProperty {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbDocDetailResponse {
    pub path: String,
    pub content: String,
    #[serde(default)]
    pub properties: Vec<KbDocProperty>,
    pub mtime: i64,
    pub etag: String,
    #[serde(default)]
    pub links: coffer_domain::kb_search::KbHitLinks,
    #[serde(default)]
    pub findings: Vec<KbLintFinding>,
    #[serde(default)]
    pub attachments: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct KbNewDocRequest {
    pub collection: String,
    #[serde(default)]
    pub folder: Option<String>,
    pub file_name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default, rename = "type")]
    pub doc_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct KbNewCollectionRequest {
    pub name: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub allow_group_chat: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbDeleteResponse {
    pub ok: bool,
    pub trash_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct KbRestoreRequest {
    pub trash_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbRestoreResponse {
    pub ok: bool,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbCollectionsResponse {
    pub collections: Vec<KbCollectionSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbLintFinding {
    pub severity: String,
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default)]
    pub candidates: Vec<String>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbLintGroup {
    pub kind: String,
    pub severity: String,
    pub count: usize,
    pub message: String,
    pub agent_prompt: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbLintResponse {
    pub collections_checked: usize,
    pub docs_checked: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub findings: Vec<KbLintFinding>,
    #[serde(default)]
    pub groups: Vec<KbLintGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct KbSearchRequest {
    pub query: String,
    #[serde(default)]
    pub collections: Option<Vec<String>>,
    #[serde(default)]
    pub exclude_collections: Option<Vec<String>>,
    #[serde(default)]
    pub limit: Option<usize>,
    #[serde(default)]
    pub include_sources: bool,
    #[serde(default)]
    pub simulate_group_turn: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KbSearchResponse {
    pub query: String,
    pub total_candidates: usize,
    pub hits: Vec<KbSearchHit>,
    /// Backwards-compatible alias for c1 callers that read `docs`.
    #[serde(default)]
    pub docs: Vec<KbSearchHit>,
    #[serde(default)]
    pub excluded_collections: Vec<String>,
    #[serde(default)]
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalMdStatus {
    pub path: String,
    pub exists: bool,
    pub line_count: usize,
    pub too_long: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime: Option<i64>,
    #[serde(default)]
    pub hosts: Vec<GlobalHostDelivery>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalHostDelivery {
    pub id: String,
    pub display_name: String,
    pub installed: bool,
    pub enabled: bool,
    pub mode: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalInitResponse {
    pub ok: bool,
    pub created: bool,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentHostStatus {
    pub id: String,
    pub display_name: String,
    pub installed: bool,
    pub enabled: bool,
    pub root_dir: String,
    pub skills_dir: String,
    pub synced_skills: usize,
    #[serde(default)]
    pub drift_count: usize,
    pub mcp_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_path: Option<String>,
    pub provider_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_file: Option<String>,
    pub global_instructions_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub global_instructions_path: Option<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsStatusResponse {
    pub agents: Vec<AgentHostStatus>,
    pub global_md: GlobalMdStatus,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub skill_drift: Vec<SkillDriftItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, Default)]
pub struct AgentsSyncRequest {
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsSyncResponse {
    pub agents: Vec<AgentHostStatus>,
    pub knowledge_docs: usize,
    pub guide_updated: bool,
    #[serde(default)]
    pub migrated_legacy_links: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    pub global_md: GlobalMdStatus,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, Default)]
pub struct AgentsUnsyncRequest {
    #[serde(default)]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsUnsyncResponse {
    #[serde(default)]
    pub removed_skills: Vec<String>,
    #[serde(default)]
    pub removed_mcp: Vec<String>,
    #[serde(default)]
    pub removed_global_blocks: Vec<String>,
    #[serde(default)]
    pub deprojected_providers: Vec<String>,
    #[serde(default)]
    pub agents: Vec<AgentHostStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AgentToggleRequest {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentToggleResponse {
    pub id: String,
    pub enabled: bool,
}
