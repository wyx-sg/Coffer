import { useCallback, useEffect, useState } from "react";
import {
  Check,
  Copy,
  Fingerprint,
  RefreshCw,
  ShieldCheck,
  Terminal,
  X,
} from "lucide-react";
import { api, resolveApprovalWithPresence } from "../api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { StatusPill } from "@/components/AppUi";
import { AgentBrandIcon, CofferEmblem } from "./BrandIcons";
import { copyText, formatNumber, formatRelative } from "@/lib/hooks";
import { syncStateLabel, syncStateTone } from "@/lib/sync";
import { tr, useTranslation } from "@/i18n";
import type { PendingApproval, RemoteSessionItem, StatusSnapshot, SyncStatusResponse, UsageSummary } from "@/types";
import { useResolvedTheme } from "@/theme";

function shellQuote(value: string): string {
  return `'${value.replace(/'/g, "'\\''")}'`;
}

export function ApprovalInbox({
  approvals,
  onResolved,
  compact = false,
}: {
  approvals: PendingApproval[];
  onResolved: () => void;
  compact?: boolean;
}) {
  const { toast } = useToast();
  useTranslation();
  const [busy, setBusy] = useState<string | null>(null);

  async function resolve(item: PendingApproval, approved: boolean) {
    setBusy(item.id);
    const res = await resolveApprovalWithPresence(item.id, approved);
    setBusy(null);
    if (res.ok) {
      toast.success(approved ? tr("Approved") : tr("Denied"));
      onResolved();
    } else {
      toast.error(res.error?.message ?? tr("Failed to resolve approval"), {
        description: res.error?.next_action,
      });
    }
  }

  if (approvals.length === 0) {
    return (
      <div className="flex items-center gap-2 rounded-xl border border-border-subtle bg-surface-raised px-3 py-2.5 text-[11.5px] text-text-muted">
        <ShieldCheck className="size-4 text-success" />
        {tr("No pending approvals.")}
      </div>
    );
  }
  const limit = compact ? 3 : 6;
  const shown = approvals.slice(0, limit);
  const remaining = approvals.length - shown.length;
  return (
    <div className="flex flex-col gap-2">
      {shown.map((item) => (
        <div
          key={item.id}
          className="panel p-3"
        >
          <div className="flex items-start gap-2.5">
            <span className="mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg bg-warning-soft text-warning">
              <Fingerprint className="size-3.5" />
            </span>
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="mono-wrap text-[12px] font-label text-text">{item.tool}</span>
                {item.env ? <StatusPill tone="pending" label={item.env.toUpperCase()} /> : null}
              </div>
              <div className="mt-1 text-[10px] uppercase tracking-wide text-text-subtle">
                {item.kind} · {item.kind === "external_r3" ? tr("Caller-supplied summary") : tr("Summary")}
              </div>
              <div className="mono-wrap mt-0.5 break-words text-[11.5px] leading-[1.45] text-text-muted">
                {item.summary}
              </div>
              {item.business_key ? (
                <div className="mono-wrap mt-1 break-all text-[10.5px] text-text-subtle">
                  <span className="font-label text-text-muted">{tr("Business key")}: </span>
                  {item.business_key}
                </div>
              ) : null}
              <div className="mt-1 flex items-start gap-1.5">
                <div className="mono-wrap min-w-0 flex-1 break-all text-[10.5px] text-text-subtle">
                  <span className="text-text-muted">{tr("Digest")}: </span>
                  {item.target_digest}
                </div>
                <button
                  type="button"
                  className="shrink-0 rounded p-0.5 text-text-subtle transition-colors hover:bg-surface-hover hover:text-text"
                  title={tr("Copy full digest")}
                  aria-label={tr("Copy full digest")}
                  onClick={() =>
                    void copyText(item.target_digest).then((ok) =>
                      toast.success(ok ? tr("Digest copied") : tr("Copy failed")),
                    )
                  }
                >
                  <Copy className="size-3" />
                </button>
              </div>
            </div>
          </div>
          <div className="mt-2.5 flex justify-end gap-2">
            <Button
              size="sm"
              variant="danger"
              disabled={busy === item.id}
              onClick={() => void resolve(item, false)}
            >
              {tr("Deny")}
            </Button>
            <Button
              size="sm"
              disabled={busy === item.id}
              onClick={() => void resolve(item, true)}
            >
              <Check /> {tr("Approve")}
            </Button>
          </div>
        </div>
      ))}
      {remaining > 0 ? (
        <div className="rounded-lg border border-dashed border-border-subtle px-3 py-1.5 text-center text-[11px] text-text-muted">
          {tr("+{count} more", { count: remaining })}
        </div>
      ) : null}
    </div>
  );
}

export function MenuBarPanel({ onClose }: { onClose?: () => void }) {
  const { toast } = useToast();
  useTranslation();
  const resolvedTheme = useResolvedTheme();
  const [status, setStatus] = useState<StatusSnapshot | null>(null);
  const [usage, setUsage] = useState<UsageSummary | null>(null);
  const [approvals, setApprovals] = useState<PendingApproval[]>([]);
  const [sessions, setSessions] = useState<RemoteSessionItem[]>([]);
  const [syncStatus, setSyncStatus] = useState<SyncStatusResponse | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    setBusy(true);
    try {
      const [s, u, a, sess, sync] = await Promise.all([
        api<StatusSnapshot>("/v1/status"),
        api<UsageSummary>("/v1/usage?window=today"),
        api<{ pending: PendingApproval[] }>("/v1/approvals"),
        api<{ sessions: RemoteSessionItem[] }>("/v1/sessions?limit=3"),
        api<SyncStatusResponse>("/v1/sync/status"),
      ]);
      if (s.ok && s.data) setStatus(s.data);
      if (u.ok && u.data) setUsage(u.data);
      if (a.ok && a.data) setApprovals(a.data.pending ?? []);
      if (sess.ok && sess.data) setSessions((sess.data.sessions ?? []).slice(0, 3));
      if (sync.ok && sync.data) setSyncStatus(sync.data);
    } finally {
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 6000);
    return () => clearInterval(timer);
  }, [refresh]);

  const totalTokens = (usage?.input_tokens ?? 0) + (usage?.output_tokens ?? 0) + (usage?.cache_read_tokens ?? 0);
  const cachePct = Math.min(100, Math.max(0, usage?.cache_hit_ratio_pct ?? 0));

  async function resume(session: RemoteSessionItem) {
    const nativeId = shellQuote(session.native_session_id);
    const cmd =
      session.agent === "claude"
        ? `claude --resume ${nativeId}`
        : session.agent === "codex"
          ? `codex resume ${nativeId}`
          : `gemini --resume ${nativeId}`;
    const ok = await copyText(`cd ${shellQuote(session.cwd)} && ${cmd}`);
    toast.success(ok ? tr("Resume command copied") : tr("Copy failed"));
  }

  return (
    <div
      className="flex h-full w-full flex-col gap-3 overflow-y-auto bg-surface/95 p-3 text-text"
      role="dialog"
      aria-label={tr("Coffer Menu Bar")}
    >
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <CofferEmblem size={22} />
          <div>
            <div className="flex items-center gap-1.5 text-sm font-bold">
              {tr("Coffer Control")}
              <span
                className={`size-2 rounded-full ${status?.daemon_running ? "bg-success" : "bg-danger"}`}
                title={status?.daemon_running ? tr("Daemon healthy") : tr("Daemon offline")}
              />
            </div>
            <div className="font-mono text-2xs text-text-subtle">
              {status?.daemon_running
                ? `v${status.version} · ${status.proxy?.bound_addr ?? tr("proxy")}`
                : tr("Daemon offline")}
            </div>
          </div>
        </div>
        <div className="flex items-center gap-1">
          <Button
            size="icon-sm"
            variant="ghost"
            aria-label={tr("Refresh")}
            aria-busy={busy}
            disabled={busy}
            onClick={() => void refresh()}
          >
            <RefreshCw className={busy ? "animate-spin" : ""} />
          </Button>
          {onClose ? (
            <Button size="icon-sm" variant="ghost" aria-label={tr("Close menu bar")} onClick={onClose}>
              <X />
            </Button>
          ) : null}
        </div>
      </div>

      <div className="panel p-3">
        <div className="flex items-center justify-between text-[11.5px]">
          <span className="text-text-muted">{tr("Today Proxy")}</span>
          <span className="font-mono text-[11px] font-label">
            {tr("{count} tok", { count: formatNumber(totalTokens) })} ·{" "}
            <span className="text-success">{tr("{pct}% cache", { pct: cachePct.toFixed(0) })}</span>
          </span>
        </div>
        <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-surface-sunken">
          <div
            className="h-full rounded-full bg-accent transition-all"
            style={{ width: `${Math.max(cachePct, totalTokens > 0 ? 5 : 0)}%` }}
          />
        </div>
        {syncStatus ? (
          <div className="mt-2.5 flex items-center justify-between border-t border-border-subtle pt-2.5 text-[11.5px]">
            <span className="flex items-center gap-2 text-text-muted">
              {tr("Sync")}
              {syncStatus.needs_you.length > 0 ? (
                <span className="text-warning">
                  {tr("{count} need you", { count: syncStatus.needs_you.length })}
                </span>
              ) : null}
            </span>
            <span className="flex items-center gap-2">
              {syncStatus.last_synced_at ? (
                <span className="text-[10.5px] text-text-subtle">{formatRelative(syncStatus.last_synced_at)}</span>
              ) : null}
              <StatusPill
                tone={syncStatus.configured ? syncStateTone(syncStatus.state) : "off"}
                label={syncStatus.configured ? syncStateLabel(syncStatus.state) : tr("Not set up")}
              />
            </span>
          </div>
        ) : null}
      </div>

      <div>
        <div className="mb-2 flex items-center justify-between">
          <span className="text-[11.5px] font-label text-text-muted">
            {tr("Approval Inbox ({count})", { count: approvals.length })}
          </span>
          {approvals.length > 0 ? <StatusPill tone="pending" label={tr("Touch ID required")} /> : null}
        </div>
        <ApprovalInbox approvals={approvals} onResolved={() => void refresh()} compact />
      </div>

      {sessions.length > 0 ? (
        <div>
          <div className="mb-2 text-[11.5px] font-label text-text-muted">
            {tr("Recent conversations")}
          </div>
          <div className="list-panel">
            {sessions.map((session) => (
              <div
                key={session.id}
                className="list-row flex items-center gap-2 border-b border-border-subtle px-2.5 py-2 last:border-0"
              >
                <AgentBrandIcon agentId={session.agent} theme={resolvedTheme} size={16} />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[12px] font-medium">{session.title || session.native_session_id}</div>
                  <div className="truncate text-[10.5px] text-text-subtle">
                    {session.place?.channel_name ?? session.source}
                  </div>
                </div>
                <Button
                  size="icon-sm"
                  variant="ghost"
                  title={tr("Copy resume command")}
                  aria-label={tr("Copy resume command")}
                  onClick={() => void resume(session)}
                >
                  <Terminal />
                </Button>
              </div>
            ))}
          </div>
          <Button
            variant="ghost"
            size="sm"
            className="mt-2 w-full justify-center text-text-muted"
            onClick={() => {
              const text = sessions
                .map((s) => `${s.id}  ${s.title}  (${s.cwd})`)
                .join("\n");
              void copyText(text).then((ok) => toast.success(ok ? tr("Sessions copied") : tr("Copy failed")));
            }}
          >
            <Copy /> {tr("Copy recent sessions")}
          </Button>
        </div>
      ) : null}
    </div>
  );
}

export const MenuBarPopover = MenuBarPanel;
