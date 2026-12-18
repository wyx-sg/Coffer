// frontend/src/lib/hooks/useMcpInvocations.ts
import { useQuery } from "@tanstack/react-query";
import { mcpServersApi } from "@/lib/api/mcpServers";
import { mcpInvocationsKey } from "@/lib/api/queryKeys";

type InvocationStatusFilter = "ok" | "error" | "timeout" | "denied";

interface UseMcpInvocationsArgs {
  serverUid: string;
  limit?: number;
  status?: InvocationStatusFilter;
  since?: string;
  enabled?: boolean;
}

export function useMcpInvocations({
  serverUid,
  limit = 50,
  status,
  since,
  enabled = true,
}: UseMcpInvocationsArgs) {
  return useQuery({
    queryKey: mcpInvocationsKey(serverUid, { limit, status, since }),
    queryFn: () => mcpServersApi.invocations(serverUid, { limit, status, since }),
    enabled,
    // Invocation history is append-only audit data, not a live console, so a
    // slower poll suffices.
    refetchInterval: 30_000,
    refetchIntervalInBackground: false,
  });
}
