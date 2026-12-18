import { useEffect, useState } from "react";
import {
  ArrowDownToLine,
  ArrowUpFromLine,
  GitBranch,
  Moon,
  RefreshCw,
  Rocket,
  ShieldCheck,
  SlidersHorizontal,
  Sun,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import type {
  AgentStatusItem,
  ExperimentItem,
  ServiceStatus,
  StatusSnapshot,
  ThemeMode,
  UpdateCheckResult,
  VaultGitStatus,
} from "../types";
import { AgentBrandIcon } from "../components/BrandIcons";

export function SettingsPage({
  status,
  agents,
  vaultGit,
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
  theme: ThemeMode;
  onSetTheme: (mode: ThemeMode) => void;
  onSyncAgents: () => Promise<void>;
  onVaultPush: () => Promise<void>;
  onVaultPull: () => Promise<void>;
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [remoteUrl, setRemoteUrl] = useState(vaultGit.remote_url);
  const [busy, setBusy] = useState(false);
  const [serviceStatus, setServiceStatus] = useState<ServiceStatus | null>(null);
  const [experiments, setExperiments] = useState<ExperimentItem[]>([]);
  const [updateResult, setUpdateResult] = useState<UpdateCheckResult | null>(null);

  useEffect(() => {
    setRemoteUrl(vaultGit.remote_url);
  }, [vaultGit.remote_url]);

  useEffect(() => {
    let active = true;
    void (async () => {
      const [serviceRes, expRes] = await Promise.all([
        api<ServiceStatus>("/v1/service/login"),
        api<{ experiments: ExperimentItem[] }>("/v1/config/experiments"),
      ]);
      if (!active) return;
      if (serviceRes.ok && serviceRes.data) setServiceStatus(serviceRes.data);
      if (expRes.ok && expRes.data) setExperiments(expRes.data.experiments);
    })();
    return () => {
      active = false;
    };
  }, []);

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
    onToast(remoteUrl.trim() ? "Configured vault origin remote" : "Cleared vault origin remote");
    await onRefresh();
  }

  async function toggleService() {
    if (!serviceStatus) return;
    setBusy(true);
    const res = await api<ServiceStatus>("/v1/service/login", {
      method: "POST",
      body: JSON.stringify({ enabled: !serviceStatus.installed }),
    });
    setBusy(false);
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Failed to update LaunchAgent", "err");
      return;
    }
    setServiceStatus(res.data);
    onToast(res.data.installed ? "Daemon will start at login" : "LaunchAgent removed");
  }

  async function checkForUpdates() {
    const invoke = (window as unknown as { __TAURI_INTERNALS__?: { invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> } }).__TAURI_INTERNALS__?.invoke;
    if (invoke) {
      try {
        const result = (await invoke("update_check", {})) as UpdateCheckResult;
        setUpdateResult(result);
        onToast(result.available ? `Update available: ${result.latest_version}` : "Coffer is up to date");
        return;
      } catch (err) {
        onToast(err instanceof Error ? err.message : "Update check failed", "err");
        return;
      }
    }
    setUpdateResult({
      configured: false,
      current_version: status?.version ?? "dev",
      latest_version: null,
      available: false,
      status: "not_configured",
    });
    onToast("Update check is only configured in signed release builds");
  }

  async function toggleExperiment(item: ExperimentItem) {
    const res = await api<ExperimentItem>(
      `/v1/config/experiments/${encodeURIComponent(item.key)}`,
      { method: "POST", body: JSON.stringify({ enabled: !item.enabled }) },
    );
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Failed to update experiment", "err");
      return;
    }
    const updated = res.data;
    setExperiments((list) => list.map((entry) => (entry.key === updated.key ? updated : entry)));
    onToast(`${updated.key} ${updated.enabled ? "enabled" : "disabled"}`);
  }

  async function dryRunUninstall() {
    onToast("Preview clean uninstall with `coffer uninstall --dry-run`; vault is preserved unless --purge-vault");
  }

  return (
    <div className="page-container">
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

      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Rocket size={13} /> Startup & Updates
          </h2>
        </div>
        <div className="card-stack">
          <div className="card">
            <div className="card-row">
              <div>
                <h3 className="card-title">Start daemon at login</h3>
                <p className="card-sub mono">
                  {serviceStatus
                    ? `${serviceStatus.label} · ${serviceStatus.installed ? "installed" : "not installed"}`
                    : "Loading LaunchAgent status..."}
                </p>
              </div>
              <button type="button" className="btn sm" disabled={busy || !serviceStatus} onClick={toggleService}>
                {serviceStatus?.installed ? "Uninstall LaunchAgent" : "Install LaunchAgent"}
              </button>
            </div>
          </div>
          <div className="card">
            <div className="card-row">
              <div>
                <h3 className="card-title">Updates</h3>
                <p className="card-sub mono">
                  {updateResult
                    ? `${updateResult.status} · current ${updateResult.current_version}`
                    : `current ${status?.version ?? "dev"} · signed Ed25519 verification`}
                </p>
              </div>
              <div style={{ display: "flex", gap: 8 }}>
                <button type="button" className="btn sm" onClick={checkForUpdates}>
                  Check for Updates
                </button>
                {updateResult?.available && (
                  <button
                    type="button"
                    className="btn primary sm"
                    onClick={async () => {
                      if (!window.confirm("Download and install the signed update, then restart Coffer?")) return;
                      const invoke = (
                        window as unknown as {
                          __TAURI_INTERNALS__?: {
                            invoke?: (cmd: string, args?: Record<string, unknown>) => Promise<unknown>;
                          };
                        }
                      ).__TAURI_INTERNALS__?.invoke;
                      if (!invoke) {
                        onToast("Update install requires the signed Coffer.app bundle", "err");
                        return;
                      }
                      try {
                        const message = (await invoke("update_install", { yes: true })) as string;
                        onToast(message);
                      } catch (err) {
                        onToast(err instanceof Error ? err.message : "Update install failed", "err");
                      }
                    }}
                  >
                    Download & Restart
                  </button>
                )}
              </div>
            </div>
          </div>
        </div>
      </section>

      <section>
        <div className="section-head">
          <h2 className="section-title">
            <SlidersHorizontal size={13} /> Experiments
          </h2>
        </div>
        <div className="card-stack">
          {experiments.length === 0 ? (
            <div className="card">
              <p className="card-sub">No experiment flags loaded.</p>
            </div>
          ) : (
            experiments.map((item) => (
              <div key={item.key} className="card">
                <div className="card-row">
                  <div style={{ minWidth: 0 }}>
                    <h3 className="card-title mono">{item.key}</h3>
                    <p className="card-sub">{item.summary}</p>
                  </div>
                  <button type="button" className="btn sm" onClick={() => toggleExperiment(item)}>
                    {item.enabled ? "Disable" : "Enable"}
                  </button>
                </div>
              </div>
            ))
          )}
        </div>
      </section>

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
                  <h3 className="card-title">Security Tier</h3>
                  <p className="card-sub mono">{status?.security_tier ?? "dev_ephemeral"}</p>
                  <p className="card-sub">Audit history lives in SQLite; inspect with `coffer log`.</p>
                </div>
              </div>
            </div>
          </div>
          <div className="card">
            <div className="card-row">
              <div>
                <h3 className="card-title">Clean Uninstall</h3>
                <p className="card-sub">
                  Removes daemon, hosts and agent configs; preserves vault and master key unless explicitly purged.
                </p>
              </div>
              <button type="button" className="btn danger sm" onClick={dryRunUninstall}>
                <Trash2 size={13} /> Uninstall...
              </button>
            </div>
          </div>
        </div>
      </section>
    </div>
  );
}
