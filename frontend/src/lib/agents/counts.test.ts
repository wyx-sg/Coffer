// src/lib/agents/counts.test.ts — the per-kind counts, and who a resource reaches.
import { describe, expect, test } from "vitest";

import type { McpEntryOut } from "@/lib/api/agents-workspace";
import { mcpCounts, reachesAgent, skillCounts } from "./counts";

describe("reachesAgent", () => {
  test("a switched-off resource reaches nobody; an unscoped one every agent; a scoped one its list", () => {
    expect(reachesAgent("a", { enabled: false, scope: null })).toBe(false);
    expect(reachesAgent("a", { enabled: true, scope: null })).toBe(true);
    expect(reachesAgent("a", { enabled: true, scope: { agents: null } })).toBe(true);
    expect(reachesAgent("a", { enabled: true, scope: { agents: ["a"] } })).toBe(true);
    expect(reachesAgent("a", { enabled: true, scope: { agents: ["b"] } })).toBe(false);
  });
});

describe("counts", () => {
  test("an unread list counts nothing rather than zero", () => {
    expect(skillCounts(3, undefined)).toBeUndefined();
    expect(mcpCounts(2, undefined)).toBeUndefined();
  });

  test("skills: delivered by Coffer and the agent's own folders", () => {
    expect(skillCounts(12, [{} as never, {} as never])).toEqual({ coffer: 12, own: 2 });
  });

  test("MCP: the coffer entry is the gateway, not one of the agent's own", () => {
    const entry = (name: string, extra: Partial<McpEntryOut> = {}) =>
      ({ name, is_coffer: false, matches_resource: null, ...extra }) as McpEntryOut;
    expect(
      mcpCounts(5, [
        entry("coffer", { is_coffer: true }),
        entry("github", { matches_resource: "github" }),
        entry("linear"),
      ]),
    ).toEqual({ coffer: 5, own: 2, duplicates: 1 });
  });

});
