import { useCallback } from "react";
import {
  AlertTriangle,
  BookOpen,
  ChevronDown,
  ChevronRight,
  Copy,
  ExternalLink,
  FileText,
  Home,
  Library,
  Plus,
  RefreshCw,
  ScrollText,
} from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Panel, StatusPill, type StatusTone } from "@/components/AppUi";
import { copyText, formatRelative, navigate } from "@/lib/hooks";
import type { GlobalMdStatus, KbCollectionSummary, KbLintFinding, KbLintGroup, KnowledgeDocItem } from "@/types";

export function GlobalInstructionsPanel({
  globalData,
  visibleHosts,
  needsSync,
  busy,
  onSync,
  onCreate,
  onOpen,
}: {
  globalData?: GlobalMdStatus | null;
  visibleHosts: NonNullable<GlobalMdStatus["hosts"]>;
  needsSync: boolean;
  busy: string | null;
  onSync: () => Promise<void>;
  onCreate: () => Promise<void>;
  onOpen: () => Promise<void>;
}) {
  return (
    <Panel className="mb-4 p-4">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="flex min-w-0 items-start gap-3">
          <span className="icon-tile size-9">
            <Library className="size-4" />
          </span>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-[12.5px] font-label text-text">{tr("Global instructions · Always loaded")}</span>
              {globalData?.too_long ? (
                <StatusPill
                  tone="warn"
                  label={tr("{count} lines", { count: globalData.line_count })}
                  title={tr("Always-loaded instructions cost tokens every turn")}
                />
              ) : null}
              {globalData && !globalData.exists ? <StatusPill tone="off" label={tr("Not created")} /> : null}
              {globalData?.exists && !globalData.too_long ? (
                <StatusPill tone="ok" label={tr("{count} lines", { count: globalData.line_count })} />
              ) : null}
            </div>
            <div className="mono-wrap mt-1 text-xs text-text-muted">
              {globalData?.exists && globalData.mtime
                ? tr("{path} · edited {time}", {
                    path: globalData.path || "~/.axrel/vault/instructions/global.md",
                    time: formatRelative(globalData.mtime),
                  })
                : globalData?.path || "~/.axrel/vault/instructions/global.md"}
            </div>
            <div className="mt-2 flex flex-wrap gap-1.5">
              {visibleHosts.map((host) => (
                <button
                  key={host.id}
                  type="button"
                  title={host.reason ? `${hostModeTitle(host.mode)} — ${host.reason}` : hostModeTitle(host.mode)}
                  onClick={() => {
                    if (host.status === "malformed" || host.status === "outdated" || host.status === "missing") {
                      navigate(`/agents/${encodeURIComponent(host.id)}`);
                    }
                  }}
                  className="inline-flex items-center gap-1.5 rounded bg-surface-sunken px-1.5 py-0.5 text-2xs text-text-muted hover:bg-surface-hover"
                >
                  {host.display_name}
                  {host.enabled ? (
                    <StatusPill tone={hostTone(host.status)} label={hostStatusLabel(host.status)} />
                  ) : (
                    <StatusPill tone="off" label={tr("Off")} />
                  )}
                </button>
              ))}
              {visibleHosts.length === 0 ? (
                <span className="text-2xs text-text-muted">{tr("No agent hosts detected yet.")}</span>
              ) : null}
            </div>
            {globalData?.warning ? <div className="mt-1 text-xs text-warning">{globalData.warning}</div> : null}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {needsSync ? (
            <Button size="sm" variant="outline" loading={busy === "sync-agents"} onClick={() => void onSync()}>
              <RefreshCw /> {tr("Sync to agents")}
            </Button>
          ) : null}
          {globalData && !globalData.exists ? (
            <Button size="sm" loading={busy === "create-global"} onClick={() => void onCreate()}>
              <Plus /> {tr("Create global.md")}
            </Button>
          ) : (
            <Button size="sm" variant="outline" onClick={() => void onOpen()}>
              <ExternalLink /> {tr("Open in editor")}
            </Button>
          )}
        </div>
      </div>
    </Panel>
  );
}

export function preferredEditor(): string {
  return "preferred";
}

export function useOpenVault() {
  const { toast } = useToast();
  return useCallback(
    async (vaultRel: string, options?: { line?: number | null; reveal?: boolean }) => {
      const res = await api("/v1/os/open-file", {
        method: "POST",
        body: JSON.stringify({
          vault_rel: vaultRel,
          reveal: options?.reveal ?? false,
          line: options?.line ?? null,
          editor: options?.reveal ? "system" : preferredEditor(),
        }),
      });
      if (!res.ok) {
        await copyText(`~/.axrel/vault/${vaultRel}`);
        toast.error(res.error?.message ?? tr("Could not open file"), {
          description: res.error?.next_action ?? tr("Vault-relative path copied instead"),
        });
      }
    },
    [toast],
  );
}

export function hostTone(status: string): StatusTone {
  if (status === "synced") return "ok";
  if (status === "outdated" || status === "missing") return "warn";
  if (status === "malformed") return "error";
  return "off";
}

export function hostStatusLabel(status: string): string {
  if (status === "synced") return tr("Synced");
  if (status === "outdated") return tr("Outdated");
  if (status === "missing") return tr("Missing");
  if (status === "malformed") return tr("Malformed");
  if (status === "unsupported") return tr("Unsupported");
  return status;
}

export function roleLabel(role: string): string {
  if (role === "entry") return tr("Entry");
  if (role === "rules") return tr("Rules");
  if (role === "log") return tr("Log");
  return role;
}

export function hostModeTitle(mode: string): string {
  if (mode === "reference") return tr("Linked by reference — edits apply immediately");
  if (mode === "inline_copy") return tr("Inline copy — re-sync after edits");
  return tr("This host does not support global instructions");
}

export function collectionPill(col: KbCollectionSummary) {
  if (col.config_error) return <StatusPill tone="error" label={tr("README invalid")} />;
  if (col.broken_link_count > 0) {
    return <StatusPill tone="error" label={tr("{count} broken", { count: col.broken_link_count })} />;
  }
  if (col.stale_count > 0) {
    return <StatusPill tone="warn" label={tr("{count} stale", { count: col.stale_count })} />;
  }
  if (col.doc_count === 0) return <StatusPill tone="off" label={tr("Empty")} />;
  return <StatusPill tone="ok" label={tr("Healthy")} />;
}

export function groupChatLabel(col: KbCollectionSummary): string {
  if (col.private_for_group) return tr("🔒 Off");
  if (col.allow_group_chat === true) return tr("On");
  if (col.allow_group_chat === false) return tr("Off");
  return tr("Default");
}

export function verificationPill(doc: KnowledgeDocItem) {
  if (doc.is_source) return null;
  if (doc.malformed) return <StatusPill tone="error" label={tr("Malformed")} />;
  const age = doc.age_days;
  if (doc.verification === "fresh") {
    return (
      <StatusPill
        tone="ok"
        label={age !== null && age !== undefined ? tr("Verified {days}d", { days: age }) : tr("Verified")}
      />
    );
  }
  if (doc.verification === "stale") {
    return (
      <StatusPill
        tone="warn"
        label={age !== null && age !== undefined ? tr("Stale {days}d", { days: age }) : tr("Stale")}
        title={tr("Stale after {days}d", { days: doc.stale_after_days })}
      />
    );
  }
  if (doc.verification === "invalid") return <StatusPill tone="error" label={tr("Invalid date")} />;
  return <StatusPill tone="off" label={tr("Unverified")} />;
}

export function docIcon(doc: KnowledgeDocItem) {
  if (doc.role === "entry") return <Home className="size-3.5 text-text-subtle" />;
  if (doc.role === "rules") return <BookOpen className="size-3.5 text-text-subtle" />;
  if (doc.role === "log") return <ScrollText className="size-3.5 text-text-subtle" />;
  return <FileText className="size-3.5 text-text-subtle" />;
}

export function ProblemGroup({
  group,
  findings,
  defaultOpen,
  open,
  onToggle,
  onOpenDoc,
  onCopyPrompt,
}: {
  group: KbLintGroup;
  findings: KbLintFinding[];
  defaultOpen: boolean;
  open: boolean;
  onToggle: () => void;
  onOpenDoc: (path: string, line?: number | null) => void;
  onCopyPrompt: (prompt: string) => void;
}) {
  const expanded = open;
  return (
    <div className="border-b border-border-subtle last:border-0">
      <div className="flex flex-wrap items-center gap-2 px-3 py-2 text-xs">
        <button
          type="button"
          onClick={onToggle}
          className="flex min-w-0 flex-1 items-center gap-2 text-left"
          aria-expanded={expanded}
        >
          {expanded ? (
            <ChevronDown className="size-3.5 text-text-subtle" />
          ) : (
            <ChevronRight className="size-3.5 text-text-subtle" />
          )}
          <span className="mono-wrap font-mono text-2xs text-text">{group.kind}</span>
          <span className="shrink-0 text-2xs text-text-subtle">{group.count}</span>
          <span className="truncate text-2xs text-text-muted">{group.message || defaultOpen}</span>
        </button>
        <Button size="sm" variant="ghost" onClick={() => onCopyPrompt(group.agent_prompt)}>
          <Copy /> {tr("Copy fix prompt")}
        </Button>
      </div>
      {expanded ? (
        <div className="border-t border-border-subtle bg-surface-sunken/40">
          {findings.slice(0, 100).map((finding, index) => (
            <button
              type="button"
              key={`${finding.path ?? "x"}-${finding.line ?? 0}-${index}`}
              onClick={() => {
                if (finding.path) onOpenDoc(finding.path, finding.line);
              }}
              className="flex w-full items-start gap-2 border-b border-border-subtle px-5 py-1.5 text-left text-2xs last:border-0 hover:bg-surface-hover"
            >
              <AlertTriangle className="mt-0.5 size-3 shrink-0 text-text-subtle" />
              <span className="mono-wrap min-w-0 flex-1 text-text">
                {finding.path ?? finding.collection ?? tr("collection")}
                {finding.line ? `:${finding.line}` : ""}
              </span>
              <span className="min-w-0 flex-[2] text-text-muted">{finding.message}</span>
            </button>
          ))}
          {findings.length > 100 ? (
            <div className="px-5 py-1.5 text-2xs text-text-subtle">
              {tr("+{count} more — use Copy fix prompt for the full list.", { count: findings.length - 100 })}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
