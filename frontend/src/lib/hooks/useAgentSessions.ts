// frontend/src/lib/hooks/useAgentSessions.ts — an agent's channel conversations
// for its Sessions tab (spec agent-registry "List every agent's sessions in one list", "Open an agent's sessions from its Sessions tab"): the cursor-paged
// list and the two writes. A write also refreshes the Conversations list.
import { agentSessionsApi, type AgentSession } from "@/lib/api/agentSessions";
import { agentSessionsKey } from "@/lib/api/queryKeys";
import { FIRST_PAGE, MORE_PAGE, useInfiniteList } from "@/lib/hooks/useInfiniteList";

// Sessions are not on the daemon's change feed: the list re-reads itself while
// the page is visible, so a Running mark keeps up without a reload.
const REFRESH_MS = 30_000;

export function useAgentSessions(uid: string, q: string) {
  return useInfiniteList<AgentSession>({
    queryKey: agentSessionsKey(uid, q),
    fetchPage: async (cursor, signal) => {
      const out = await agentSessionsApi.list(
        uid,
        { q, limit: cursor ? MORE_PAGE : FIRST_PAGE, cursor },
        signal,
      );
      // The per-agent conversation list carries no total count.
      return { items: out.sessions, next: out.next_cursor, total: out.total ?? undefined };
    },
    enabled: !!uid,
    refetchInterval: REFRESH_MS,
    refetchOnFocus: true,
    keepPrevious: false,
  });
}
