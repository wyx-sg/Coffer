//! Wire DTOs for skill governance, knowledge lint/search and agents orchestration.

use coffer_domain::kb_search::KbSearchHit;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRequiresSummary {
    #[serde(default)]
    pub commands: Vec<String>,
    #[serde(default)]
    pub secrets: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillSummary {
    pub name: String,
    pub description: String,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
    #[serde(default)]
    pub requires: SkillRequiresSummary,
    pub valid: bool,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillsListResponse {
    pub skills: Vec<SkillSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SkillImportRequest {
    pub source: String,
    #[serde(default, alias = "ref")]
    pub ref_name: Option<String>,
    #[serde(default)]
    pub subpath: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub yes: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportCandidate {
    pub relative_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportedSkill {
    pub name: String,
    pub path: String,
    pub source_kind: String,
    pub source: String,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillImportResponse {
    pub dry_run: bool,
    #[serde(default)]
    pub staged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage_id: Option<String>,
    pub skills: Vec<ImportedSkill>,
    #[serde(default)]
    pub candidates: Vec<ImportCandidate>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillUnmanagedEntry {
    pub agent: String,
    pub dir_name: String,
    pub path: String,
    pub kind: String,
    pub foreign_link: bool,
    pub valid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillUnmanagedResponse {
    pub skills: Vec<SkillUnmanagedEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct AdoptSkillRequest {
    pub agent: String,
    pub dir_name: String,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub rename: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdoptSkillResponse {
    pub name: String,
    pub vault_path: String,
    pub host_link: String,
    pub backup_path: String,
    pub renamed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementCheck {
    pub key: String,
    pub found: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillCheckItem {
    pub name: String,
    pub valid: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub requires: SkillRequiresSummary,
    #[serde(default)]
    pub commands: Vec<RequirementCheck>,
    #[serde(default)]
    pub secrets: Vec<RequirementCheck>,
    #[serde(default)]
    pub tools: Vec<RequirementCheck>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillCheckResponse {
    pub skills: Vec<SkillCheckItem>,
    #[serde(default)]
    pub missing_commands: Vec<String>,
    #[serde(default)]
    pub missing_secrets: Vec<String>,
    #[serde(default)]
    pub missing_tools: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SkillToggleRequest {
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillToggleResponse {
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillHistoryEntry {
    pub commit: String,
    pub short_commit: String,
    pub date: String,
    pub author: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillHistoryResponse {
    pub name: String,
    pub dirty: bool,
    pub entries: Vec<SkillHistoryEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct SkillRollbackRequest {
    pub rev: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillRollbackResponse {
    pub name: String,
    pub rev: String,
    pub short_rev: String,
    pub changed: bool,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDriftItem {
    pub kind: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repair: Option<String>,
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillDriftResponse {
    pub items: Vec<SkillDriftItem>,
    pub repaired: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbCollectionSummary {
    pub name: String,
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
    pub private_for_group: bool,
    pub doc_count: usize,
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
pub struct KbLintResponse {
    pub collections_checked: usize,
    pub docs_checked: usize,
    pub error_count: usize,
    pub warning_count: usize,
    pub findings: Vec<KbLintFinding>,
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KbSearchResponse {
    pub query: String,
    pub total_candidates: usize,
    pub hits: Vec<KbSearchHit>,
    /// Backwards-compatible alias for c1 callers that read `docs`.
    #[serde(default)]
    pub docs: Vec<KbSearchHit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlobalMdStatus {
    pub path: String,
    pub exists: bool,
    pub line_count: usize,
    pub too_long: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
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
