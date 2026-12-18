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
  title: string;
}

export interface KbCollectionSummary {
  name: string;
  rules?: string | null;
  entry?: string | null;
  uploads: string;
  stale_days?: number | null;
  visibility?: string | null;
  allow_group_chat?: boolean | null;
  private_for_group: boolean;
  doc_count: number;
}

export interface KbLintFinding {
  severity: string;
  kind: string;
  collection?: string | null;
  path?: string | null;
  target?: string | null;
  candidates: string[];
  message: string;
}

export interface KbLintResponse {
  collections_checked: number;
  docs_checked: number;
  error_count: number;
  warning_count: number;
  findings: KbLintFinding[];
}

export interface KbSearchHit {
  path?: string;
  title?: string;
  collection?: string;
  score?: number;
  signals?: Record<string, unknown>;
  [key: string]: unknown;
}

export interface KbSearchResponse {
  query: string;
  total_candidates: number;
  hits: KbSearchHit[];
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
