// src/components/agents/overview/summaryLines.ts — the one line under each "What this agent can use" row.
//
// Pure: counts in, sentence out. A count that has not loaded is `undefined`
// and yields `undefined` (the row shows a skeleton), never a zero.
import type { TFunction } from "i18next";

import type { AgentCounts } from "@/lib/agents/counts";

const K = "agents.overviewTab.summary";

export interface SummaryLine {
  /** The tile's big number. */
  count: number;
  line: string;
  /** How many of the agent's own entries wait for a look, when there are any. */
  toReview?: number;
}

interface Context {
  /** The agent has no `coffer` entry yet, so nothing reaches it through the gateway. */
  notConnected?: boolean;
  /** The file direct MCP entries sit in (`.claude.json`, `config.toml`). */
  mcpFile: string;
  /** Where Coffer links skills (`~/.codex/skills`). */
  skillDir: string;
}

/** How many direct entries wait for a look: duplicates of a server Coffer has. */
function duplicated(c: NonNullable<AgentCounts["mcp"]>): number | undefined {
  return c.duplicates > 0 ? c.duplicates : undefined;
}

export function mcpLine(
  t: TFunction,
  c: AgentCounts["mcp"],
  ctx: Context,
): SummaryLine | undefined {
  if (!c) return undefined;
  if (ctx.notConnected) {
    const until = t(`${K}.mcp.untilConnected`, { count: c.coffer });
    const line =
      c.own > 0 ? `${until} · ${t(`${K}.mcp.direct`, { own: c.own, file: ctx.mcpFile })}` : until;
    return { count: c.own, line, toReview: duplicated(c) };
  }
  const line =
    c.own > 0
      ? t(`${K}.mcp.line`, { coffer: c.coffer, own: c.own, file: ctx.mcpFile })
      : t(`${K}.mcp.lineCofferOnly`, { coffer: c.coffer });
  return { count: c.coffer + c.own, line, toReview: duplicated(c) };
}

export function skillsLine(
  t: TFunction,
  c: AgentCounts["skills"],
  ctx: Context,
): SummaryLine | undefined {
  if (!c) return undefined;
  const line =
    c.own > 0
      ? t(`${K}.skills.line`, { coffer: c.coffer, own: c.own })
      : t(`${K}.skills.lineCofferOnly`, { coffer: c.coffer, dir: ctx.skillDir });
  return { count: c.coffer + c.own, line };
}
