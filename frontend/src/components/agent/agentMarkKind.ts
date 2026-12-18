// src/components/agent/agentMarkKind.ts — which official mark an agent type key is drawn with.

export type AgentMarkKind =
  | "claude-spark"
  | "openai-blossom"
  | "opencode"
  | "antigravity"
  | "generic";

const KIND: Record<string, AgentMarkKind> = {
  claude_code: "claude-spark",
  codex: "openai-blossom",
  opencode: "opencode",
  antigravity: "antigravity",
};

/** Which mark an agent type key is drawn with. */
export function agentMarkKind(type: string): AgentMarkKind {
  return KIND[type] ?? "generic";
}
