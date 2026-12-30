import { lazy, Suspense, useCallback, useEffect, useState, type ReactNode } from "react";
import {
  BookOpen,
  Bot,
  ChevronRight,
  Command,
  KeyRound,
  LayoutGrid,
  MessageSquare,
  RefreshCw,
  Search,
  Settings,
  Sparkles,
  Wrench,
} from "lucide-react";
import { api, listenAppEvent } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { TooltipProvider } from "@/components/ui/tooltip";
import { ApprovalInbox } from "@/components/MenuBarPopover";
import type { PaletteAction, PaletteObject } from "@/components/CommandPalette";
import { AxrelMark } from "@/components/brand/AxrelMark";
import { copyText, navigate, useHashLocation } from "@/lib/hooks";
import { useResolvedTheme, useSetThemePreference } from "@/theme";
import { syncSummary } from "@/lib/sync";
import { tr, useTranslation } from "@/i18n";
import type { PendingApproval, StatusSnapshot, SyncStatusResponse } from "@/types";

const CommandPalette = lazy(() => import("@/components/CommandPalette").then((m) => ({ default: m.CommandPalette })));
const AgentsPage = lazy(() => import("@/pages/AgentsPage").then((m) => ({ default: m.AgentsPage })));
const ToolsPage = lazy(() => import("@/pages/ToolsPage").then((m) => ({ default: m.ToolsPage })));
const SkillsPage = lazy(() => import("@/pages/SkillsPage").then((m) => ({ default: m.SkillsPage })));
const KnowledgePage = lazy(() => import("@/pages/KnowledgePage").then((m) => ({ default: m.KnowledgePage })));
const SecretsPage = lazy(() => import("@/pages/SecretsPage").then((m) => ({ default: m.SecretsPage })));
const ProvidersPage = lazy(() => import("@/pages/ProvidersPage").then((m) => ({ default: m.ProvidersPage })));
const ChannelsPage = lazy(() => import("@/pages/ChannelsPage").then((m) => ({ default: m.ChannelsPage })));
const SyncPage = lazy(() => import("@/pages/SyncPage").then((m) => ({ default: m.SyncPage })));
const SyncConflictPage = lazy(() => import("@/pages/SyncConflictPage").then((m) => ({ default: m.SyncConflictPage })));
const SyncHistoryPage = lazy(() => import("@/pages/SyncHistoryPage").then((m) => ({ default: m.SyncHistoryPage })));
const SyncHistoryDetailPage = lazy(() =>
  import("@/pages/SyncHistoryPage").then((m) => ({ default: m.SyncHistoryDetailPage })),
);
const SyncSetupPage = lazy(() => import("@/pages/SyncSetupPage").then((m) => ({ default: m.SyncSetupPage })));
const SettingsPage = lazy(() => import("@/pages/SettingsPage").then((m) => ({ default: m.SettingsPage })));

interface NavItem {
  to: string;
  label: string;
  icon: import("lucide-react").LucideIcon;
  key: string;
}

const NAV: NavItem[] = [
  { to: "/agents", label: "Agents", icon: Bot, key: "agents" },
  { to: "/tools", label: "Tools", icon: Wrench, key: "tools" },
  { to: "/skills", label: "Skills", icon: Sparkles, key: "skills" },
  { to: "/knowledge", label: "Knowledge", icon: BookOpen, key: "knowledge" },
  { to: "/secrets", label: "Secrets", icon: KeyRound, key: "secrets" },
  { to: "/providers", label: "Providers", icon: LayoutGrid, key: "providers" },
  { to: "/channels", label: "Channels", icon: MessageSquare, key: "channels" },
  { to: "/sync", label: "Sync", icon: RefreshCw, key: "sync" },
];

function decodePart(part: string): string {
  try {
    return decodeURIComponent(part);
  } catch {
    return part;
  }
}

function renderRoute(pathname: string): ReactNode {
  const parts = pathname.split("/").filter(Boolean).map(decodePart);
  const [root, a, b] = parts;
  if (!root || root === "agents") return <AgentsPage agentId={a} />;
  if (root === "tools") {
    if (a === "mcp" && b) return <ToolsPage mcpName={b} />;
    if (a === "http" && b) return <ToolsPage httpGroup={b} />;
    return <ToolsPage />;
  }
  if (root === "skills") return <SkillsPage skillName={a} />;
  if (root === "knowledge") return <KnowledgePage collection={a === "c" ? b : undefined} />;
  if (root === "secrets") return <SecretsPage secretName={a} />;
  if (root === "providers") return <ProvidersPage providerName={a} />;
  if (root === "channels") return <ChannelsPage channelUid={a} />;
  if (root === "sync") {
    if (a === "conflicts" && b) return <SyncConflictPage id={b} />;
    if (a === "history") return b ? <SyncHistoryDetailPage sha={b} /> : <SyncHistoryPage />;
    if (a === "setup") return <SyncSetupPage />;
    return <SyncPage />;
  }
  if (root === "settings") return <SettingsPage section={a} />;
  return (
    <div className="flex min-h-[60vh] flex-col items-center justify-center gap-3 text-center">
      <div className="text-sm font-label">{tr("Page not found")}</div>
      <Button size="sm" onClick={() => navigate("/agents")}>
        {tr("Go to Agents")}
      </Button>
    </div>
  );
}

export function AppShell() {
  const { toast } = useToast();
  const { language } = useTranslation();
  const { pathname } = useHashLocation();
  const theme = useResolvedTheme();
  const setTheme = useSetThemePreference();
  const [status, setStatus] = useState<StatusSnapshot | null>(null);
  const [daemonOffline, setDaemonOffline] = useState(false);
  const [approvals, setApprovals] = useState<PendingApproval[]>([]);
  const [syncStatus, setSyncStatus] = useState<SyncStatusResponse | null>(null);
  const [doctorChecks, setDoctorChecks] = useState<{ category?: string; severity?: string }[]>([]);
  const [approvalsOpen, setApprovalsOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteObjects, setPaletteObjects] = useState<PaletteObject[]>([]);

  const refreshHeader = useCallback(async () => {
    const [s, a, sync] = await Promise.all([
      api<StatusSnapshot>("/v1/status"),
      api<{ pending: PendingApproval[] }>("/v1/approvals"),
      api<SyncStatusResponse>("/v1/sync/status"),
    ]);
    if (s.ok && s.data) {
      setStatus(s.data);
      setDaemonOffline(!s.data.daemon_running);
    } else if (s.error?.error_code === "daemon_unreachable") {
      setDaemonOffline(true);
    }
    if (a.ok && a.data) setApprovals(a.data.pending ?? []);
    if (sync.ok && sync.data) setSyncStatus(sync.data);
  }, []);

  useEffect(() => {
    void refreshHeader();
    const timer = setInterval(() => void refreshHeader(), 6000);
    return () => clearInterval(timer);
  }, [refreshHeader]);

  useEffect(() => {
    let cancelled = false;
    const loadDoctor = async () => {
      const res = await api<{
        checks?: { category?: string; severity?: string }[];
      }>("/v1/doctor");
      if (!cancelled && res.ok && res.data) setDoctorChecks(res.data.checks ?? []);
    };
    void loadDoctor();
    const timer = setInterval(() => void loadDoctor(), 30000);
    return () => {
      cancelled = true;
      clearInterval(timer);
    };
  }, []);

  useEffect(() => {
    const unlistenNav = listenAppEvent("axrel://navigate", (payload) => {
      if (typeof payload === "string" && payload.trim()) {
        navigate(payload);
      }
    });
    const unlistenUpdate = listenAppEvent("axrel://check-updates", () => {
      navigate("/settings/about?check=1");
      window.dispatchEvent(new CustomEvent("axrel:check-updates"));
    });
    return () => {
      unlistenNav();
      unlistenUpdate();
    };
  }, []);

  useEffect(() => {
    const onOpenApprovals = () => setApprovalsOpen(true);
    window.addEventListener("axrel:open-approvals", onOpenApprovals);
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      } else if ((event.metaKey || event.ctrlKey) && event.key === ",") {
        event.preventDefault();
        navigate("/settings/general");
      }
    };
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("axrel:open-approvals", onOpenApprovals);
      window.removeEventListener("keydown", onKey);
    };
  }, []);

  useEffect(() => {
    if (!paletteOpen) return;
    let cancelled = false;
    void (async () => {
      const [tools, mcp, secrets, skills, providers, channels, collections] = await Promise.all([
        api<{
          tools: { name: string; description: string; group: string }[];
        }>("/v1/tools"),
        api<{ servers: { name: string; transport?: string }[] }>("/v1/mcp"),
        api<{ items: { name: string }[] }>("/v1/secrets/details"),
        api<{ skills: { name: string; description: string }[] }>("/v1/skills"),
        api<{ providers: { name: string; kind: string }[] }>("/v1/providers"),
        api<{ channels: { uid: string; name: string }[] }>("/v1/channels"),
        api<{ collections: { name: string; title?: string | null }[] }>("/v1/knowledge/collections"),
      ]);
      if (cancelled) return;
      const objects: PaletteObject[] = [
        { label: "Claude Code", sub: tr("Agent"), to: "/agents/claude" },
        { label: "Codex", sub: tr("Agent"), to: "/agents/codex" },
        { label: "Antigravity", sub: tr("Agent"), to: "/agents/antigravity" },
        { label: "OpenCode", sub: tr("Agent"), to: "/agents/opencode" },
      ];
      const mcpNames = new Set((mcp.data?.servers ?? []).map((s) => s.name));
      for (const server of mcp.data?.servers ?? [])
        objects.push({
          label: server.name,
          sub: tr("MCP server"),
          to: `/tools/mcp/${encodeURIComponent(server.name)}`,
        });
      for (const tool of tools.data?.tools ?? []) {
        const isMcp = mcpNames.has(tool.group);
        objects.push({
          label: tool.name,
          sub: isMcp ? tr("MCP · {group}", { group: tool.group }) : tr("Tool · {group}", { group: tool.group }),
          to: isMcp ? `/tools/mcp/${encodeURIComponent(tool.group)}` : `/tools/http/${encodeURIComponent(tool.group)}`,
        });
      }
      for (const secret of secrets.data?.items ?? [])
        objects.push({
          label: secret.name,
          sub: tr("Secret"),
          to: `/secrets/${encodeURIComponent(secret.name)}`,
        });
      for (const skill of skills.data?.skills ?? [])
        objects.push({
          label: skill.name,
          sub: tr("Skill"),
          to: `/skills/${encodeURIComponent(skill.name)}`,
        });
      for (const provider of providers.data?.providers ?? [])
        objects.push({
          label: provider.name,
          sub: tr("Provider · {kind}", { kind: provider.kind }),
          to: `/providers/${encodeURIComponent(provider.name)}`,
        });
      for (const channel of channels.data?.channels ?? [])
        objects.push({
          label: channel.name,
          sub: tr("Channel"),
          to: `/channels/${encodeURIComponent(channel.uid)}`,
        });
      for (const col of collections.data?.collections ?? [])
        objects.push({
          label: col.title || col.name,
          sub: tr("Knowledge"),
          to: `/knowledge/c/${encodeURIComponent(col.name)}`,
        });
      setPaletteObjects(objects);
    })();
    return () => {
      cancelled = true;
    };
  }, [paletteOpen, language]);

  const activeKey = pathname.split("/").filter(Boolean)[0] ?? "agents";
  const channelAttention = status?.channel_attention?.length ?? 0;
  const knowledgeAttention = doctorChecks.some(
    (check) => check.category === "knowledge" && (check.severity === "warn" || check.severity === "error"),
  );
  const summary = syncSummary(syncStatus);
  const syncDotClass =
    summary.tone === "ok"
      ? "bg-success"
      : summary.tone === "warn"
        ? "bg-warning"
        : summary.tone === "error"
          ? "bg-danger"
          : "bg-text-subtle";
  const dotFor = (key: string) => {
    if (key === "channels" && channelAttention > 0) return true;
    if (key === "providers" && status?.proxy?.status === "degraded") return true;
    if (key === "knowledge" && knowledgeAttention) return true;
    if (key === "sync" && (summary.tone === "warn" || summary.tone === "error")) return true;
    return false;
  };

  const paletteActions: PaletteAction[] = [
    ...(approvals.length > 0
      ? [
          {
            label: tr("Open pending approvals ({count})", {
              count: approvals.length,
            }),
            sub: tr("Action"),
            run: async () => {
              setApprovalsOpen(true);
            },
          },
        ]
      : []),
    {
      label: tr("Sync all agents"),
      sub: tr("Action"),
      run: async () => {
        const res = await api("/v1/agents/sync", {
          method: "POST",
          body: JSON.stringify({ agent: null }),
        });
        if (res.ok) toast.success(tr("Synced all agents"));
        else toast.error(res.error?.message ?? tr("Sync failed"));
        navigate("/agents");
      },
    },
    {
      label: tr("Sync now"),
      sub: tr("Action"),
      run: async () => {
        const res = await api("/v1/sync/run", {
          method: "POST",
          body: JSON.stringify({
            dry_run: false,
            actor: "ui",
            trigger: "palette",
          }),
        });
        if (res.ok) toast.success(tr("Sync completed"));
        else toast.error(res.error?.message ?? tr("Sync failed"));
        navigate("/sync");
      },
    },
    {
      label: tr("Copy proxy URL"),
      sub: tr("Action"),
      run: async () => {
        const ok = await copyText(`http://${status?.proxy?.bound_addr ?? "127.0.0.1:38471"}`);
        if (ok) toast.success(tr("Copied"));
        else toast.error(tr("Copy failed"));
      },
    },
    {
      label: tr("Copy diagnostics"),
      sub: tr("Action"),
      run: async () => {
        const ok = await copyText(JSON.stringify(status ?? {}, null, 2));
        if (ok) toast.success(tr("Diagnostics copied"));
        else toast.error(tr("Copy failed"));
      },
    },
    {
      label: tr("Toggle theme"),
      sub: tr("Action"),
      run: async () => {
        setTheme(theme === "dark" ? "light" : "dark");
      },
    },
    ...NAV.map((item) => ({
      label: tr(`nav.${item.key}`),
      sub: tr("Page"),
      run: async () => navigate(item.to),
    })),
    {
      label: tr("Settings"),
      sub: tr("Page"),
      run: async () => navigate("/settings/general"),
    },
  ];

  return (
    <TooltipProvider>
      <div className="flex h-[100vh] overflow-hidden bg-surface text-text">
        <aside className="app-sidebar flex w-[200px] shrink-0 flex-col">
          <div className="titlebar-drag h-[38px] shrink-0" />
          <div className="flex items-center gap-2 px-3.5 pb-3 pt-0.5">
            <AxrelMark size={20} />
            <span className="text-[14.5px] font-bold tracking-[-0.02em]">Axrel</span>
          </div>
          <nav
            className="scroll-overlay flex flex-1 flex-col gap-0.5 overflow-y-auto px-2.5"
            aria-label={tr("Primary")}
          >
            {NAV.map((item) => {
              const active = activeKey === item.key;
              return (
                <button
                  key={item.to}
                  type="button"
                  onClick={() => navigate(item.to)}
                  aria-current={active ? "page" : undefined}
                  title={item.key === "sync" ? (summary.phrase ?? undefined) : undefined}
                  className="nav-item"
                >
                  <item.icon
                    className={`size-[15px] shrink-0 transition-colors ${active ? "text-accent" : "text-text-subtle"}`}
                    strokeWidth={1.75}
                  />
                  <span className="flex-1 truncate">{tr(`nav.${item.key}`)}</span>
                  {dotFor(item.key) ? (
                    <span
                      className={`size-1.5 rounded-full ${item.key === "sync" ? syncDotClass : "bg-warning"}`}
                      aria-label={tr("Needs attention")}
                    />
                  ) : null}
                </button>
              );
            })}
          </nav>
          <div className="border-t border-border-subtle px-2.5 pb-2.5 pt-2">
            <button
              type="button"
              onClick={() => navigate("/settings/general")}
              aria-current={activeKey === "settings" ? "page" : undefined}
              className="nav-item"
            >
              <Settings
                className={`size-[15px] shrink-0 transition-colors ${activeKey === "settings" ? "text-accent" : "text-text-subtle"}`}
                strokeWidth={1.75}
              />
              <span className="flex-1 truncate">{tr("nav.settings")}</span>
            </button>
          </div>
        </aside>

        <div className="flex min-w-0 flex-1 flex-col">
          <header className="titlebar-drag flex h-[38px] shrink-0 items-center justify-end gap-2 border-b border-border-subtle bg-surface/75 px-4 backdrop-blur-xl">
            <button
              type="button"
              onClick={() => setPaletteOpen(true)}
              className="titlebar-no-drag flex h-7 w-[196px] items-center gap-2 rounded-lg border border-border bg-surface-raised/90 px-2.5 text-xs text-text-subtle shadow-card transition-[background-color,border-color,box-shadow,transform] duration-fast hover:border-border-strong hover:bg-surface-raised hover:text-text-muted active:scale-[0.985]"
            >
              <Search className="size-3.5" />
              <span className="flex-1 text-left">{tr("Search…")}</span>
              <span className="flex items-center gap-0.5 rounded bg-surface-sunken px-1 py-px font-mono text-[10px] text-text-subtle">
                <Command className="size-2.5" />K
              </span>
            </button>
            {approvals.length > 0 ? (
              <button
                type="button"
                onClick={() => setApprovalsOpen(true)}
                className="titlebar-no-drag flex h-7 items-center gap-1.5 rounded-lg bg-warning-soft px-2.5 text-xs font-label text-warning transition-[filter,transform] duration-fast hover:brightness-[0.97] active:scale-[0.985]"
              >
                <span className="size-1.5 rounded-full bg-warning" />
                {approvals.length === 1
                  ? tr("{count} Approval", { count: approvals.length })
                  : tr("{count} Approvals", { count: approvals.length })}
                <ChevronRight className="size-3" />
              </button>
            ) : null}
          </header>
          <main className="scroll-overlay min-h-0 flex-1 overflow-y-auto px-7 py-5">
            <div key={activeKey === "settings" ? "/settings" : pathname} className="page-enter mx-auto max-w-[1120px]">
              {daemonOffline ? (
                <div className="flex min-h-[50vh] flex-col items-center justify-center gap-3 text-center">
                  <div className="text-lg font-bold">{tr("Axrel daemon isn't running")}</div>
                  <div className="max-w-[420px] text-xs text-text-muted">
                    {tr("Start Axrel.app or run `axrel daemon` in a terminal, then retry.")}
                  </div>
                  <Button size="sm" onClick={() => void refreshHeader()}>
                    {tr("Retry")}
                  </Button>
                </div>
              ) : (
                <Suspense fallback={<div className="py-12 text-center text-xs text-text-subtle">{tr("Loading…")}</div>}>
                  {renderRoute(pathname)}
                </Suspense>
              )}
            </div>
          </main>
        </div>

        <Dialog open={approvalsOpen} onOpenChange={setApprovalsOpen}>
          <DialogContent className="max-w-[520px] max-h-[82vh] overflow-y-auto">
            <DialogHeader>
              <DialogTitle>{tr("Approval inbox")}</DialogTitle>
            </DialogHeader>
            <ApprovalInbox approvals={approvals} onResolved={() => void refreshHeader()} />
          </DialogContent>
        </Dialog>

        {paletteOpen ? (
          <Suspense fallback={null}>
            <CommandPalette
              open={paletteOpen}
              onOpenChange={setPaletteOpen}
              actions={paletteActions}
              objects={paletteObjects}
            />
          </Suspense>
        ) : null}
      </div>
    </TooltipProvider>
  );
}
