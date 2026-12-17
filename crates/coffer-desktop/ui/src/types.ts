export type NavPage =
  | "tools"
  | "providers"
  | "secrets"
  | "skills"
  | "knowledge"
  | "channels"
  | "settings";

export type ThemeMode = "light" | "dark";

export interface StatusSnapshot {
  version: string;
  home_dir: string;
  security_tier: string;
  daemon_running: boolean;
  secret_count: number;
}

export interface ToolSummary {
  name: string;
  group: string;
  active_env: string;
  available_envs: string[];
  risk: "read" | "write" | "destructive";
  description: string;
  input_schema?: Record<string, unknown>;
}

export interface ToolCallResponse {
  ok: boolean;
  name: string;
  env: string;
  risk: "read" | "write" | "destructive";
  request_state: string;
  status_code?: number;
  output?: unknown;
  dry_run_preview?: {
    method: string;
    url: string;
    headers: [string, string][];
    body?: unknown;
  };
}

export type McpTransportConfig =
  | {
      transport: "stdio";
      command: string;
      args: string[];
      env: Record<string, string>;
    }
  | {
      transport: "http";
      url: string;
      headers: Record<string, string>;
    };

export type McpServerConfig = {
  name: string;
  enabled?: boolean;
} & McpTransportConfig;

export type ProviderKind = "anthropic" | "openai" | "gemini";

export interface ProviderEntry {
  name: string;
  kind: ProviderKind;
  base_url: string;
  secret: string;
  enabled?: boolean;
}

export interface SecretDetailItem {
  name: string;
  uri: string;
  cipher: string;
  bound_targets: string[];
}

export interface PendingApproval {
  id: string;
  kind: string;
  tool: string;
  env: string;
  summary: string;
  target_digest: string;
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

export interface AuditLogEntry {
  id: number;
  ts: number;
  actor: string;
  action: string;
  target: string;
  outcome: string;
  detail: string;
}

export interface RemoteSessionItem {
  id: string;
  source: string;
  agent: string;
  native_session_id: string;
  cwd: string;
  title: string;
  updated_at: number;
}

export interface KnowledgeDocItem {
  path: string;
  title: string;
}

export interface AgentStatusItem {
  id: string;
  display_name: string;
  skills_dir: string;
  installed: boolean;
  synced_skills: number;
}

export interface TelegramChannelConfig {
  enabled: boolean;
  bot_token_secret: string;
  allowed_chat_ids: string[];
}

export interface ExternalBridgeConfig {
  name: string;
  enabled: boolean;
  command: string;
  args: string[];
}

export interface ChannelsConfig {
  telegram: TelegramChannelConfig;
  bridge: ExternalBridgeConfig[];
}

export interface VaultGitStatus {
  initialized: boolean;
  remote_url: string;
}

export interface ExperimentItem {
  key: string;
  summary: string;
  default_enabled: boolean;
  requires_restart: boolean;
  enabled: boolean;
  overridden: boolean;
}

export interface ServiceStatus {
  label: string;
  plist_path: string;
  installed: boolean;
  loaded: boolean;
  program_args: string[];
  log_path: string;
}

export interface UpdateCheckResult {
  configured: boolean;
  current_version: string;
  latest_version: string | null;
  available: boolean;
  status: string;
}
