import { useCallback, useEffect, useState } from "react";
import { ArrowUpRight, Check, Copy, Fingerprint, RefreshCw, ShieldCheck, Terminal, X } from "lucide-react";
import { api, invokeTauri, isTauriRuntime, resolveApprovalWithPresence } from "../api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { StatusPill } from "@/components/AppUi";
import { AgentBrandIcon } from "./BrandIcons";
import { AxrelMark } from "./brand/AxrelMark";
import { copyText, formatNumber, formatRelative, navigate } from "@/lib/hooks";
import { buildResumeCommand } from "@/lib/resume";
import { syncStateLabel, syncStateTone } from "@/lib/sync";
import { tr, useTranslation } from "@/i18n";
import type {
  AgentHostStatus,
  PendingApproval,
  RemoteSessionItem,
  StatusSnapshot,
  SyncStatusResponse,
  UsageSummary,
} from "@/types";
import { useResolvedTheme } from "@/theme";

function formatDigest(digest: string): string {
  return digest.startsWith("sha256:") ? digest : `sha256:${digest}`;
}

function formatRemainingTtl(expiresAt: number | undefined, nowSecs: number): string | null {
  if (!expiresAt) return null;
  const secs = Math.max(0, Math.floor(expiresAt - nowSecs));
  const mins = Math.floor(secs / 60);
  const rem = secs % 60;
  return `${mins}:${String(rem).padStart(2, "0")}`;
}

function approvalKindLabel(kind: string): string {
  switch (kind) {
    case "destructive_tool_call":
      return tr("Destructive call");
    case "secret_binding":
    case "secret_destination_binding":
      return tr("Secret binding");
    case "policy_downgrade":
      return tr("Policy downgrade");
    case "secret_reveal":
      return tr("Secret reveal");
    case "external_r3":
      return tr("External approval");
    default:
      return kind;
  }
}

function openConsole(route?: string, onClose?: () => void) {
  if (isTauriRuntime()) {
    void invokeTauri("open_main_window", { route: route ?? null }).catch(() => {});
    return;
  }
  navigate(route ?? "/agents");
  onClose?.();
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
  const [copiedDigestId, setCopiedDigestId] = useState<string | null>(null);
  const [expandedAll, setExpandedAll] = useState(false);
  const [nowSecs, setNowSecs] = useState(() => Math.floor(Date.now() / 1000));

  useEffect(() => {
    if (approvals.length === 0) return;
    const id = setInterval(() => setNowSecs(Math.floor(Date.now() / 1000)), 1000);
    return () => clearInterval(id);
  }, [approvals.length]);

  async function resolve(item: PendingApproval, approved: boolean) {
    if (busy !== null) return;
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
        <ShieldCheck className="size-4 shrink-0 text-success" />
        <span>{tr("No pending approvals.")}</span>
      </div>
    );
  }
  const limit = expandedAll ? approvals.length : compact ? 3 : 6;
  const shown = approvals.slice(0, limit);
  const remaining = approvals.length - shown.length;
  return (
    <div className="flex flex-col gap-2.5">
      {shown.map((item) => {
        const isLive = item.env?.toLowerCase() === "live";
        const isSecretBinding = item.kind === "secret_destination_binding" || item.kind === "secret_binding";
        const ttl = formatRemainingTtl(item.expires_at, nowSecs);
        return (
          <div key={item.id} className="approval-card-focus overflow-hidden">
            <div className={`h-0.5 w-full ${isLive ? "bg-danger" : "bg-accent"}`} aria-hidden />
            <div className="flex items-start gap-2.5 px-3 pt-2.5 pb-2.5">
              <span
                className={`mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-lg ${
                  isLive ? "bg-danger-soft text-danger" : "bg-accent-soft text-accent-text"
                }`}
              >
                <Fingerprint className="size-4" />
              </span>
              <div className="min-w-0 flex-1">
                <div className="flex flex-wrap items-center gap-1.5">
                  {isSecretBinding && item.env ? (
                    <span className="mono-wrap text-[12px] font-semibold text-text">
                      secret://{item.env} → {item.tool}
                    </span>
                  ) : (
                    <>
                      <span className="mono-wrap text-[12px] font-semibold text-text">{item.tool}</span>
                      {item.env ? (
                        <StatusPill tone={isLive ? "error" : "pending"} label={item.env.toUpperCase()} />
                      ) : null}
                    </>
                  )}
                </div>
                <div className="mt-1 flex items-center gap-1.5 text-[10px] uppercase tracking-[0.04em] text-text-subtle">
                  <span>{approvalKindLabel(item.kind)}</span>
                  <span aria-hidden>·</span>
                  <span>{item.kind === "external_r3" ? tr("Caller-supplied summary") : tr("Summary")}</span>
                  {ttl ? (
                    <>
                      <span aria-hidden>·</span>
                      <span className="tnum font-mono text-text-muted">{ttl}</span>
                    </>
                  ) : null}
                </div>
              </div>
            </div>

            <div className="border-t border-border-subtle bg-surface-sunken/70 px-3 py-2 text-[11px]">
              <div className="mono-wrap break-words leading-[1.45] text-text">{item.summary}</div>
              {item.business_key ? (
                <div className="mono-wrap mt-1.5 break-all text-[10.5px] text-text-subtle">
                  <span className="font-label text-text-muted">{tr("Business key")}: </span>
                  {item.business_key}
                </div>
              ) : null}
              <div className="mt-1.5 flex items-center gap-1.5 border-t border-border-subtle/80 pt-1.5">
                <div className="mono-wrap tnum min-w-0 flex-1 truncate text-[10.5px] text-text-subtle">
                  <span className="text-text-muted">{tr("Digest")}: </span>
                  {formatDigest(item.target_digest)}
                </div>
                <button
                  type="button"
                  className="shrink-0 rounded p-0.5 text-text-subtle transition-colors hover:bg-surface-hover hover:text-text"
                  title={tr("Copy full digest")}
                  aria-label={tr("Copy full digest")}
                  onClick={() =>
                    void copyText(item.target_digest).then((ok) => {
                      if (ok) {
                        setCopiedDigestId(item.id);
                        setTimeout(() => setCopiedDigestId((cur) => (cur === item.id ? null : cur)), 1600);
                      }
                      toast.success(ok ? tr("Digest copied") : tr("Copy failed"));
                    })
                  }
                >
                  {copiedDigestId === item.id ? <Check className="size-3 text-success" /> : <Copy className="size-3" />}
                </button>
              </div>
            </div>

            <div className="flex items-center justify-end gap-2 border-t border-border-subtle bg-surface-raised px-3 py-2">
              <Button size="sm" variant="outline" disabled={busy !== null} onClick={() => void resolve(item, false)}>
                {tr("Deny")}
              </Button>
              <Button
                size="sm"
                variant={isLive ? "danger-solid" : "default"}
                disabled={busy !== null}
                loading={busy === item.id}
                onClick={() => void resolve(item, true)}
              >
                <Fingerprint className="size-3.5" /> {tr("Approve with Touch ID")}
              </Button>
            </div>
          </div>
        );
      })}
      {remaining > 0 ? (
        <button
          type="button"
          onClick={() => setExpandedAll(true)}
          className="rounded-lg border border-dashed border-border-subtle px-3 py-1.5 text-center text-[11px] text-text-muted transition-colors hover:border-border-strong hover:bg-surface-hover hover:text-text"
        >
          {tr("+{count} more", { count: remaining })}
        </button>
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
  const [activeHosts, setActiveHosts] = useState<number>(0);
  const [copiedSessionId, setCopiedSessionId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const [loaded, setLoaded] = useState(false);

  const refresh = useCallback(async () => {
    setBusy(true);
    try {
      const [s, u, a, sess, sync, agents] = await Promise.all([
        api<StatusSnapshot>("/v1/status"),
        api<UsageSummary>("/v1/usage?window=today"),
        api<{ pending: PendingApproval[] }>("/v1/approvals"),
        api<{ sessions: RemoteSessionItem[] }>("/v1/sessions?limit=3"),
        api<SyncStatusResponse>("/v1/sync/status"),
        api<{ agents: AgentHostStatus[] }>("/v1/agents"),
      ]);
      if (s.ok && s.data) setStatus(s.data);
      else setStatus(null);
      if (u.ok && u.data) setUsage(u.data);
      if (a.ok && a.data) setApprovals(a.data.pending ?? []);
      if (sess.ok && sess.data) setSessions((sess.data.sessions ?? []).slice(0, 3));
      if (sync.ok && sync.data) setSyncStatus(sync.data);
      if (agents.ok && agents.data) {
        const count = (agents.data.agents ?? []).filter((host) => host.installed && host.enabled).length;
        setActiveHosts(count);
      }
    } finally {
      setLoaded(true);
      setBusy(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
    const timer = setInterval(() => {
      if (!document.hidden && document.hasFocus()) void refresh();
    }, 6000);
    const onFocus = () => void refresh();
    const onVis = () => {
      if (!document.hidden) void refresh();
    };
    window.addEventListener("focus", onFocus);
    document.addEventListener("visibilitychange", onVis);
    return () => {
      clearInterval(timer);
      window.removeEventListener("focus", onFocus);
      document.removeEventListener("visibilitychange", onVis);
    };
  }, [refresh]);

  const totalTokens = (usage?.input_tokens ?? 0) + (usage?.output_tokens ?? 0) + (usage?.cache_read_tokens ?? 0);
  const cachePct = Math.min(100, Math.max(0, usage?.cache_hit_ratio_pct ?? 0));
  const healthy = Boolean(status?.daemon_running);
  const proxyDegraded = healthy && status?.proxy?.status === "degraded";

  async function resume(session: RemoteSessionItem) {
    const ok = await copyText(buildResumeCommand(session));
    if (ok) {
      setCopiedSessionId(session.id);
      setTimeout(() => setCopiedSessionId((cur) => (cur === session.id ? null : cur)), 1600);
    }
    toast.success(ok ? tr("Resume command copied") : tr("Copy failed"));
  }

  return (
    <div
      className="flex h-full w-full flex-col bg-surface/95 text-text backdrop-blur-2xl"
      role="dialog"
      aria-label={tr("Axrel Menu Bar")}
    >
      {/* Top header */}
      <div className="flex shrink-0 items-center justify-between gap-2 border-b border-border-subtle px-3.5 py-2.5">
        <div className="flex min-w-0 items-center gap-2">
          <AxrelMark size={20} />
          <span className="text-[14px] font-bold tracking-[-0.02em]">Axrel</span>
          {!loaded ? (
            <span className="inline-flex h-5 items-center gap-1.5 rounded-full bg-neutral-soft px-2 text-[10.5px] font-medium text-text-muted">
              <span className="status-dot bg-neutral" aria-hidden />
              {tr("Loading…")}
            </span>
          ) : proxyDegraded ? (
            <span
              className="inline-flex h-5 items-center gap-1.5 rounded-full bg-warning-soft px-2 text-[10.5px] font-medium text-warning"
              title={status?.proxy?.degraded_reason ?? tr("Proxy degraded")}
            >
              <span className="status-dot bg-warning" aria-hidden />
              {tr("Proxy degraded")}
            </span>
          ) : (
            <span
              className={`inline-flex h-5 items-center gap-1.5 rounded-full px-2 text-[10.5px] font-medium ${
                healthy ? "bg-success-soft text-success" : "bg-danger-soft text-danger"
              }`}
              title={healthy ? tr("Daemon healthy") : tr("Daemon offline")}
            >
              <span className={`status-dot ${healthy ? "status-dot-live bg-success" : "bg-danger"}`} aria-hidden />
              {healthy ? tr("Healthy") : tr("Offline")}
            </span>
          )}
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

      {/* Scrollable body */}
      <div className="scroll-overlay flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-3.5 py-3">
        {/* 3-column compact tabular-nums Today telemetry strip */}
        <div className="panel grid grid-cols-3 divide-x divide-border-subtle py-2.5">
          <div className="px-2.5 text-center">
            <div className="tnum font-mono text-[13px] font-semibold text-text">{formatNumber(totalTokens)}</div>
            <div className="mt-0.5 text-[10.5px] text-text-subtle">{tr("Today tokens")}</div>
          </div>
          <div className="px-2.5 text-center">
            <div className="tnum font-mono text-[13px] font-semibold text-success">{cachePct.toFixed(0)}%</div>
            <div className="mt-0.5 text-[10.5px] text-text-subtle">{tr("Cache hit")}</div>
          </div>
          <div className="px-2.5 text-center">
            <div className="tnum font-mono text-[13px] font-semibold text-text">{activeHosts}</div>
            <div className="mt-0.5 text-[10.5px] text-text-subtle">{tr("Active hosts")}</div>
          </div>
        </div>

        {/* Approval Inbox */}
        <div>
          <div className="mb-2 flex items-center justify-between">
            <span className="text-[11.5px] font-label text-text-muted">
              {tr("Approval Inbox ({count})", { count: approvals.length })}
            </span>
            {approvals.length > 0 ? <StatusPill tone="pending" label={tr("Touch ID required")} /> : null}
          </div>
          <ApprovalInbox approvals={approvals} onResolved={() => void refresh()} compact />
        </div>

        {/* Recent channel conversations */}
        {sessions.length > 0 ? (
          <div>
            <div className="mb-2 flex items-center justify-between">
              <span className="text-[11.5px] font-label text-text-muted">{tr("Recent conversations")}</span>
              <button
                type="button"
                className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10.5px] text-text-subtle transition-colors hover:bg-surface-hover hover:text-text"
                onClick={() => {
                  const text = sessions.map((s) => `${s.id}  ${s.title}  (${s.cwd})`).join("\n");
                  void copyText(text).then((ok) => toast.success(ok ? tr("Sessions copied") : tr("Copy failed")));
                }}
              >
                <Copy className="size-3" /> {tr("Copy")}
              </button>
            </div>
            <div className="list-panel">
              {sessions.map((session) => {
                const copied = copiedSessionId === session.id;
                return (
                  <div
                    key={session.id}
                    className="list-row flex items-center gap-2 border-b border-border-subtle px-2.5 py-2 last:border-0"
                  >
                    <AgentBrandIcon agentId={session.agent} theme={resolvedTheme} size={16} />
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-[12px] font-medium">
                        {session.title || session.native_session_id}
                      </div>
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
                      {copied ? <Check className="text-success" /> : <Terminal />}
                    </Button>
                  </div>
                );
              })}
            </div>
          </div>
        ) : null}
      </div>

      {/* Sticky footer bar: Sync status on left, Open Console ⌘, on right */}
      <div className="flex shrink-0 items-center justify-between gap-2 border-t border-border-subtle bg-surface-footer px-3.5 py-2">
        <button
          type="button"
          onClick={() => openConsole("/sync", onClose)}
          className="flex min-w-0 items-center gap-1.5 rounded-md px-1.5 py-1 text-[11px] text-text-muted transition-colors hover:bg-surface-hover hover:text-text"
          title={syncStatus?.last_synced_at ? formatRelative(syncStatus.last_synced_at) : tr("Sync")}
        >
          <StatusPill
            tone={syncStatus?.configured ? syncStateTone(syncStatus.state) : "off"}
            label={syncStatus?.configured ? syncStateLabel(syncStatus.state) : tr("Not set up")}
          />
          {syncStatus && syncStatus.needs_you.length > 0 ? (
            <span className="truncate text-[10.5px] text-warning">
              {tr("{count} need you", { count: syncStatus.needs_you.length })}
            </span>
          ) : null}
        </button>
        <button
          type="button"
          onClick={() => openConsole(undefined, onClose)}
          className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-border bg-surface-raised px-2.5 py-1 text-[11.5px] font-label text-text shadow-control transition-[background-color,border-color,transform] duration-fast hover:border-border-strong hover:bg-surface-hover active:scale-[0.98]"
        >
          <span>{tr("Open console")}</span>
          <span className="font-mono text-[10px] text-text-subtle">⌘O</span>
          <ArrowUpRight className="size-3 text-text-subtle" />
        </button>
      </div>
    </div>
  );
}

export function MenuBarWindow() {
  const [ready, setReady] = useState(false);
  useEffect(() => {
    document.documentElement.dataset.window = "menubar";
    setReady(true);
    return () => {
      delete document.documentElement.dataset.window;
    };
  }, []);
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && isTauriRuntime()) {
        event.preventDefault();
        void invokeTauri("hide_menubar").catch(() => {});
      } else if ((event.metaKey || event.ctrlKey) && event.key === ",") {
        event.preventDefault();
        openConsole("/settings/general");
      } else if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "o") {
        event.preventDefault();
        openConsole();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  if (!ready) return null;
  return (
    <div className="h-[100vh] w-[100vw] overflow-hidden rounded-2xl border border-border-strong/60 bg-surface/95 text-text shadow-overlay">
      <MenuBarPanel />
    </div>
  );
}

export const MenuBarPopover = MenuBarPanel;
