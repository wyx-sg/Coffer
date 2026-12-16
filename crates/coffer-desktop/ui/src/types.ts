export type NavPage =
  | "tools"
  | "skills"
  | "knowledge"
  | "secrets"
  | "providers"
  | "channels"
  | "settings";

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
