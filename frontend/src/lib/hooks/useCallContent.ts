// frontend/src/lib/hooks/useCallContent.ts
//
// The switch that decides whether calls record their content
// (spec mcp-gateway "Switch call content recording per machine").
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { callContentApi } from "@/lib/api/callContent";
import { callContentSettingKey } from "@/lib/api/queryKeys";

export function useCallContentSetting() {
  return useQuery({ queryKey: callContentSettingKey, queryFn: callContentApi.get });
}

export function useSetCallContent() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (enabled: boolean) => callContentApi.set(enabled),
    onSuccess: (data) => qc.setQueryData(callContentSettingKey, data),
  });
}
