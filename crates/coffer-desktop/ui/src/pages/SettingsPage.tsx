import { useEffect, useState } from "react";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  GitBranch,
  Moon,
  RefreshCw,
  ScrollText,
  ShieldCheck,
  Sun,
} from "lucide-react";
import { api } from "../api";
import type {
  AgentStatusItem,
  AuditLogEntry,
  StatusSnapshot,
  ThemeMode,
  VaultGitStatus,
} from "../types";
import { AgentBrandIcon } from "../components/BrandIcons";
import { Drawer, formatRelativeTs } from "../components/UiPrimitives";

export function SettingsPage({
  status,
  agents,
  vaultGit,
  auditEntries,
  theme,
  onSetTheme,
  onSyncAgents,
  onVaultPush,
  onVaultPull,
  onRefresh,
  onToast,
}: {
  status: StatusSnapshot | null;
  agents: AgentStatusItem[];
  vaultGit: VaultGitStatus;
  auditEntries: AuditLogEntry[];
  theme: ThemeMode;
  onSetTheme: (mode: ThemeMode) => void;
  onSyncAgents: () => Promise<void>;
  onVaultPush: () => Promise<void>;
  onVaultPull: () => Promise<void>;
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [remoteUrl, setRemoteUrl] = useState(vaultGit.remote_url);
  const [auditOpen, setAuditOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setRemoteUrl(vaultGit.remote_url);
  }, [vaultGit.remote_url]);

  async function saveRemote(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    const res = await api<VaultGitStatus>("/v1/vault/git/remote", {
      method: "POST",
      body: JSON.stringify({ remote_url: remoteUrl.trim() }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to update Git remote", "err");
      return;
    }
    onToast(
      remoteUrl.trim()
        ? `Configured vault origin remote`
        : "Cleared vault origin remote",
    );
    await onRefresh();
  }

  return (
    <div className="page-container">
      {/* Connected Local Agents */}
      <section>
        <div className="section-head">
          <h2 className="section-title">Connected Local Agents</h2>
          <button type="button" className="btn primary sm" onClick={onSyncAgents}>
            <RefreshCw size={13} /> Sync All Agents
          </button>
        </div>

        <div className="card-grid">
          {agents.map((agent) => (
            <div key={agent.id} className="card interactive">
              <div className="card-row">
                <div className="card-head">
                  <div className="icon-tile">
                    <AgentBrandIcon agentId={agent.id} theme={theme} size={22} />
                  </div>
                  <div style={{ minWidth: 0 }}>
                    <h3 className="card-title">{agent.display_name}</h3>
                    <p className="card-sub mono">{agent.skills_dir}</p>
                  </div>
                </div>
              </div>
              <div className="meta-line">
                <span className={`badge ${agent.installed ? "emerald" : ""}`}>
                  {agent.installed ? "Detected" : "Not Installed"}
                </span>
                {agent.installed && (
                  <span className="badge accent">
                    {agent.synced_skills} skill{agent.synced_skills === 1 ? "" : "s"} symlinked
                  </span>
                )}
              </div>
            </div>
          ))}
        </div>
      </section>

      {/* Vault Git Backup */}
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <GitBranch size={13} /> Vault Git Backup
          </h2>
          <span className={`badge ${vaultGit.initialized ? "emerald" : ""}`}>
            {vaultGit.initialized ? "Git Initialized" : "Local Only"}
          </span>
        </div>

        <div className="card">
          <form onSubmit={saveRemote} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="field">
              <label className="field-label">Private Git Remote URL (origin)</label>
              <div style={{ display: "flex", gap: 8 }}>
                <input
                  className="input mono"
                  placeholder="git@github.com:you/coffer-vault.git"
                  value={remoteUrl}
                  onChange={(e) => setRemoteUrl(e.target.value)}
                />
                <button type="submit" className="btn" disabled={busy}>
                  Save Remote
                </button>
              </div>
            </div>
            <div className="card-row" style={{ paddingTop: 4 }}>
              <span className="card-sub mono">
                Vault path: {status?.home_dir ?? "~/.coffer-v2"}/vault
              </span>
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="btn sm" onClick={onVaultPull}>
                  <ArrowDownToLine size={13} /> Vault Pull
                </button>
                <button type="button" className="btn primary sm" onClick={onVaultPush}>
                  <ArrowUpFromLine size={13} /> Vault Push
                </button>
              </div>
            </div>
          </form>
        </div>
      </section>

      {/* Appearance & Security Audit */}
      <section>
        <div className="section-head">
          <h2 className="section-title">Appearance & Security</h2>
        </div>

        <div className="card-stack">
          <div className="card">
            <div className="card-row">
              <div>
                <h3 className="card-title">Theme</h3>
                <p className="card-sub">Warm Stone light and Obsidian dark native macOS surfaces.</p>
              </div>
              <div className="env-segmented">
                <button
                  type="button"
                  className={`env-seg-btn ${theme === "light" ? "active" : ""}`}
                  style={{ display: "inline-flex", alignItems: "center", gap: 5 }}
                  onClick={() => onSetTheme("light")}
                >
                  <Sun size={12} /> Light
                </button>
                <button
                  type="button"
                  className={`env-seg-btn ${theme === "dark" ? "active" : ""}`}
                  style={{ display: "inline-flex", alignItems: "center", gap: 5 }}
                  onClick={() => onSetTheme("dark")}
                >
                  <Moon size={12} /> Dark
                </button>
              </div>
            </div>
          </div>

          <div className="card">
            <div className="card-row">
              <div className="card-head">
                <div className="icon-tile">
                  <ShieldCheck size={18} style={{ color: "var(--emerald)" }} />
                </div>
                <div>
                  <h3 className="card-title">Security Tier & Audit Trail</h3>
                  <p className="card-sub mono">
                    {status?.security_tier ?? "dev_ephemeral"} · {auditEntries.length} recent audit events
                  </p>
                </div>
              </div>
              <button type="button" className="btn sm" onClick={() => setAuditOpen(true)}>
                <ScrollText size={13} /> View Audit Log
              </button>
            </div>
          </div>
        </div>
      </section>

      {auditOpen && (
        <Drawer
          title="Security Audit Log"
          subtitle="Recent local operations recorded in runs.db (SQLite WAL)"
          onClose={() => setAuditOpen(false)}
        >
          {auditEntries.length === 0 ? (
            <p className="card-sub">No audit entries recorded yet.</p>
          ) : (
            <div className="card-stack" style={{ gap: 8 }}>
              {auditEntries.map((ev) => (
                <div
                  key={ev.id}
                  style={{
                    padding: "10px 12px",
                    borderRadius: 10,
                    background: "var(--bg-sunken)",
                    border: "1px solid var(--border)",
                  }}
                >
                  <div className="card-row">
                    <span className="mono" style={{ fontWeight: 600, fontSize: 12 }}>
                      {ev.action}
                    </span>
                    <span className="card-sub">{formatRelativeTs(ev.ts)}</span>
                  </div>
                  <div className="card-sub mono wrap-anywhere" style={{ marginTop: 4 }}>
                    target: {ev.target} · outcome: {ev.outcome}
                    {ev.detail ? ` · ${ev.detail}` : ""}
                  </div>
                </div>
              ))}
            </div>
          )}
        </Drawer>
      )}
    </div>
  );
}
