import { useCallback, useEffect, useState, type ComponentType, type ReactNode } from "react";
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
import { api, invokeTauri, isTauriRuntime, listenAppEvent } from "@/api";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { ApprovalInbox } from "@/components/MenuBarPopover";
import { CofferEmblem } from "@/components/BrandIcons";
import { StatusPill, toneForStatus } from "@/components/AppUi";
import { copyText, navigate, useHashLocation } from "@/lib/hooks";
import { AgentBrandIcon } from "@/components/BrandIcons";
import { useResolvedTheme, useSetThemePreference } from "@/theme";
import { AgentsPage } from "@/pages/AgentsPage";
import { ToolsPage } from "@/pages/ToolsPage";
import { SkillsPage } from "@/pages/SkillsPage";
import { KnowledgePage } from "@/pages/KnowledgePage";
import { SecretsPage } from "@/pages/SecretsPage";
import { ProvidersPage } from "@/pages/ProvidersPage";
import { ChannelsPage } from "@/pages/ChannelsPage";
import { SyncPage } from "@/pages/SyncPage";
import { SyncConflictPage } from "@/pages/SyncConflictPage";
import { SyncHistoryDetailPage, SyncHistoryPage } from "@/pages/SyncHistoryPage";
import { SyncSetupPage } from "@/pages/SyncSetupPage";
import { SettingsPage } from "@/pages/SettingsPage";
import { syncSummary } from "@/lib/sync";
import { tr, useTranslation } from "@/i18n";
import type { PendingApproval, RemoteSessionItem, StatusSnapshot, SyncStatusResponse } from "@/types";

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
  const { language } = useTranslation();
  const { pathname } = useHashLocation();
  const theme = useResolvedTheme();
  const setTheme = useSetThemePreference();
  const [status, setStatus] = useState<StatusSnapshot | null>(null);
  const [approvals, setApprovals] = useState<PendingApproval[]>([]);
  const [syncStatus, setSyncStatus] = useState<SyncStatusResponse | null>(null);
  const [doctorChecks, setDoctorChecks] = useState<{ category?: string; severity?: string }[]>([]);
  const [approvalsOpen, setApprovalsOpen] = useState(false);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [paletteQuery, setPaletteQuery] = useState("");
  const [paletteObjects, setPaletteObjects] = useState<{ label: string; sub: string; to: string }[]>([]);
  const [sessions, setSessions] = useState<RemoteSessionItem[]>([]);

  const refreshHeader = useCallback(async () => {
    const [s, a, sync] = await Promise.all([
      api<StatusSnapshot>("/v1/status"),
      api<{ pending: PendingApproval[] }>("/v1/approvals"),
      api<SyncStatusResponse>("/v1/sync/status"),
    ]);
    if (s.ok && s.data) setStatus(s.data);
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
      const res = await api<{ checks?: { category?: string; severity?: string }[] }>("/v1/doctor");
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
    const unlistenNav = listenAppEvent("coffer://navigate", (payload) => {
      if (typeof payload === "string" && payload.trim()) {
        navigate(payload);
      }
    });
    const unlistenUpdate = listenAppEvent("coffer://check-updates", () => {
      navigate("/settings/about?check=1");
      window.dispatchEvent(new CustomEvent("coffer:check-updates"));
    });
    return () => {
      unlistenNav();
      unlistenUpdate();
    };
  }, []);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((open) => !open);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  useEffect(() => {
    if (!paletteOpen) return;
    void (async () => {
      const [tools, secrets, skills, providers, channels, collections] = await Promise.all([
        api<{ tools: { name: string; description: string; group: string }[] }>("/v1/tools"),
        api<{ items: { name: string }[] }>("/v1/secrets/details"),
        api<{ skills: { name: string; description: string }[] }>("/v1/skills"),
        api<{ providers: { name: string; kind: string }[] }>("/v1/providers"),
        api<{ channels: { uid: string; name: string }[] }>("/v1/channels"),
        api<{ collections: { name: string; title?: string | null }[] }>("/v1/knowledge/collections"),
      ]);
      const objects: { label: string; sub: string; to: string }[] = [];
      for (const tool of tools.data?.tools ?? [])
        objects.push({
          label: tool.name,
          sub: tr("Tool · {group}", { group: tool.group }),
          to: `/tools/http/${encodeURIComponent(tool.group)}`,
        });
      for (const secret of secrets.data?.items ?? [])
        objects.push({ label: secret.name, sub: tr("Secret"), to: `/secrets/${encodeURIComponent(secret.name)}` });
      for (const skill of skills.data?.skills ?? [])
        objects.push({ label: skill.name, sub: tr("Skill"), to: `/skills/${encodeURIComponent(skill.name)}` });
      for (const provider of providers.data?.providers ?? [])
        objects.push({
          label: provider.name,
          sub: tr("Provider · {kind}", { kind: provider.kind }),
          to: `/providers/${encodeURIComponent(provider.name)}`,
        });
      for (const channel of channels.data?.channels ?? [])
        objects.push({ label: channel.name, sub: tr("Channel"), to: `/channels/${encodeURIComponent(channel.uid)}` });
      for (const col of collections.data?.collections ?? [])
        objects.push({
          label: col.title || col.name,
          sub: tr("Knowledge"),
          to: `/knowledge/c/${encodeURIComponent(col.name)}`,
        });
      setPaletteObjects(objects);
    })();
  }, [paletteOpen, language]);

  if (pathname === "/menubar") {
    return <MenuBarWindow />;
  }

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

  const paletteActions = [
    {
      label: tr("Sync all agents"),
      sub: tr("Action"),
      run: async () => {
        await api("/v1/agents/sync", { method: "POST", body: JSON.stringify({ agent: null }) });
        navigate("/agents");
      },
    },
    {
      label: tr("Sync now"),
      sub: tr("Action"),
      run: async () => {
        await api("/v1/sync/run", {
          method: "POST",
          body: JSON.stringify({ dry_run: false, actor: "ui", trigger: "palette" }),
        });
        navigate("/sync");
      },
    },
    {
      label: tr("Copy proxy URL"),
      sub: tr("Action"),
      run: async () => {
        await copyText(`http://${status?.proxy?.bound_addr ?? "127.0.0.1:38472"}`);
      },
    },
    {
      label: tr("Copy diagnostics"),
      sub: tr("Action"),
      run: async () => {
        await copyText(JSON.stringify(status ?? {}, null, 2));
      },
    },
    {
      label: tr("Toggle theme"),
      sub: tr("Action"),
      run: async () => {
        setTheme(theme === "dark" ? "light" : "dark");
      },
    },
    ...NAV.map((item) => ({ label: tr(`nav.${item.key}`), sub: tr("Page"), run: async () => navigate(item.to) })),
    { label: tr("Open Sync"), sub: tr("Page"), run: async () => navigate("/sync") },
    { label: tr("Settings"), sub: tr("Page"), run: async () => navigate("/settings/general") },
  ];
  const q = paletteQuery.trim().toLowerCase();
  const filteredActions = paletteActions
    .filter((action) => !q || `${action.label} ${action.sub}`.toLowerCase().includes(q))
    .slice(0, 8);
  const filteredObjects = paletteObjects
    .filter((object) => !q || `${object.label} ${object.sub}`.toLowerCase().includes(q))
    .slice(0, 10);

  return (
    <TooltipProvider>
      <div className="flex h-[100vh] overflow-hidden bg-surface text-text">
        <aside className="app-sidebar flex w-[200px] shrink-0 flex-col">
          <div className="titlebar-drag h-[38px] shrink-0" />
          <div className="flex items-center gap-2.5 px-4 pb-3 pt-0.5">
            <CofferEmblem size={22} />
            <span className="text-[15px] font-bold tracking-[-0.02em]">Coffer</span>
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
            <div key={pathname} className="page-enter mx-auto max-w-[1120px]">
              {status && !status.daemon_running ? (
                <div className="flex min-h-[50vh] flex-col items-center justify-center gap-3 text-center">
                  <div className="text-lg font-bold">{tr("Coffer daemon isn't running")}</div>
                  <div className="max-w-[420px] text-xs text-text-muted">
                    {tr("Start Coffer.app or run `coffer daemon` in a terminal, then retry.")}
                  </div>
                  <Button size="sm" onClick={() => void refreshHeader()}>
                    {tr("Retry")}
                  </Button>
                </div>
              ) : (
                renderRoute(pathname)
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

        <Dialog open={paletteOpen} onOpenChange={setPaletteOpen}>
          <DialogContent className="max-w-[560px] p-0">
            <DialogHeader className="sr-only">
              <DialogTitle>{tr("Command palette")}</DialogTitle>
            </DialogHeader>
            <div className="p-3">
              <Input
                autoFocus
                value={paletteQuery}
                onChange={(e) => setPaletteQuery(e.target.value)}
                placeholder={tr("Search pages, objects and actions…")}
                onKeyDown={(event) => {
                  if (event.key !== "Enter") return;
                  const exactAction = filteredActions.find(
                    (action) => action.label.toLowerCase() === paletteQuery.trim().toLowerCase(),
                  );
                  if (exactAction) {
                    void exactAction.run().finally(() => setPaletteOpen(false));
                  } else if (filteredObjects[0]) {
                    navigate(filteredObjects[0].to);
                    setPaletteOpen(false);
                  } else if (filteredActions[0]) {
                    void filteredActions[0].run().finally(() => setPaletteOpen(false));
                  }
                }}
              />
              <div className="mt-2 max-h-[420px] overflow-y-auto">
                {filteredObjects.length > 0 ? (
                  <div className="mb-2">
                    <div className="px-2 py-1 text-[11px] font-label text-text-subtle">{tr("Objects")}</div>
                    {filteredObjects.map((object) => (
                      <button
                        key={`${object.to}:${object.label}`}
                        type="button"
                        onClick={() => {
                          navigate(object.to);
                          setPaletteOpen(false);
                        }}
                        className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-surface-hover"
                      >
                        <span className="truncate font-label">{object.label}</span>
                        <span className="ml-auto text-2xs text-text-muted">{object.sub}</span>
                      </button>
                    ))}
                  </div>
                ) : null}
                <div>
                  <div className="px-2 py-1 text-[11px] font-label text-text-subtle">{tr("Actions & pages")}</div>
                  {filteredActions.map((action) => (
                    <button
                      key={action.label}
                      type="button"
                      onClick={() => {
                        void action.run().finally(() => setPaletteOpen(false));
                      }}
                      className="flex w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs hover:bg-surface-hover"
                    >
                      <span className="font-label">{action.label}</span>
                      <span className="ml-auto text-2xs text-text-muted">{action.sub}</span>
                    </button>
                  ))}
                </div>
              </div>
            </div>
          </DialogContent>
        </Dialog>
      </div>
    </TooltipProvider>
  );
}

function MenuBarWindow() {
  const [ready, setReady] = useState(false);
  useEffect(() => setReady(true), []);
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape" && isTauriRuntime()) {
        event.preventDefault();
        void invokeTauri("hide_menubar").catch(() => {});
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);
  if (!ready) return null;
  return (
    <div className="h-[100vh] w-[100vw] overflow-hidden bg-surface text-text">
      <MenuBarWrapper />
    </div>
  );
}

import { MenuBarPanel } from "@/components/MenuBarPopover";
function MenuBarWrapper() {
  return <MenuBarPanel />;
}
