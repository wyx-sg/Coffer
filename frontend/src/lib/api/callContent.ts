// frontend/src/lib/api/callContent.ts — the switch that decides whether tool calls record their content.
import { getApiClient, unwrap } from "@/lib/api/client";

/** Whether tool calls record their arguments and results on this machine. */
export const callContentApi = {
  get: (): Promise<{ enabled: boolean }> => unwrap(getApiClient().GET("/settings/call-content")),
  set: (enabled: boolean): Promise<{ enabled: boolean }> =>
    unwrap(getApiClient().PUT("/settings/call-content", { body: { enabled } })),
};
