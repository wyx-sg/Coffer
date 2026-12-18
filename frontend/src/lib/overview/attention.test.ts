// src/lib/overview/attention.test.ts — the page each ignored attention item belongs to.
import { describe, expect, test } from "vitest";

import type { AttentionItem } from "@/lib/hooks/useAttention";
import { itemPage } from "./attention";

function item(over: Partial<AttentionItem>): AttentionItem {
  return {
    kind: "mcp_server",
    uid: "u1",
    title: "github",
    reason_code: "mcp_failing",
    reason: "Its last connection test failed.",
    severity: "error",
    since: null,
    action: { verb: "test", method: "POST", path: "/api/v1/x", body: null },
    ...over,
  } as AttentionItem;
}

describe("itemPage", () => {
  test("each kind opens its own page", () => {
    expect(itemPage(item({ kind: "agent", uid: "a1" }), "claude_code")).toBe("/agents/claude_code");
    expect(itemPage(item({ kind: "mcp_server", uid: "m1", title: "github" }))).toBe(
      "/mcp-servers/github",
    );
    expect(itemPage(item({ kind: "channel", uid: "c1" }))).toBe("/channels/c1");
    expect(itemPage(item({ kind: "skill", uid: "s1", title: "code-review" }))).toBe(
      "/skills/code-review",
    );
    expect(itemPage(item({ kind: "provider", uid: "p1" }))).toBe("/model-providers/p1");
    expect(itemPage(item({ kind: "sync", uid: null }))).toBe("/sync");
    expect(itemPage(item({ kind: "reconcile", uid: null }))).toBe("/sync");
    expect(itemPage(item({ kind: "mystery" }))).toBe("/");
  });

  test("a kind without a uid opens its list", () => {
    expect(itemPage(item({ kind: "skill", uid: null }))).toBe("/skills");
  });

  test("a skill-store folder no skill claims opens selected under Not in your library", () => {
    const orphan = item({
      kind: "skill",
      uid: null,
      title: "coffer-communicating-at-work",
      reason_code: "orphan_master",
    });
    expect(itemPage(orphan)).toBe("/skills?orphan=coffer-communicating-at-work");
  });

  test("a stopped sync round opens its own review page", () => {
    const sync = (reason_code: string) => itemPage(item({ kind: "sync", uid: "f1", reason_code }));
    expect(sync("sync_conflicts")).toBe("/sync/conflicts");
    expect(sync("sync_join_choices")).toBe("/sync/conflicts?mode=join");
    expect(sync("sync_plaintext_found")).toBe("/sync");
  });

  test("the two Secrets-page signals lead to /secrets", () => {
    expect(itemPage(item({ kind: "secret", uid: null, reason_code: "secret_missing_here" }))).toBe(
      "/secrets",
    );
    expect(
      itemPage(item({ kind: "secret", uid: null, reason_code: "secret_approvals_pending" })),
    ).toBe("/secrets");
  });
});
