import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Bell,
  BookOpen,
  CheckCircle2,
  Cpu,
  FileText,
  KeyRound,
  Moon,
  Radio,
  Search,
  Settings,
  Sun,
  Wrench,
  AlertCircle,
} from "lucide-react";
import { api } from "./api";
import type {
  AgentStatusItem,
  AuditLogEntry,
  ChannelsConfig,
  KnowledgeDocItem,
  McpServerConfig,
  NavPage,
  PendingApproval,
  ProviderEntry,
  RemoteSessionItem,
  SecretDetailItem,
  StatusSnapshot,
  ThemeMode,
  ToolSummary,
  UsageSummary,
  VaultGitStatus,
} from "./types";
import { CofferEmblem } from "./components/BrandIcons";
import { CommandPalette, type PaletteAction } from "./components/CommandPalette";
import { MenuBarPopover } from "./components/MenuBarPopover";
import { ToolsPage } from "./pages/ToolsPage";
import { ProvidersPage } from "./pages/ProvidersPage";
import { SecretsPage } from "./pages/SecretsPage";
import { SkillsPage } from "./pages/SkillsPage";
import { KnowledgePage } from "./pages/KnowledgePage";
import { ChannelsPage } from "./pages/ChannelsPage";
import { SettingsPage } from "./pages/SettingsPage";

const NAV_ITEMS: { id: Exclude<NavPage, "settings">; label: string; sub: string; icon: typeof Wrench }[] = [
  { id: "tools", label: "Tools", sub: "MCP servers & multi-env HTTP tools", icon: Wrench },
  { id: "providers", label: "Providers", sub: "Anthropic, OpenAI & Gemini zero-copy proxy", icon: Cpu },
  { id: "secrets", label: "Secrets", sub: "XChaCha20-Poly1305 encrypted references", icon: KeyRound },
  { id: "skills", label: "Skills", sub: "Non-invasive symlinked agent skills", icon: BookOpen },
  { id: "knowledge", label: "Knowledge", sub: "Pull-on-demand local Markdown notes", icon: FileText },
  { id: "channels", label: "Channels", sub: "Telegram bot, NDJSON bridges & remote sessions", icon: Radio },
];

export function App() {
  const [page, setPage] = useState<NavPage>("tools");
  const [theme, setTheme] = useState<ThemeMode>(() => {
    const attr = document.documentElement.dataset.theme;
    return attr === "dark" ? "dark" : "light";
  });
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [menuBarOpen, setMenuBarOpen] = useState(false);
  const [toast, setToast] = useState<{ msg: string; tone: "ok" | "err" } | null>(null);

  const [status, setStatus] = useState<StatusSnapshot | null>(null);
  const [tools, setTools] = useState<ToolSummary[]>([]);
  const [mcpServers, setMcpServers] = useState<McpServerConfig[]>([]);
  const [providers, setProviders] = useState<ProviderEntry[]>([]);
  const [secrets, setSecrets] = useState<SecretDetailItem[]>([]);
  const [skills, setSkills] = useState<string[]>([]);
  const [docs, setDocs] = useState<KnowledgeDocItem[]>([]);
  const [agents, setAgents] = useState<AgentStatusItem[]>([]);
  const [skillAgents, setSkillAgents] = useState<Record<string, string[]>>({});
  const [channels, setChannels] = useState<ChannelsConfig>({
    telegram: { enabled: false, bot_token_secret: "", allowed_chat_ids: [] },
    bridge: [],
  });
  const [sessions, setSessions] = useState<RemoteSessionItem[]>([]);
  const [usage, setUsage] = useState<UsageSummary | null>(null);
  const [auditEntries, setAuditEntries] = useState<AuditLogEntry[]>([]);
  const [approvals, setApprovals] = useState<PendingApproval[]>([]);
  const [vaultGit, setVaultGit] = useState<VaultGitStatus>({ initialized: false, remote_url: "" });

  const showToast = useCallback((msg: string, tone: "ok" | "err" = "ok") => {
    setToast({ msg, tone });
  }, []);

  useEffect(() => {
    if (!toast) return;
    const t = setTimeout(() => setToast(null), 3200);
    return () => clearTimeout(t);
  }, [toast]);

  const applyTheme = useCallback((next: ThemeMode) => {
    setTheme(next);
    document.documentElement.dataset.theme = next;
    try {
      localStorage.setItem("coffer.theme", next);
    } catch {
      // ignore storage failures
    }
  }, []);

  const refreshAll = useCallback(async () => {
    const [
      statusRes,
      toolsRes,
      mcpRes,
      provRes,
      secRes,
      skillsRes,
      kbRes,
      agentsRes,
      chanRes,
      sessRes,
      usageRes,
      auditRes,
      apprRes,
      gitRes,
    ] = await Promise.all([
      api<StatusSnapshot>("/v1/status"),
      api<{ tools: ToolSummary[] }>("/v1/tools"),
      api<{ servers: McpServerConfig[] }>("/v1/mcp"),
      api<{ providers: ProviderEntry[] }>("/v1/providers"),
      api<{ items: SecretDetailItem[] }>("/v1/secrets/details"),
      api<{ skills: string[] }>("/v1/skills"),
      api<{ docs: KnowledgeDocItem[] }>("/v1/knowledge"),
      api<{ agents: AgentStatusItem[]; skill_agents: Record<string, string[]> }>("/v1/agents"),
      api<ChannelsConfig>("/v1/channels"),
      api<{ sessions: RemoteSessionItem[] }>("/v1/sessions"),
      api<UsageSummary>("/v1/usage"),
      api<{ entries: AuditLogEntry[] }>("/v1/audit?limit=40"),
      api<{ pending: PendingApproval[] }>("/v1/approvals"),
      api<VaultGitStatus>("/v1/vault/git"),
    ]);

    if (statusRes.ok && statusRes.data) setStatus(statusRes.data);
    if (toolsRes.ok && toolsRes.data) setTools(toolsRes.data.tools);
    if (mcpRes.ok && mcpRes.data) setMcpServers(mcpRes.data.servers);
    if (provRes.ok && provRes.data) setProviders(provRes.data.providers);
    if (secRes.ok && secRes.data) setSecrets(secRes.data.items);
    if (skillsRes.ok && skillsRes.data) setSkills(skillsRes.data.skills);
    if (kbRes.ok && kbRes.data) setDocs(kbRes.data.docs);
    if (agentsRes.ok && agentsRes.data) {
      setAgents(agentsRes.data.agents);
      setSkillAgents(agentsRes.data.skill_agents);
    }
    if (chanRes.ok && chanRes.data) setChannels(chanRes.data);
    if (sessRes.ok && sessRes.data) setSessions(sessRes.data.sessions);
    if (usageRes.ok && usageRes.data) setUsage(usageRes.data);
    if (auditRes.ok && auditRes.data) setAuditEntries(auditRes.data.entries);
    if (apprRes.ok && apprRes.data) setApprovals(apprRes.data.pending);
    if (gitRes.ok && gitRes.data) setVaultGit(gitRes.data);
  }, []);

  useEffect(() => {
    void refreshAll();
    const timer = setInterval(() => void refreshAll(), 6000);
    return () => clearInterval(timer);
  }, [refreshAll]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const syncAgents = useCallback(async () => {
    const res = await api<{ knowledge_docs: number; agents: AgentStatusItem[] }>(
      "/v1/agents/sync",
      { method: "POST" },
    );
    if (res.ok && res.data) {
      const syncedCount = res.data.agents.filter((a) => a.installed).length;
      showToast(`Synced coffer-guide & skills to ${syncedCount} local agent(s)`);
      await refreshAll();
    } else {
      showToast(res.error?.message ?? "Agent sync failed", "err");
    }
  }, [refreshAll, showToast]);

  const vaultPush = useCallback(async () => {
    const res = await api<{ detail: string }>("/v1/vault/push", { method: "POST" });
    if (res.ok && res.data) {
      showToast(res.data.detail);
      await refreshAll();
    } else {
      showToast(res.error?.message ?? "Vault push failed", "err");
    }
  }, [refreshAll, showToast]);

  const vaultPull = useCallback(async () => {
    const res = await api<{ detail: string }>("/v1/vault/pull", { method: "POST" });
    if (res.ok && res.data) {
      showToast(res.data.detail);
      await refreshAll();
    } else {
      showToast(res.error?.message ?? "Vault pull failed", "err");
    }
  }, [refreshAll, showToast]);

  const counts: Record<Exclude<NavPage, "settings">, number> = {
    tools: tools.length + mcpServers.length,
    providers: providers.length,
    secrets: secrets.length,
    skills: skills.length,
    knowledge: docs.length,
    channels: (channels.telegram.enabled ? 1 : 0) + channels.bridge.length,
  };

  const paletteActions = useMemo<PaletteAction[]>(() => {
    const base: PaletteAction[] = [
      ...NAV_ITEMS.map((item) => ({
        id: `nav-${item.id}`,
        label: `Go to ${item.label}`,
        hint: item.sub,
        group: "Navigate",
        run: () => setPage(item.id),
      })),
      {
        id: "nav-settings",
        label: "Go to Settings",
        hint: "Connected agents, Vault Git backup, theme & audit log",
        group: "Navigate",
        run: () => setPage("settings"),
      },
      {
        id: "act-menubar",
        label: menuBarOpen ? "Close Menu Bar Popover" : "Open Menu Bar Popover",
        hint: "Daemon health, Touch ID Approval Inbox & recent sessions",
        group: "Action",
        run: () => setMenuBarOpen((v) => !v),
      },
      {
        id: "act-sync",
        label: "Sync Local Agents",
        hint: "Regenerate coffer-guide and symlink skills",
        group: "Action",
        run: syncAgents,
      },
      {
        id: "act-push",
        label: "Vault Push",
        hint: "Commit & push encrypted vault snapshot to Git",
        group: "Action",
        run: vaultPush,
      },
      {
        id: "act-theme",
        label: `Switch to ${theme === "dark" ? "Light (Warm Stone)" : "Dark (Obsidian)"} Theme`,
        group: "Appearance",
        run: () => applyTheme(theme === "dark" ? "light" : "dark"),
      },
    ];

    const seenGroups = new Set<string>();
    for (const t of tools) {
      if (seenGroups.has(t.group)) continue;
      seenGroups.add(t.group);
      const nextEnv = t.active_env === "live" ? "test" : "live";
      if (t.available_envs.includes(nextEnv)) {
        base.push({
          id: `env-${t.group}-${nextEnv}`,
          label: `Switch ${t.group} → ${nextEnv.toUpperCase()}`,
          hint: `Currently on ${t.active_env}`,
          group: "Tools",
          run: async () => {
            const res = await api(`/v1/tools/${encodeURIComponent(t.group)}/env`, {
              method: "POST",
              body: JSON.stringify({ env: nextEnv }),
            });
            if (res.ok) {
              showToast(`Switched ${t.group} to ${nextEnv.toUpperCase()}`);
              await refreshAll();
            }
          },
        });
      }
    }
    return base;
  }, [applyTheme, menuBarOpen, refreshAll, showToast, syncAgents, theme, tools, vaultPush]);

  const activeNavMeta =
    page === "settings"
      ? { label: "Settings", sub: "Connected agents, Vault Git backup & appearance" }
      : NAV_ITEMS.find((i) => i.id === page) ?? NAV_ITEMS[0];

  return (
    <div className="app-shell">
      {/* Frosted macOS Sidebar */}
      <aside className="sidebar">
        <div>
          <div className="sidebar-brand">
            <div className="sidebar-brand-left">
              <CofferEmblem size={24} />
              <span className="sidebar-brand-title">Coffer</span>
            </div>
            <span className="sidebar-version mono">v2</span>
          </div>

          <button
            type="button"
            className="cmd-trigger"
            onClick={() => setPaletteOpen(true)}
          >
            <span style={{ display: "flex", alignItems: "center", gap: 7 }}>
              <Search size={13} /> Quick actions...
            </span>
            <span className="kbd">⌘K</span>
          </button>

          <nav className="nav-list" aria-label="Main navigation">
            {NAV_ITEMS.map((item) => {
              const Icon = item.icon;
              const active = page === item.id;
              return (
                <button
                  key={item.id}
                  type="button"
                  className={`nav-item ${active ? "active" : ""}`}
                  onClick={() => setPage(item.id)}
                >
                  <span className="nav-item-left">
                    <Icon size={16} />
                    <span>{item.label}</span>
                  </span>
                  <span className="nav-count">{counts[item.id]}</span>
                </button>
              );
            })}
          </nav>
        </div>

        {/* Bottom-pinned Settings + Live Daemon Health Pill */}
        <div className="sidebar-footer">
          <button
            type="button"
            className={`nav-item ${page === "settings" ? "active" : ""}`}
            onClick={() => setPage("settings")}
          >
            <span className="nav-item-left">
              <Settings size={16} />
              <span>Settings</span>
            </span>
          </button>

          <button
            type="button"
            className="daemon-pill"
            onClick={() => setMenuBarOpen((v) => !v)}
            title="Toggle Menu Bar Control Popover"
          >
            <span className="daemon-pill-left">
              <span
                className={`status-dot ${
                  approvals.length > 0
                    ? "amber"
                    : status?.daemon_running
                      ? "healthy"
                      : "offline"
                }`}
              />
              <span style={{ fontSize: 12.5, fontWeight: 600 }}>
                {status?.daemon_running ? "Daemon Live" : "Offline"}
              </span>
            </span>
            {approvals.length > 0 ? (
              <span className="badge amber">{approvals.length} pending</span>
            ) : (
              <span className="card-sub mono" style={{ margin: 0, fontSize: 11 }}>
                Menu Bar
              </span>
            )}
          </button>
        </div>
      </aside>

      {/* Main Content Area */}
      <div className="main-area">
        <header className="topbar">
          <div className="topbar-title-group">
            <h1 className="topbar-title">{activeNavMeta.label}</h1>
            <span className="topbar-sub">{activeNavMeta.sub}</span>
          </div>
          <div className="topbar-actions">
            <button
              type="button"
              className="btn ghost icon-only"
              aria-label="Toggle theme"
              title={`Switch to ${theme === "dark" ? "light" : "dark"} mode`}
              onClick={() => applyTheme(theme === "dark" ? "light" : "dark")}
            >
              {theme === "dark" ? <Sun size={16} /> : <Moon size={16} />}
            </button>
            <button
              type="button"
              className={`btn sm ${approvals.length > 0 ? "primary" : ""}`}
              onClick={() => setMenuBarOpen((v) => !v)}
            >
              <Bell size={13} />
              Menu Bar
              {approvals.length > 0 && <span>({approvals.length})</span>}
            </button>
          </div>
        </header>

        <main className="page-scroll">
          {page === "tools" && (
            <ToolsPage
              tools={tools}
              mcpServers={mcpServers}
              agents={agents}
              theme={theme}
              onRefresh={refreshAll}
              onSyncAgents={syncAgents}
              onToast={showToast}
            />
          )}
          {page === "providers" && (
            <ProvidersPage
              providers={providers}
              secrets={secrets}
              usage={usage}
              theme={theme}
              onRefresh={refreshAll}
              onToast={showToast}
            />
          )}
          {page === "secrets" && (
            <SecretsPage secrets={secrets} onRefresh={refreshAll} onToast={showToast} />
          )}
          {page === "skills" && (
            <SkillsPage
              skills={skills}
              agents={agents}
              skillAgents={skillAgents}
              theme={theme}
              onRefresh={refreshAll}
              onSyncAgents={syncAgents}
              onToast={showToast}
            />
          )}
          {page === "knowledge" && (
            <KnowledgePage docs={docs} onRefresh={refreshAll} onToast={showToast} />
          )}
          {page === "channels" && (
            <ChannelsPage
              channels={channels}
              secrets={secrets}
              sessions={sessions}
              theme={theme}
              onRefresh={refreshAll}
              onToast={showToast}
            />
          )}
          {page === "settings" && (
            <SettingsPage
              status={status}
              agents={agents}
              vaultGit={vaultGit}
              auditEntries={auditEntries}
              theme={theme}
              onSetTheme={applyTheme}
              onSyncAgents={syncAgents}
              onVaultPush={vaultPush}
              onVaultPull={vaultPull}
              onRefresh={refreshAll}
              onToast={showToast}
            />
          )}
        </main>
      </div>

      {menuBarOpen && (
        <MenuBarPopover
          status={status}
          usage={usage}
          approvals={approvals}
          sessions={sessions}
          theme={theme}
          onClose={() => setMenuBarOpen(false)}
          onRefresh={refreshAll}
          onVaultPush={vaultPush}
          onToast={showToast}
        />
      )}

      {paletteOpen && (
        <CommandPalette actions={paletteActions} onClose={() => setPaletteOpen(false)} />
      )}

      {toast && (
        <div className="toast" role="status">
          {toast.tone === "ok" ? (
            <CheckCircle2 size={16} style={{ color: "var(--emerald)", flexShrink: 0 }} />
          ) : (
            <AlertCircle size={16} style={{ color: "var(--crimson)", flexShrink: 0 }} />
          )}
          <span className="wrap-anywhere">{toast.msg}</span>
        </div>
      )}
    </div>
  );
}
export default App;
