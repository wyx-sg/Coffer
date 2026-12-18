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
      <div className="flex items-center gap-2 rounded-xl border border-border bg-surface-raised px-3 py-2.5 text-xs text-text-muted">
        <ShieldCheck className="size-4 text-success" />
        {tr("No pending approvals.")}
      </div>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      {approvals.slice(0, compact ? 3 : 6).map((item) => (
        <div
          key={item.id}
          className="rounded-xl border border-border bg-surface-raised p-3 shadow-lifted"
        >
          <div className="flex items-start gap-2.5">
            <span className="mt-0.5 flex size-8 shrink-0 items-center justify-center rounded-full bg-warning-soft text-warning">
              <Fingerprint className="size-4" />
            </span>
            <div className="min-w-0 flex-1">
              <div className="flex flex-wrap items-center gap-1.5">
                <span className="mono-wrap text-xs font-bold text-text">{item.tool}</span>
                {item.env ? <StatusPill tone="pending" label={item.env.toUpperCase()} /> : null}
              </div>
              <div className="mono-wrap mt-1 text-xs leading-[1.45] text-text-muted">
                {item.summary}
              </div>
              <div className="mono-wrap mt-1 text-2xs text-text-subtle">
                {item.kind} · {item.target_digest.slice(0, 16)}…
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
  }, []);

  useEffect(() => {
    void refresh();
    const timer = setInterval(() => void refresh(), 6000);
    return () => clearInterval(timer);
  }, [refresh]);

  const totalTokens = (usage?.input_tokens ?? 0) + (usage?.output_tokens ?? 0) + (usage?.cache_read_tokens ?? 0);
  const cachePct = Math.min(100, Math.max(0, usage?.cache_hit_ratio_pct ?? 0));

  async function resume(session: RemoteSessionItem) {
    const cmd =
      session.agent === "claude"
        ? `claude --resume ${session.native_session_id}`
        : session.agent === "codex"
          ? `codex resume ${session.native_session_id}`
          : `gemini --resume ${session.native_session_id}`;
    const ok = await copyText(`cd ${session.cwd} && ${cmd}`);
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
          <Button size="icon-sm" variant="ghost" aria-label={tr("Refresh")} onClick={() => void refresh()}>
            <RefreshCw className={busy ? "animate-spin" : ""} />
          </Button>
          {onClose ? (
            <Button size="icon-sm" variant="ghost" aria-label={tr("Close menu bar")} onClick={onClose}>
              <X />
            </Button>
          ) : null}
        </div>
      </div>

      <div className="rounded-xl border border-border bg-surface-raised p-3">
        <div className="flex items-center justify-between text-xs">
          <span className="text-text-muted">{tr("Today Proxy")}</span>
          <span className="font-mono font-label">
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
      </div>

      {syncStatus ? (
        <div className="flex items-center justify-between rounded-xl border border-border bg-surface-raised px-3 py-2 text-xs">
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
              <span className="text-2xs text-text-subtle">{formatRelative(syncStatus.last_synced_at)}</span>
            ) : null}
            <StatusPill
              tone={syncStatus.configured ? syncStateTone(syncStatus.state) : "off"}
              label={syncStatus.configured ? syncStateLabel(syncStatus.state) : tr("Not set up")}
            />
          </span>
        </div>
      ) : null}

      <div>
        <div className="mb-2 flex items-center justify-between">
          <span className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
            {tr("Approval Inbox ({count})", { count: approvals.length })}
          </span>
          {approvals.length > 0 ? <StatusPill tone="pending" label={tr("Touch ID required")} /> : null}
        </div>
        <ApprovalInbox approvals={approvals} onResolved={() => void refresh()} compact />
      </div>

      {sessions.length > 0 ? (
        <div>
          <div className="mb-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
            {tr("Recent conversations")}
          </div>
          <div className="flex flex-col gap-1.5">
            {sessions.map((session) => (
              <div
                key={session.id}
                className="flex items-center gap-2 rounded-lg border border-border-subtle bg-surface-raised px-2.5 py-2"
              >
                <AgentBrandIcon agentId={session.agent} theme={resolvedTheme} size={16} />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-xs font-medium">{session.title || session.native_session_id}</div>
                  <div className="truncate text-2xs text-text-subtle">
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
