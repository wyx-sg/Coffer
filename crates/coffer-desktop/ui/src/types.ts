export type NavPage =
  | "tools"
  | "skills"
  | "knowledge"
  | "secrets"
  | "providers"
  | "channels"
  | "settings";

export interface HttpToolRow {
  group: string;
  activeEnv: "test" | "live";
  risk: "read" | "write" | "destructive";
  toolCount: number;
  enabled: boolean;
}

export interface PendingApproval {
  id: string;
  tool: string;
  env: string;
  summary: string;
}

export interface RemoteSessionRow {
  id: string;
  source: string;
  title: string;
  cwd: string;
}
