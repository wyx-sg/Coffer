import { useEffect, useState } from "react";
import {
  BookOpen,
  Cpu,
  KeyRound,
  Moon,
  Radio,
  Settings,
  Sparkles,
  Sun,
  Wrench,
} from "lucide-react";
import { fetchDaemonJson } from "./api";
import { CommandPalette } from "./components/CommandPalette";
import { MenuBarPopover } from "./components/MenuBarPopover";
import type { HttpToolRow, NavPage, PendingApproval, RemoteSessionRow } from "./types";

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
  const [showOnboarding, setShowOnboarding] = useState(true);
  const [httpTools, setHttpTools] = useState<HttpToolRow[]>([
    { group: "jira-internal", activeEnv: "live", risk: "destructive", toolCount: 6, enabled: true },
    { group: "linear-api", activeEnv: "test", risk: "write", toolCount: 9, enabled: true },
  ]);
  const [approval, setApproval] = useState<PendingApproval | null>({
    id: "req-1",
    tool: "jira:delete_issue",
    env: "live",
    summary: 'key: "PROD-402"',
  });

  const sessions: RemoteSessionRow[] = [
    { id: "s1", source: "Telegram", title: "Review v2 Rust PR", cwd: "~/projects/coffer" },
  ];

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
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, []);

  const switchEnv = (group: string, env: "test" | "live") => {
    setHttpTools((prev) =>
      prev.map((item) => (item.group === group ? { ...item, activeEnv: env } : item))
    );
    void fetchDaemonJson(`/v1/tools/${group}/env`, {
      method: "POST",
      body: JSON.stringify({ env }),
    });
  };

  const resolveApproval = (approved: boolean) => {
    if (approval) {
      void fetchDaemonJson(`/v1/approvals/${approval.id}/resolve`, {
        method: "POST",
        body: JSON.stringify({ approved }),
      });
    }
    setApproval(null);
  };

  return (
    <div className="shell">
      <aside className="sidebar">
        <div className="brand">Coffer</div>
        <nav className="nav-list" aria-label="Primary">
          {NAV_ITEMS.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              className={`nav-item ${page === id ? "active" : ""}`}
              onClick={() => setPage(id)}
            >
              <Icon size={15} />
              {label}
            </button>
          ))}
        </nav>

        <div className="sidebar-footer">
          <button
            className={`nav-item ${page === "settings" ? "active" : ""}`}
            onClick={() => setPage("settings")}
          >
            <Settings size={15} />
            Settings
          </button>
          <div className="health-pill">
            <span className="dot-green" />
            Daemon · Proxy active
          </div>
        </div>
      </aside>

      <main className="content">
        <header className="page-header">
          <h1 className="page-title">{page.charAt(0).toUpperCase() + page.slice(1)}</h1>
          <div className="row-actions">
            <button className="btn" onClick={() => setShowCmdK(true)}>
              ⌘K
            </button>
            <button className="btn" onClick={() => setShowMenuBar((v) => !v)}>
              Menu Bar
            </button>
            <button
              className="btn"
              onClick={() => setTheme((t) => (t === "light" ? "dark" : "light"))}
              aria-label="Toggle theme"
            >
              {theme === "light" ? <Moon size={14} /> : <Sun size={14} />}
            </button>
          </div>
        </header>

        {page === "tools" && (
          <>
            {showOnboarding && (
              <div className="row-card" style={{ marginBottom: 16 }}>
                <div>
                  <div className="row-title">Connect detected local agents</div>
                  <div className="row-sub">
                    Found Claude Code, Codex, and Gemini. Symlink shared skills &amp; coffer-guide in one click.
                  </div>
                </div>
                <div className="row-actions">
                  <button className="btn" onClick={() => setShowOnboarding(false)}>
                    Dismiss
                  </button>
                  <button className="btn primary" onClick={() => setShowOnboarding(false)}>
                    Sync Agents
                  </button>
                </div>
              </div>
            )}

            <div className="section-label">Custom HTTP Tools (TOML)</div>
            <div className="card-stack">
              {httpTools.map((tool) => (
                <div key={tool.group} className="row-card">
                  <div>
                    <div className="row-title">{tool.group}</div>
                    <div className="row-sub">{tool.toolCount} tools · ~/.coffer/vault/http-tools/{tool.group}.toml</div>
                  </div>
                  <div className="row-actions">
                    <div className="env-pills">
                      <button
                        className={`env-pill ${tool.activeEnv === "test" ? "active" : ""}`}
                        onClick={() => switchEnv(tool.group, "test")}
                      >
                        test
                      </button>
                      <button
                        className={`env-pill ${tool.activeEnv === "live" ? "active live" : ""}`}
                        onClick={() => switchEnv(tool.group, "live")}
                      >
                        LIVE
                      </button>
                    </div>
                    <span className={`badge ${tool.risk === "destructive" ? "amber" : ""}`}>
                      {tool.risk === "destructive" ? "destructive confirm" : tool.risk}
                    </span>
                  </div>
                </div>
              ))}
            </div>
          </>
        )}

        {page === "skills" && (
          <div className="row-card">
            <div>
              <div className="row-title">coffer-guide</div>
              <div className="row-sub">Auto-generated CLI-first skill + Knowledge TOC synced to Claude Code, Codex, Gemini.</div>
            </div>
            <span className="badge emerald">Synced</span>
          </div>
        )}

        {page === "knowledge" && (
          <div className="row-card">
            <div>
              <div className="row-title">~/.coffer/vault/knowledge/</div>
              <div className="row-sub">Pure Markdown docs edited in Obsidian or VS Code, indexed on demand.</div>
            </div>
            <button className="btn">Open Folder ↗</button>
          </div>
        )}

        {page === "secrets" && (
          <div className="row-card">
            <div>
              <div className="row-title mono">secret://jira-live-token</div>
              <div className="row-sub">XChaCha20-Poly1305 · Bound to jira.local · Touch ID required to reveal</div>
            </div>
            <span className="badge emerald">Encrypted</span>
          </div>
        )}

        {page === "providers" && (
          <div className="row-card">
            <div>
              <div className="row-title">Zero-Copy Local Proxy (127.0.0.1:38471)</div>
              <div className="row-sub">Anthropic · OpenAI · Gemini passthrough · 88% cache hit today</div>
            </div>
            <span className="badge emerald">Active</span>
          </div>
        )}

        {page === "channels" && (
          <div className="row-card">
            <div>
              <div className="row-title">Telegram &amp; External Channel Bridges</div>
              <div className="row-sub">Outbound-only Telegram polling + generic stdin/stdout NDJSON bridge protocol.</div>
            </div>
            <span className="badge">Ready</span>
          </div>
        )}

        {page === "settings" && (
          <div className="card-stack">
            <div className="row-card">
              <div>
                <div className="row-title">Connected Local Agents</div>
                <div className="row-sub">Claude Code · Codex · Gemini (declarative manifest)</div>
              </div>
              <span className="badge emerald">3 Connected</span>
            </div>
            <div className="row-card">
              <div>
                <div className="row-title">Vault Git Backup</div>
                <div className="row-sub">Push &amp; pull ~/.coffer/vault/ to your private Git repository</div>
              </div>
              <div className="row-actions">
                <button className="btn">Pull</button>
                <button className="btn primary">Vault Push ↑</button>
              </div>
            </div>
          </div>
        )}
      </main>

      {showMenuBar && (
        <MenuBarPopover
          approval={approval}
          sessions={sessions}
          onApprove={() => resolveApproval(true)}
          onDeny={() => resolveApproval(false)}
          onClose={() => setShowMenuBar(false)}
        />
      )}
      {showCmdK && <CommandPalette onSelect={setPage} onClose={() => setShowCmdK(false)} />}
    </div>
  );
}
