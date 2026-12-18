// src/lib/agents/routes.ts — every address under /agents, built in one place.
//
// An agent is one per type and named by it, so its pages are addressed by the
// TYPE (`/agents/claude_code`), never by its uid (spec agent-registry "Offer every agent operation over REST and on the Agents page"). The detail
// page's tab is a path segment (`/agents/<type>/<tab>`, Overview at the bare
// path), and every page reached from a tab is nested under that tab, so its
// back link is the tab's address. REST routes are still keyed by uid; the
// type → uid step is `useAgentRoute` (lib/agents/useAgentRoute.ts).
import type { AgentType } from "@/lib/api/agents";
import { detailTabPath } from "@/lib/detailTabs";

/**
 * The four detail tabs, in the order the page shows them: Overview, Skills,
 * MCP servers and Sessions. The value is the path segment. There is no Model
 * tab: the model is a section of Overview.
 */
export const AGENT_TABS = ["overview", "skills", "mcp-servers", "sessions"] as const;
export type AgentTab = (typeof AGENT_TABS)[number];
export const DEFAULT_AGENT_TAB: AgentTab = "overview";

/** The feature a tab needs; a tab not listed here is always shown. */
const TAB_FEATURE: Partial<Record<AgentTab, string>> = {
  "mcp-servers": "mcp",
  sessions: "sessions",
};

/** Whether the agent's type has what `tab` shows. */
export function agentHasTab(agent: { features: readonly string[] }, tab: AgentTab): boolean {
  const feature = TAB_FEATURE[tab];
  return !feature || agent.features.includes(feature);
}

/** The supported types, in the Agents page's order. */
export const AGENT_TYPES: readonly AgentType[] = [
  "claude_code",
  "codex",
  "antigravity",
  "opencode",
];

export function isAgentType(value: string | undefined): value is AgentType {
  return value !== undefined && (AGENT_TYPES as readonly string[]).includes(value);
}

const enc = encodeURIComponent;

export function agentBasePath(type: string): string {
  return `/agents/${enc(type)}`;
}

/** The canonical address of one tab (`/agents/<type>` for Overview). */
export function agentTabPath(type: string, tab: AgentTab, search = ""): string {
  return detailTabPath(agentBasePath(type), tab, AGENT_TABS, DEFAULT_AGENT_TAB, search);
}
