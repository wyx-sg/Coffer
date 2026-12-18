export type ThemeMode = "light" | "dark";
export type ProviderKind = "anthropic" | "openai" | "gemini";

export interface AgentError {
  error_code: string;
  message: string;
  next_action?: string;
  request_state?: string;
}

export interface StatusSnapshot {
  version: string;
  home_dir: string;
  security_tier: string;
  daemon_running: boolean;
  secret_count: number;
  proxy?: { status: string; bound_addr?: string; degraded_reason?: string } | null;
  channel_attention?: unknown[];
}

export interface PendingApproval {
  id: string;
  kind: string;
  tool: string;
  env: string;
  summary: string;
  target_digest: string;
  business_key?: string | null;
  created_at?: number;
  expires_at?: number;
}

export interface UsageSummary {
  requests: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  cache_hit_ratio_pct: number;
  avg_latency_ms: number;
}

export type RiskLevel = "read" | "write" | "destructive";

export interface ToolSummary {
  name: string;
  group: string;
  active_env: string;
  available_envs: string[];
  risk: RiskLevel;
  description: string;
  input_schema?: Record<string, unknown>;
}

export interface ToolPolicy {
  overrides: Record<string, RiskLevel>;
  observed_risk: Record<string, RiskLevel>;
  disabled_tools: string[];
  tool_reach: Record<string, string[]>;
}

export type McpServerConfig = {
  name: string;
  enabled?: boolean | null;
} & (
  | { transport: "stdio"; command: string; args: string[]; env: Record<string, string> }
  | { transport: "http"; url: string; headers: Record<string, string> }
);

export interface ProviderEntry {
  name: string;
  kind: "anthropic" | "openai" | "gemini";
  base_url: string;
  secret: string;
  enabled?: boolean | null;
  models?: string[];
  model_windows?: Record<string, number>;
}

export interface ProviderHealth {
  provider: string;
  status: string;
  checked_at?: number;
  since?: number;
  source?: string;
  latency_ms?: number | null;
  message?: string;
}

export interface AgentProviderBinding {
  provider: string;
  model: string;
  tiers?: Record<string, string>;
  replace_builtin_picker?: boolean;
}

export interface AgentHostStatus {
  id: string;
  display_name: string;
  installed: boolean;
  enabled: boolean;
  root_dir: string;
  skills_dir: string;
  synced_skills: number;
  drift_count: number;
  mcp_status: string;
  mcp_path?: string | null;
  provider_status: string;
  provider_file?: string | null;
  global_instructions_status: string;
  global_instructions_path?: string | null;
  warnings: string[];
}

export interface GlobalMdStatus {
  path: string;
  exists: boolean;
  line_count: number;
  too_long: boolean;
  warning?: string | null;
  mtime?: number | null;
  hosts: GlobalHostDelivery[];
}

export interface SkillRequires {
  commands: string[];
  secrets: string[];
  tools: string[];
}

export interface SkillSummary {
  name: string;
  description: string;
  enabled: boolean;
  layer?: string | null;
  phase?: string | null;
  requires: SkillRequires;
  valid: boolean;
  warnings: string[];
}

export interface SkillRequirementCheck {
  key: string;
  found: boolean;
  detail?: string | null;
}

export interface SkillCheckItem {
  name: string;
  valid: boolean;
  description: string;
  requires: SkillRequires;
  commands: SkillRequirementCheck[];
  secrets: SkillRequirementCheck[];
  tools: SkillRequirementCheck[];
  warnings: string[];
}

export interface SkillCheckResponse {
  skills: SkillCheckItem[];
  missing_commands: string[];
  missing_secrets: string[];
  missing_tools: string[];
  warnings: string[];
}

export interface SkillDriftItem {
  kind: string;
  agent: string;
  skill?: string | null;
  path: string;
  detail?: string | null;
}

export interface SkillUnmanagedEntry {
  agent: string;
  dir_name: string;
  path: string;
  kind: string;
  foreign_link: boolean;
  valid: boolean;
  name?: string | null;
  description?: string | null;
  reason?: string | null;
}

export interface SkillHistoryEntry {
  commit: string;
  short_commit: string;
  date: string;
  author: string;
  subject: string;
}

export interface SkillHistoryResponse {
  name: string;
  dirty: boolean;
  entries: SkillHistoryEntry[];
}

export interface RemoteSessionItem {
  id: string;
  source: string;
  agent: string;
  native_session_id: string;
  cwd: string;
  title: string;
  updated_at: number;
  place?: {
    channel_uid: string;
    channel_name: string;
    chat_id: string;
    chat_kind: string;
    thread_id: string;
  } | null;
}

export interface KnowledgeDocItem {
  path: string;
  collection: string;
  folder: string;
  title: string;
  description?: string | null;
  type?: string | null;
  aliases: string[];
  role?: string | null;
  verified_at?: string | null;
  verification: string;
  stale_after_days: number;
  age_days?: number | null;
  mtime: number;
  size: number;
  is_source: boolean;
  out_links: string[];
  in_links: string[];
  errors: number;
  warnings: number;
  malformed: boolean;
  origin?: string | null;
  retrieved_at?: string | null;
  attachments: number;
}

export interface KbDocsResponse {
  docs: KnowledgeDocItem[];
  total: number;
}

export interface KbCollectionSummary {
  name: string;
  title?: string | null;
  description?: string | null;
  rules?: string | null;
  entry?: string | null;
  uploads: string;
  stale_days?: number | null;
  visibility?: string | null;
  allow_group_chat?: boolean | null;
  chat_scope?: string | null;
  private_for_group: boolean;
  readme_exists: boolean;
  config_error?: string | null;
  entry_exists: boolean;
  rules_exists: boolean;
  doc_count: number;
  source_count: number;
  stale_count: number;
  unverified_count: number;
  error_count: number;
  warning_count: number;
  broken_link_count: number;
  updated_at?: number | null;
}

export interface KbLintFinding {
  severity: string;
  kind: string;
  line?: number | null;
  collection?: string | null;
  path?: string | null;
  target?: string | null;
  candidates: string[];
  message: string;
}

export interface KbLintGroup {
  kind: string;
  severity: string;
  count: number;
  message: string;
  agent_prompt: string;
}

export interface KbLintResponse {
  collections_checked: number;
  docs_checked: number;
  error_count: number;
  warning_count: number;
  findings: KbLintFinding[];
  groups: KbLintGroup[];
}

export interface KbSearchHit {
  path: string;
  collection?: string;
  title?: string;
  summary?: string;
  verified_at?: string | null;
  stale?: boolean;
  matched_by?: string[];
  score?: number;
  links?: { out: string[]; in: string[] };
  [key: string]: unknown;
}

export interface KbSearchResponse {
  query: string;
  total_candidates: number;
  hits: KbSearchHit[];
  excluded_collections: string[];
  elapsed_ms: number;
}

export interface GlobalHostDelivery {
  id: string;
  display_name: string;
  installed: boolean;
  enabled: boolean;
  mode: string;
  status: string;
  target_path?: string | null;
  reason?: string | null;
}

export interface SecretSummaryItem {
  name: string;
  uri: string;
  cipher: string;
  bound_targets: string[];
}

export interface SecretBindingView {
  id: string;
  target: string;
  kind: string;
}

export interface SecretDetail {
  name: string;
  uri: string;
  cipher: string;
  label: string;
  description: string;
  created_at?: number | null;
  updated_at?: number | null;
  bindings: SecretBindingView[];
}

export interface SecretUsageItem {
  kind: string;
  id: string;
  name: string;
  route: string;
  detail: string;
}

export interface ChannelConfig {
  uid: string;
  name: string;
  channel_type: string;
  enabled: boolean;
  default_agent: string;
  require_mention: boolean;
  others_can_ask: boolean;
  wait_after_text_seconds: number;
  wait_after_forward_seconds: number;
  new_conversation_after_idle_hours: number;
  directories: string[];
  direct_reply_style: string;
  group_reply_style: string;
  bot_token_secret?: string | null;
  api_base_url?: string | null;
  app_id?: string | null;
  app_secret_ref?: string | null;
  sdk_dir?: string | null;
  bridge_command?: string | null;
  bridge_args: string[];
  transcribe_provider?: string | null;
  transcribe_model?: string | null;
}

export interface ChannelSummary {
  uid: string;
  name: string;
  channel_type: string;
  enabled: boolean;
  health_state: string;
  health_detail: string;
  paired_owners: number;
}

export interface ChannelStatus {
  uid: string;
  name: string;
  channel_type: string;
  enabled: boolean;
  health_state: string;
  health_detail: string;
  diagnostics: string[];
  people: {
    chat_id: string;
    sender_id: string;
    display_name: string;
    paired_at: number;
  }[];
  attention: unknown[];
}

export interface McpPrompt {
  name: string;
  description?: string;
  arguments?: unknown[];
}

export interface McpResource {
  uri: string;
  name?: string;
  description?: string;
  mimeType?: string;
}

export interface VaultGitStatus {
  initialized: boolean;
  remote_url: string;
}

export interface SyncRemoteInfo {
  display_url: string;
  reachable?: boolean | null;
  auth_ok?: boolean | null;
  repo_kind?: string | null;
  branch?: string | null;
  vault_id?: string | null;
  machines?: number | null;
  detail?: string | null;
  error_code?: string | null;
  next_action?: string | null;
}

export interface SyncLastRound {
  id: string;
  status: string;
  started_at: number;
  ended_at: number;
  trigger: string;
  actor: string;
  local_before: string;
  remote_before?: string | null;
  result_commit?: string | null;
  pushed: boolean;
  files_in: number;
  files_out: number;
  conflicts_new: number;
  holds_created: number;
  error_code?: string | null;
  detail: string;
}

export interface SyncNeedsYouItem {
  id: string;
  kind: string;
  severity: string;
  title: string;
  detail: string;
  path?: string | null;
  paths: string[];
  line?: number | null;
  actions: string[];
}

export interface SyncExcludedFile {
  path: string;
  size: number;
}

export interface SyncStatusResponse {
  configured: boolean;
  state: string;
  head?: string | null;
  branch: string;
  remote?: SyncRemoteInfo | null;
  last_round?: SyncLastRound | null;
  last_synced_at?: number | null;
  unsynced_changes: number;
  behind: number;
  needs_you: SyncNeedsYouItem[];
  machines_count: number;
  key_state: string;
  paused: boolean;
  paused_until?: number | null;
  auto_sync: boolean;
  git_ok: boolean;
  git_detail?: string | null;
  not_synced: SyncExcludedFile[];
  conflicts_count: number;
  holds_count: number;
}

export interface SyncRunResponse {
  ok: boolean;
  round: SyncLastRound;
  status: SyncStatusResponse;
}

export interface SyncMachineView {
  machine_id: string;
  name: string;
  platform: string;
  coffer_version: string;
  key_fingerprint: string;
  last_sync_at?: number | null;
  is_self: boolean;
  stale: boolean;
  key_matches: boolean;
}

export interface SyncMachinesResponse {
  self_machine_id: string;
  machines: SyncMachineView[];
}

export interface SyncConflictSide {
  machine: string;
  commit: string;
  blob: string;
  at: number;
  deleted: boolean;
}

export interface SyncConflictView {
  id: string;
  path: string;
  kind: string;
  kept: SyncConflictSide;
  other: SyncConflictSide;
  base_blob?: string | null;
  created_by_round: string;
  created_at: number;
}

export interface SyncConflictListResponse {
  conflicts: SyncConflictView[];
  head?: string | null;
}

export interface SyncConflictDetailResponse {
  conflict: SyncConflictView;
  current_text?: string | null;
  other_text?: string | null;
  base_text?: string | null;
  binary: boolean;
  size_current: number;
  size_other: number;
  resolved: boolean;
}

export interface SyncHoldView {
  id: string;
  kind: string;
  paths: string[];
  message: string;
  detail: string;
  created_at: number;
  line?: number | null;
  blob?: string | null;
  area?: string | null;
  count: number;
}

export interface SyncHoldsResponse {
  holds: SyncHoldView[];
}

export interface SyncHistoryEntry {
  sha: string;
  short_sha: string;
  timestamp: number;
  author: string;
  subject: string;
  machine?: string | null;
  actor?: string | null;
  round?: string | null;
  files_changed: number;
  sample_paths: string[];
  exec_surface: boolean;
  conflict_ids: string[];
}

export interface SyncHistoryResponse {
  entries: SyncHistoryEntry[];
  head?: string | null;
}

export interface SyncHistoryFile {
  path: string;
  status: string;
  binary: boolean;
  exec_flags: string[];
}

export interface SyncHistoryDetailResponse {
  entry: SyncHistoryEntry;
  parent?: string | null;
  files: SyncHistoryFile[];
}

export interface SyncDiffResponse {
  sha: string;
  path: string;
  binary: boolean;
  size_bytes: number;
  diff?: string | null;
  truncated: boolean;
}

export interface SyncRestoreResponse {
  dry_run: boolean;
  sha: string;
  modified: number;
  added: number;
  deleted: number;
  paths: string[];
  round?: SyncLastRound | null;
  status?: SyncStatusResponse | null;
}

export interface SyncRemoteCheckResponse {
  ok: boolean;
  remote: SyncRemoteInfo;
}

export interface SyncSetRemoteResponse {
  ok: boolean;
  round?: SyncLastRound | null;
  status: SyncStatusResponse;
}

export interface SyncJoinPreviewResponse {
  plan_id: string;
  url: string;
  display_url: string;
  branch: string;
  remote_tip: string;
  vault_id: string;
  will_download: number;
  will_upload: number;
  differ: number;
  not_synced: SyncExcludedFile[];
  key_state: string;
  machine_count: number;
  detail?: string | null;
}

export interface SyncJoinResponse {
  ok: boolean;
  backup_path: string;
  downloaded: number;
  uploaded: number;
  differed_kept_local: number;
  status: SyncStatusResponse;
}

export interface DbStatus {
  path: string;
  exists: boolean;
  schema_version: number;
  supported_version: number;
  size_bytes: number;
  wal_present: boolean;
  backups: { path: string; size_bytes: number; created_at: number }[];
}

export interface ServiceStatus {
  label: string;
  installed: boolean;
  loaded: boolean;
  plist_path: string;
  program_args: string[];
  log_path: string;
}
