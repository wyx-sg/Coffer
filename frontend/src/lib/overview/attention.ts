// src/lib/overview/attention.ts — where an attention item's name leads.
//
// Items ignored on a page belong to the page named by `itemPage`, which
// `useIgnoredHere` matches against the current pathname. A detail item opens
// its own detail page; otherwise its kind's list page.
import type { AttentionItem } from "@/lib/hooks/useAttention";

interface Address {
  uid: string;
  title: string;
  agentType: string | undefined;
}

const encode = encodeURIComponent;

const PAGES: Record<string, { list: string; detail?: (a: Address) => string | null }> = {
  agent: {
    list: "/agents",
    detail: (a) => (a.agentType ? `/agents/${encode(a.agentType)}` : null),
  },
  mcp_server: { list: "/mcp-servers", detail: (a) => `/mcp-servers/${encode(a.title)}` },
  skill: { list: "/skills", detail: (a) => `/skills/${encode(a.title)}` },
  channel: { list: "/channels", detail: (a) => `/channels/${encode(a.uid)}` },
  provider: { list: "/model-providers", detail: (a) => `/model-providers/${encode(a.uid)}` },
  knowledge: { list: "/knowledge", detail: (a) => `/knowledge/${encode(a.uid)}` },
  sync: { list: "/sync" },
  secret: { list: "/settings/security" },
  reconcile: { list: "/sync" },
};

function detailPage(item: AttentionItem, agentType: string | undefined): string | null {
  const detail = PAGES[item.kind]?.detail;
  if (!item.uid || !detail) return null;
  return detail({ uid: item.uid, title: item.title, agentType });
}

/** The page an item belongs to. `agentType` is the type of the agent an agent item is about. */
export function itemPage(item: AttentionItem, agentType?: string): string {
  if (item.kind === "secret" && ["secret_missing_here", "secret_approvals_pending"].includes(item.reason_code)) {
    return "/secrets";
  }
  if (item.kind === "skill" && item.reason_code === "orphan_master") {
    return `/skills?orphan=${encode(item.title)}`;
  }
  if (item.kind === "sync" && item.reason_code === "sync_conflicts") return "/sync/conflicts";
  if (item.kind === "sync" && item.reason_code === "sync_join_choices") {
    return "/sync/conflicts?mode=join";
  }
  const page = PAGES[item.kind];
  if (!page) return "/";
  return detailPage(item, agentType) ?? page.list;
}
