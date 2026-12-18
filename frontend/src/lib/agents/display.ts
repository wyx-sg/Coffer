// frontend/src/lib/agents/display.ts — human-readable forms of agent wire values.
// The daemon speaks in registry keys (`claude_code`) and absolute paths; the UI
// shows a product name and a home-relative path. Kept as pure functions so the
// table, the add form and the detail header all render the same label.
import type { AgentType } from "@/lib/api/agents";

const AGENT_TYPE_LABELS: Record<AgentType, string> = {
  claude_code: "Claude Code",
  codex: "Codex",
  antigravity: "Antigravity",
  opencode: "OpenCode",
};

/** Product name for an agent type key; unknown keys fall through unchanged. */
export function agentTypeLabel(type: string): string {
  return AGENT_TYPE_LABELS[type as AgentType] ?? type;
}

/** What a person reads for an agent: its display name, else its type's product name, else its key. */
export function agentDisplayName(agent: {
  type?: string | null;
  name: string;
  display_name?: string;
}): string {
  return agent.display_name || (agent.type ? agentTypeLabel(agent.type) : agent.name);
}

// A leading user-home segment on the three platforms the daemon runs on. The
// API returns absolute paths and does not expose the home directory, so the
// prefix is recognised by shape.
const HOME_PREFIX = /^(?:\/Users\/[^/]+|\/home\/[^/]+|[A-Za-z]:[\\/]Users[\\/][^\\/]+)(?=[\\/]|$)/;

/**
 * Shorten an absolute path for a table cell: `~/.claude` when it sits under a
 * home directory, otherwise the last two segments behind an ellipsis. The full
 * path belongs in a tooltip next to it.
 */
export function abbreviateHomePath(path: string): string {
  if (HOME_PREFIX.test(path)) return path.replace(HOME_PREFIX, "~");
  const parts = path.split(/[\\/]+/).filter(Boolean);
  if (parts.length <= 2) return path;
  return `…/${parts.slice(-2).join("/")}`;
}

/** The program an agent type runs as, as it appears on PATH. */
export function agentProgramName(type: AgentType): string {
  return AGENT_PROGRAMS[type];
}

const AGENT_PROGRAMS: Record<AgentType, string> = {
  claude_code: "claude",
  codex: "codex",
  antigravity: "agy",
  opencode: "opencode",
};

/** How each agent's own terminal interface resumes a session (`{id}` is the
 *  session id); a type without one is absent. Mirrors the daemon's
 *  `AGENT_PROGRAMS` (backend/coffer/application/fs/terminal_command.py). */
const TERMINAL_RESUME: Partial<Record<AgentType, string>> = {
  claude_code: "--resume {id}",
  codex: "resume {id}",
  opencode: "--session {id}",
};

/** Whether Coffer can open the agent type's sessions in a terminal. */
export function opensInTerminal(type: string | null | undefined): type is AgentType {
  return !!type && type in TERMINAL_RESUME;
}

/** `<program> <resume args>` for a session of `type`, the id as given. */
export function terminalResume(type: AgentType, id: string): string {
  const args = TERMINAL_RESUME[type] ?? "";
  return `${agentProgramName(type)} ${args.replace("{id}", id)}`.trim();
}
