import { useCallback, useEffect, useState } from "react";
import {
  BookOpen,
  Cpu,
  KeyRound,
  Moon,
  Play,
  Plus,
  Radio,
  RefreshCw,
  Search,
  Settings,
  ShieldAlert,
  Sparkles,
  Sun,
  Trash2,
  Upload,
  Wrench,
} from "lucide-react";
import { api } from "./api";
import { AddSecretModal, AddToolGroupModal } from "./components/AddModals";
import { CommandPalette } from "./components/CommandPalette";
import { MenuBarPopover } from "./components/MenuBarPopover";
import type {
  AgentStatusItem,
  AuditLogEntry,
  KnowledgeDocItem,
  NavPage,
  PendingApproval,
  RemoteSessionItem,
  StatusSnapshot,
  ToolSummary,
  UsageSummary,
} from "./types";

const NAV_ITEMS: { id: NavPage; label: string; icon: typeof Wrench }[] = [
  { id: "tools", label: "Tools", icon: Wrench },
  { id: "skills", label: "Skills", icon: Sparkles },
  { id: "knowledge", label: "Knowledge", icon: BookOpen },
  { id: "secrets", label: "Secrets", icon: KeyRound },
  { id: "providers", label: "Providers", icon: Cpu },
  { id: "channels", label: "Channels", icon: Radio },
];

export function App() {
  const [page, setPage] = useState<NavPage>("tools");
  const [theme, setTheme] = useState<"light" | "dark">("light");
  const [showMenuBar, setShowMenuBar] = useState(false);
  const [showCmdK, setShowCmdK] = useState(false);
  const [showAddSecret, setShowAddSecret] = useState(false);
  const [showAddTool, setShowAddTool] = useState(false);
  const [toast, setToast] = useState<string | null>(null);
  const [callOutput, setCallOutput] = useState<string | null>(null);

  const [status, setStatus] = useState<StatusSnapshot | null>(null);
  const [tools, setTools] = useState<ToolSummary[]>([]);
  const [secrets, setSecrets] = useState<string[]>([]);
  const [skills, setSkills] = useState<string[]>([]);
  const [docs, setDocs] = useState<KnowledgeDocItem[]>([]);
  const [agents, setAgents] = useState<AgentStatusItem[]>([]);
  const [usage, setUsage] = useState<UsageSummary | null>(null);
  const [audit, setAudit] = useState<AuditLogEntry[]>([]);
  const [sessions, setSessions] = useState<RemoteSessionItem[]>([]);
  const [approvals, setApprovals] = useState<PendingApproval[]>([]);

  const notify = (msg: string) => {
    setToast(msg);
    window.setTimeout(() => setToast((cur) => (cur === msg ? null : cur)), 3200);
  };

  const refreshAll = useCallback(async () => {
    const [st, tl, sc, sk, kb, us, au, ss, ap] = await Promise.all([
      api<StatusSnapshot>("/v1/status"),
      api<{ tools: ToolSummary[] }>("/v1/tools"),
      api<{ secrets: string[] }>("/v1/secrets"),
      api<{ skills: string[] }>("/v1/skills"),
      api<{ docs: KnowledgeDocItem[] }>("/v1/knowledge"),
      api<UsageSummary>("/v1/usage"),
      api<{ entries: AuditLogEntry[] }>("/v1/audit?limit=12"),
      api<{ sessions: RemoteSessionItem[] }>("/v1/sessions?limit=8"),
      api<{ pending: PendingApproval[] }>("/v1/approvals"),
    ]);
    setStatus(st.ok ? st.data ?? null : null);
    if (tl.ok && tl.data) setTools(tl.data.tools);
    if (sc.ok && sc.data) setSecrets(sc.data.secrets);
    if (sk.ok && sk.data) setSkills(sk.data.skills);
    if (kb.ok && kb.data) setDocs(kb.data.docs);
    if (us.ok && us.data) setUsage(us.data);
    if (au.ok && au.data) setAudit(au.data.entries);
    if (ss.ok && ss.data) setSessions(ss.data.sessions);
    if (ap.ok && ap.data) setApprovals(ap.data.pending);
  }, []);

  useEffect(() => {
    void refreshAll();
  }, [refreshAll]);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setShowCmdK((v) => !v);
      } else if (e.key === "Escape") {
        setShowCmdK(false);
        setShowMenuBar(false);
        setShowAddSecret(false);
        setShowAddTool(false);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const switchEnv = async (group: string, env: string) => {
    const res = await api(`/v1/tools/${group}/env`, {
      method: "POST",
      body: JSON.stringify({ env }),
    });
    if (res.ok) {
      notify(`Switched ${group} → ${env}`);
      await refreshAll();
    } else {
      notify(res.error?.message ?? "Failed to switch env");
    }
  };

  const runTool = async (tool: ToolSummary, dryRun: boolean) => {
    const res = await api<unknown>("/v1/tools/call", {
      method: "POST",
      body: JSON.stringify({
        name: tool.name,
        args: { key: "PROD-402" },
        dry_run: dryRun,
      }),
    });
    if (res.ok) {
      setCallOutput(JSON.stringify(res.data, null, 2));
      notify(dryRun ? `Dry-run preview ready for ${tool.name}` : `Executed ${tool.name}`);
    } else {
      setCallOutput(JSON.stringify(res.error, null, 2));
      notify(res.error?.message ?? "Tool call blocked");
      if (res.error?.error_code === "approval_required") {
        setShowMenuBar(true);
      }
    }
    await refreshAll();
  };

  const addSecret = async (name: string, value: string) => {
    const res = await api("/v1/secrets", {
      method: "POST",
      body: JSON.stringify({ name, value }),
    });
    notify(res.ok ? `Encrypted secret://${name}` : res.error?.message ?? "Failed to store secret");
    await refreshAll();
  };

  const deleteSecret = async (uri: string) => {
    const name = uri.replace(/^secret:\/\//, "");
    const res = await api(`/v1/secrets/${name}`, { method: "DELETE" });
    notify(res.ok ? `Removed ${uri}` : res.error?.message ?? "Delete failed");
    await refreshAll();
  };

  const addToolGroup = async (filename: string, toml_content: string) => {
    const res = await api("/v1/tools/group", {
      method: "POST",
      body: JSON.stringify({ filename, toml_content }),
    });
    notify(res.ok ? `Saved ${filename}.toml` : res.error?.message ?? "Invalid TOML");
    await refreshAll();
  };

  const syncAgents = async () => {
    const res = await api<{ agents: AgentStatusItem[]; knowledge_docs: number }>(
      "/v1/agents/sync",
      { method: "POST" }
    );
    if (res.ok && res.data) {
      setAgents(res.data.agents);
      notify(`Synced skills & coffer-guide (${res.data.knowledge_docs} knowledge docs)`);
      await refreshAll();
    } else {
      notify(res.error?.message ?? "Agent sync failed");
    }
  };

  const vaultPush = async () => {
    const res = await api<{ detail: string }>("/v1/vault/push", { method: "POST" });
    notify(res.ok ? res.data?.detail ?? "Vault pushed" : res.error?.message ?? "Vault push failed");
    await refreshAll();
  };

  const resolveApproval = async (id: string, approved: boolean) => {
    const res = await api(`/v1/approvals/${id}/resolve`, {
      method: "POST",
      body: JSON.stringify({ approved }),
    });
    notify(res.ok ? `${id}: ${approved ? "Approved" : "Denied"}` : "Resolve failed");
    await refreshAll();
  };

  const counts: Partial<Record<NavPage, number>> = {
    tools: tools.length,
    skills: skills.length,
    knowledge: docs.length,
    secrets: secrets.length,
    channels: sessions.length,
  };

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand-row">
          <div className="brand-id">
            <span className="brand-mark">C</span>
            Coffer
          </div>
          <button
            className="btn sm"
            onClick={() => setTheme((t) => (t === "light" ? "dark" : "light"))}
            aria-label="Toggle theme"
          >
            {theme === "light" ? <Moon size={13} /> : <Sun size={13} />}
          </button>
        </div>

        <button className="search-trigger" onClick={() => setShowCmdK(true)}>
          <span style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <Search size={13} /> Jump to...
          </span>
          <span className="kbd">⌘K</span>
        </button>

        <nav className="nav-list" aria-label="Primary">
          {NAV_ITEMS.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              className={`nav-item ${page === id ? "active" : ""}`}
              onClick={() => setPage(id)}
            >
              <span className="nav-item-left">
                <Icon size={15} />
                {label}
              </span>
              {counts[id] !== undefined && <span className="nav-count">{counts[id]}</span>}
            </button>
          ))}
        </nav>

        <div className="sidebar-footer">
          <button
            className={`nav-item ${page === "settings" ? "active" : ""}`}
            onClick={() => setPage("settings")}
          >
            <span className="nav-item-left">
              <Settings size={15} />
              Settings
            </span>
          </button>
          <div className="health-row">
            <span className={`dot ${status?.daemon_running ? "green" : "red"}`} />
            <span>{status?.daemon_running ? "Daemon · Live UDS" : "Daemon offline"}</span>
          </div>
        </div>
      </aside>

      <main className="main-scroll">
        <div className="main-container">
          <header className="page-head">
            <div>
              <h1 className="page-title">{page.charAt(0).toUpperCase() + page.slice(1)}</h1>
              <p className="page-desc">
                {status?.daemon_running
                  ? `${status.home_dir} · ${status.security_tier}`
                  : "Start `cargo run -- daemon --dev-http 127.0.0.1:38479` for live data."}
              </p>
            </div>
            <div className="row-actions">
              <button className="btn" onClick={() => void refreshAll()}>
                <RefreshCw size={13} /> Refresh
              </button>
              <button className="btn" onClick={() => setShowMenuBar((v) => !v)}>
                Menu Bar
                {approvals.length > 0 && <span className="badge amber">{approvals.length}</span>}
              </button>
              {page === "tools" && (
                <button className="btn primary" onClick={() => setShowAddTool(true)}>
                  <Plus size={14} /> New HTTP Tool
                </button>
              )}
              {page === "secrets" && (
                <button className="btn primary" onClick={() => setShowAddSecret(true)}>
                  <Plus size={14} /> Add Secret
                </button>
              )}
              {page === "skills" && (
                <button className="btn primary" onClick={() => void syncAgents()}>
                  Sync Agents
                </button>
              )}
            </div>
          </header>

          {page === "tools" && (
            <>
              <div className="section-label">Configured Tools ({tools.length})</div>
              <div className="surface-list">
                {tools.length === 0 ? (
                  <div className="empty-box">
                    No TOML HTTP tools yet. Click <strong>New HTTP Tool</strong> to create a real multi-env tool group in your vault.
                  </div>
                ) : (
                  tools.map((t) => (
                    <div key={t.name} className="list-row">
                      <div>
                        <div className="row-title mono">{t.name}</div>
                        <div className="row-sub">{t.description || "No description"}</div>
                      </div>
                      <div className="row-actions">
                        {t.available_envs.length > 1 && (
                          <div className="env-pills">
                            {t.available_envs.map((env) => (
                              <button
                                key={env}
                                className={`env-pill ${t.active_env === env ? "active" : ""} ${
                                  env === "live" ? "live" : ""
                                }`}
                                onClick={() => void switchEnv(t.group, env)}
                              >
                                {env === "live" ? "LIVE" : env}
                              </button>
                            ))}
                          </div>
                        )}
                        <span
                          className={`badge ${
                            t.risk === "destructive"
                              ? "amber"
                              : t.risk === "read"
                              ? "emerald"
                              : ""
                          }`}
                        >
                          {t.risk === "destructive" && <ShieldAlert size={11} />}
                          {t.risk}
                        </span>
                        <button className="btn sm" onClick={() => void runTool(t, true)}>
                          Dry-Run
                        </button>
                        <button className="btn sm" onClick={() => void runTool(t, false)}>
                          <Play size={11} /> Call
                        </button>
                      </div>
                    </div>
                  ))
                )}
              </div>
              {callOutput && <pre className="pre-box mono">{callOutput}</pre>}
            </>
          )}

          {page === "secrets" && (
            <div className="surface-list">
              {secrets.length === 0 ? (
                <div className="empty-box">
                  No encrypted secrets stored. Click <strong>Add Secret</strong> to encrypt a credential with XChaCha20-Poly1305.
                </div>
              ) : (
                secrets.map((uri) => (
                  <div key={uri} className="list-row">
                    <div>
                      <div className="row-title mono">{uri}</div>
                      <div className="row-sub">XChaCha20-Poly1305 · CF2 AAD bound · vault/secrets/</div>
                    </div>
                    <div className="row-actions">
                      <span className="badge emerald">Encrypted</span>
                      <button className="btn sm danger" onClick={() => void deleteSecret(uri)}>
                        <Trash2 size={12} /> Remove
                      </button>
                    </div>
                  </div>
                ))
              )}
            </div>
          )}

          {page === "skills" && (
            <div className="surface-list">
              {skills.length === 0 ? (
                <div className="empty-box">
                  No skills synced yet. Click <strong>Sync Agents</strong> to generate <code>coffer-guide</code> and symlink into Claude Code, Codex, and Gemini.
                </div>
              ) : (
                skills.map((s) => (
                  <div key={s} className="list-row">
                    <div>
                      <div className="row-title">{s}</div>
                      <div className="row-sub">~/.coffer-v2/vault/skills/{s}</div>
                    </div>
                    <span className="badge emerald">Synced</span>
                  </div>
                ))
              )}
            </div>
          )}

          {page === "knowledge" && (
            <div className="surface-list">
              {docs.length === 0 ? (
                <div className="empty-box">
                  Drop plain <code>.md</code> files into <code>~/.coffer-v2/vault/knowledge/</code> and click Sync Agents to index them into <code>coffer-guide</code>.
                </div>
              ) : (
                docs.map((d) => (
                  <div key={d.path} className="list-row">
                    <div>
                      <div className="row-title">{d.title}</div>
                      <div className="row-sub mono">{d.path}</div>
                    </div>
                    <span className="badge">Markdown</span>
                  </div>
                ))
              )}
            </div>
          )}

          {page === "providers" && (
            <>
              <div className="metric-grid">
                <div className="metric-card">
                  <div className="metric-label">Requests</div>
                  <div className="metric-val">{usage?.requests ?? 0}</div>
                </div>
                <div className="metric-card">
                  <div className="metric-label">Input Tokens</div>
                  <div className="metric-val">{(usage?.input_tokens ?? 0).toLocaleString()}</div>
                </div>
                <div className="metric-card">
                  <div className="metric-label">Cache Hit</div>
                  <div className="metric-val">{Math.round(usage?.cache_hit_ratio_pct ?? 0)}%</div>
                </div>
                <div className="metric-card">
                  <div className="metric-label">Avg Latency</div>
                  <div className="metric-val">{Math.round(usage?.avg_latency_ms ?? 0)} ms</div>
                </div>
              </div>
              <div className="surface-list">
                <div className="list-row">
                  <div>
                    <div className="row-title">Zero-Copy Streaming Proxy (127.0.0.1:38471)</div>
                    <div className="row-sub">Anthropic · OpenAI · Gemini passthrough configured via vault/providers.toml</div>
                  </div>
                  <span className="badge emerald">Passthrough</span>
                </div>
              </div>
            </>
          )}

          {page === "channels" && (
            <div className="surface-list">
              {sessions.length === 0 ? (
                <div className="empty-box">
                  No remote Telegram or ExternalChannelBridge sessions yet.
                </div>
              ) : (
                sessions.map((s) => (
                  <div key={s.id} className="list-row">
                    <div>
                      <div className="row-title">
                        {s.source} · {s.title}
                      </div>
                      <div className="row-sub mono">
                        {s.agent} ({s.native_session_id}) · {s.cwd}
                      </div>
                    </div>
                    <span className="badge">Resume via CLI</span>
                  </div>
                ))
              )}
            </div>
          )}

          {page === "settings" && (
            <>
              <div className="section-label">Vault Git Backup &amp; Agents</div>
              <div className="surface-list">
                <div className="list-row">
                  <div>
                    <div className="row-title">Git Vault Snapshot</div>
                    <div className="row-sub mono">{status?.home_dir ?? "~/.coffer-v2"}/vault</div>
                  </div>
                  <div className="row-actions">
                    <button className="btn primary" onClick={() => void vaultPush()}>
                      <Upload size={13} /> Vault Push
                    </button>
                  </div>
                </div>
                <div className="list-row">
                  <div>
                    <div className="row-title">Connected Local Agents</div>
                    <div className="row-sub">
                      {agents.length > 0
                        ? agents
                            .map((a) => `${a.display_name} (${a.installed ? `${a.synced_skills} synced` : "not found"})`)
                            .join(" · ")
                        : "Claude Code · Codex · Gemini"}
                    </div>
                  </div>
                  <button className="btn" onClick={() => void syncAgents()}>
                    Sync Now
                  </button>
                </div>
              </div>

              <div className="section-label">Recent Security Audit Log ({audit.length})</div>
              <div className="surface-list">
                {audit.length === 0 ? (
                  <div className="empty-box">No audit entries recorded yet.</div>
                ) : (
                  audit.map((a) => (
                    <div key={a.id} className="list-row">
                      <div>
                        <div className="row-title mono">
                          {a.action} · {a.target}
                        </div>
                        <div className="row-sub">
                          actor={a.actor} {a.detail ? `· ${a.detail}` : ""}
                        </div>
                      </div>
                      <span className={`badge ${a.outcome === "ok" ? "emerald" : "amber"}`}>
                        {a.outcome}
                      </span>
                    </div>
                  ))
                )}
              </div>
            </>
          )}
        </div>
      </main>

      {showMenuBar && (
        <MenuBarPopover
          status={status}
          usage={usage}
          approvals={approvals}
          sessions={sessions}
          onResolve={(id, ok) => void resolveApproval(id, ok)}
          onVaultPush={() => void vaultPush()}
          onClose={() => setShowMenuBar(false)}
        />
      )}
      {showCmdK && <CommandPalette onSelect={setPage} onClose={() => setShowCmdK(false)} />}
      {showAddSecret && (
        <AddSecretModal onSubmit={addSecret} onClose={() => setShowAddSecret(false)} />
      )}
      {showAddTool && (
        <AddToolGroupModal onSubmit={addToolGroup} onClose={() => setShowAddTool(false)} />
      )}
      {toast && <div className="toast">{toast}</div>}
    </div>
  );
}
