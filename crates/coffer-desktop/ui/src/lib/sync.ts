import { api } from "@/api";
import type { StatusTone } from "@/components/AppUi";
import type { SyncRunResponse, SyncStatusResponse } from "@/types";

export function preferredEditor(): string {
  try {
    return localStorage.getItem("coffer.editor") ?? "system";
  } catch {
    return "system";
  }
}

export async function openVaultRel(
  vaultRel: string,
  options?: { line?: number | null; reveal?: boolean },
) {
  return api("/v1/os/open-file", {
    method: "POST",
    body: JSON.stringify({
      vault_rel: vaultRel,
      reveal: options?.reveal ?? false,
      line: options?.line ?? null,
      editor: options?.reveal ? "system" : preferredEditor(),
    }),
  });
}

export function syncStateTone(state: string): StatusTone {
  if (state === "up_to_date") return "ok";
  if (state === "needs_attention" || state === "behind") return "warn";
  if (state === "paused" || state === "offline") return "off";
  if (state === "remote_error" || state === "error") return "error";
  return "info";
}

export function syncStateLabel(state: string): string {
  switch (state) {
    case "up_to_date":
      return "Up to date";
    case "needs_attention":
      return "Needs attention";
    case "paused":
      return "Paused";
    case "offline":
      return "Offline";
    case "remote_error":
      return "Error";
    case "behind":
      return "Behind";
    case "not_set_up":
      return "Not set up";
    default:
      return state;
  }
}

export function compactRelative(epoch?: number | null): string {
  if (!epoch) return "";
  const seconds = Math.max(0, Math.floor(Date.now() / 1000) - epoch);
  if (seconds < 60) return "now";
  if (seconds < 3600) return `${Math.floor(seconds / 60)}m`;
  if (seconds < 86400) return `${Math.floor(seconds / 3600)}h`;
  return `${Math.floor(seconds / 86400)}d`;
}

export function syncSummary(status: SyncStatusResponse | null): { phrase: string; tone: StatusTone } {
  if (!status || !status.configured || status.state === "not_set_up") {
    return { phrase: "", tone: "off" };
  }
  if (status.state === "paused") return { phrase: "Paused", tone: "off" };
  if (status.state === "remote_error" || status.needs_you.length > 0) {
    return {
      phrase: status.state === "remote_error" ? "Error" : compactRelative(status.last_synced_at),
      tone: status.state === "remote_error" ? "error" : "warn",
    };
  }
  if (status.state === "offline") return { phrase: "Offline", tone: "off" };
  return {
    phrase: status.last_synced_at ? compactRelative(status.last_synced_at) : "Not yet",
    tone: status.state === "behind" ? "warn" : "ok",
  };
}

export async function runSyncNow(dryRun = false) {
  return api<SyncRunResponse>("/v1/sync/run", {
    method: "POST",
    body: JSON.stringify({ dry_run: dryRun, actor: "ui", trigger: "manual" }),
  });
}
