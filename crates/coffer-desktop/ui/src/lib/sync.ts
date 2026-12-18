import { api } from "@/api";
import type { StatusTone } from "@/components/AppUi";
import type { SyncNeedsYouItem, SyncRunResponse, SyncStatusResponse } from "@/types";
import { getLanguage, tr } from "@/i18n";
import { localizeDaemonText } from "@/lib/api/errors";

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
      return tr("Up to date");
    case "needs_attention":
      return tr("Needs attention");
    case "paused":
      return tr("Paused");
    case "offline":
      return tr("Offline");
    case "remote_error":
      return tr("Error");
    case "behind":
      return tr("Behind");
    case "not_set_up":
      return tr("Not set up");
    default:
      return state;
  }
}

export function compactRelative(epoch?: number | null): string {
  if (!epoch) return "";
  const seconds = Math.max(0, Math.floor(Date.now() / 1000) - epoch);
  if (seconds < 60) return getLanguage() === "zh" ? "现在" : "now";
  if (seconds < 3600) {
    const count = Math.floor(seconds / 60);
    return getLanguage() === "zh" ? `${count}分` : `${count}m`;
  }
  if (seconds < 86400) {
    const count = Math.floor(seconds / 3600);
    return getLanguage() === "zh" ? `${count}时` : `${count}h`;
  }
  const count = Math.floor(seconds / 86400);
  return getLanguage() === "zh" ? `${count}天` : `${count}d`;
}

export function syncSummary(status: SyncStatusResponse | null): { phrase: string; tone: StatusTone } {
  if (!status || !status.configured || status.state === "not_set_up") {
    return { phrase: "", tone: "off" };
  }
  if (status.state === "paused") return { phrase: tr("Paused"), tone: "off" };
  if (status.state === "remote_error" || status.needs_you.length > 0) {
    return {
      phrase: status.state === "remote_error" ? tr("Error") : compactRelative(status.last_synced_at),
      tone: status.state === "remote_error" ? "error" : "warn",
    };
  }
  if (status.state === "offline") return { phrase: tr("Offline"), tone: "off" };
  return {
    phrase: status.last_synced_at ? compactRelative(status.last_synced_at) : tr("Not yet"),
    tone: status.state === "behind" ? "warn" : "ok",
  };
}

const CONFLICT_DETAIL_SUFFIXES: Array<[string, string]> = [
  [
    "One side deleted this file while the other changed it. The modified version was kept.",
    "一侧删除了该文件，另一侧修改了它；已保留修改后的版本。",
  ],
  [
    "Both sides changed this file; the newer version was kept temporarily.",
    "两侧都修改了该文件；已暂时保留较新的版本。",
  ],
  [
    "The merged file was invalid, so the newer whole-file version was kept temporarily.",
    "合并后的文件无效，因此已暂时保留较新的整文件版本。",
  ],
  [
    "Both sides changed it. The newer version was kept temporarily; the other version is saved in history.",
    "两侧都修改了它；已暂时保留较新的版本，另一版本保存在 Git 历史中。",
  ],
];

function localizeConflictDetail(detail: string): string {
  let path = "";
  let suffix = "";
  if (detail.startsWith("Kept ") && detail.includes("'s version. ")) {
    const marker = "'s version. ";
    const idx = detail.indexOf(marker);
    path = detail.slice("Kept ".length, idx);
    suffix = detail.slice(idx + marker.length);
  } else if (detail.startsWith("Kept ")) {
    suffix = detail.slice("Kept ".length);
  }
  const mapped = CONFLICT_DETAIL_SUFFIXES.find(([en]) => en === suffix)?.[1];
  if (!mapped) return detail;
  if (!path) return mapped;
  const keptBy = path === "this Mac" ? tr("this Mac") : path;
  return tr("Kept {machine}'s version. {detail}", { machine: keptBy, detail: mapped });
}

function localizeRoundText(detail: string): string {
  if (getLanguage() !== "zh") return detail;
  if (detail === "Already up to date") return tr("Already up to date");
  const synced = /^Synced: (\d+) in, (\d+) out(, pushed)?$/.exec(detail);
  if (synced) {
    return tr("Synced: {in} in, {out} out{pushed}", {
      in: synced[1],
      out: synced[2],
      pushed: synced[3] ? tr(", pushed") : "",
    });
  }
  const held = /^Held incoming deletions: (.+)$/.exec(detail);
  if (held) return tr("Held incoming deletions: {areas}", { areas: held[1] });
  const dry = /^Dry run: (\d+) unsynced change\(s\), (\d+) item\(s\) need attention$/.exec(detail);
  if (dry) {
    return tr("Dry run: {changes} unsynced change(s), {items} item(s) need attention", {
      changes: dry[1],
      items: dry[2],
    });
  }
  const joined = /^Joined vault: (\d+) downloaded, (\d+) uploaded$/.exec(detail);
  if (joined) {
    return tr("Joined vault: {downloaded} downloaded, {uploaded} uploaded", {
      downloaded: joined[1],
      uploaded: joined[2],
    });
  }
  return localizeDaemonText(detail);
}

export function localizeSyncDetail(detail: string | undefined | null): string {
  if (!detail) return "";
  return localizeRoundText(detail);
}

export function localizeNeedsYouItem(item: SyncNeedsYouItem): SyncNeedsYouItem {
  if (getLanguage() !== "zh") return item;
  let title = item.title;
  let detail = item.detail;
  if (item.kind === "conflict") {
    const path = item.path ?? item.title.replace(/^Conflict · /, "");
    title = tr("Conflict · {path}", { path });
    detail = localizeConflictDetail(detail);
  } else if (item.kind === "plaintext_hold") {
    const msg = item.title.replace(/^Not synced · /, "");
    const match = /^(.+) holds a plaintext secret \(line (\d+)\)$/.exec(msg);
    const localizedMsg = match
      ? tr("{path} holds a plaintext secret (line {line})", { path: match[1], line: match[2] })
      : localizeDaemonText(msg);
    title = tr("Not synced · {message}", { message: localizedMsg });
    const pattern = /^Detected pattern: (.+)$/.exec(item.detail);
    if (pattern) detail = tr("Detected pattern: {kind}", { kind: pattern[1] });
  } else if (item.kind === "outbound_deletion_hold") {
    const msg = item.title.replace(/^Held · /, "");
    const match = /^This Mac deleted (\d+) file\(s\) in (.+)$/.exec(msg);
    title = match
      ? tr("Held · This Mac deleted {count} file(s) in {area}", { count: match[1], area: match[2] })
      : tr("Held · {message}", { message: localizeDaemonText(msg) });
    if (item.detail === "Other changes synced. Deletions wait for you.") {
      detail = tr("Other changes synced. Deletions wait for you.");
    }
  } else if (item.kind === "inbound_deletion_hold") {
    const msg = item.title.replace(/^Held · /, "");
    const match = /^Incoming sync deletes (\d+) file\(s\) in (.+)$/.exec(msg);
    title = match
      ? tr("Held · Incoming sync deletes {count} file(s) in {area}", { count: match[1], area: match[2] })
      : tr("Held · {message}", { message: localizeDaemonText(msg) });
    if (item.detail === "Incoming deletions pause this round until you decide.") {
      detail = tr("Incoming deletions pause this round until you decide.");
    }
  } else if (item.kind === "key_differs") {
    title = tr("Key differs — secrets stay locked here");
    detail = tr("Secrets from your other Macs can't be read here. Other files keep syncing.");
  } else if (item.kind === "remote_rewritten") {
    title = tr("The remote's history was rewritten");
    detail = item.detail === "Coffer stopped syncing so nothing is lost."
      ? tr("Coffer stopped syncing so nothing is lost.")
      : localizeDaemonText(item.detail);
  } else if (item.kind === "unverified") {
    title = tr("Unverified changes");
    detail = localizeDaemonText(item.detail);
  } else if (item.kind === "last_error") {
    const code = item.title.replace(/^Sync error · /, "");
    title = tr("Sync error · {code}", { code });
    detail = localizeDaemonText(item.detail);
  }
  return { ...item, title, detail };
}

export async function runSyncNow(dryRun = false) {
  return api<SyncRunResponse>("/v1/sync/run", {
    method: "POST",
    body: JSON.stringify({ dry_run: dryRun, actor: "ui", trigger: "manual" }),
  });
}
