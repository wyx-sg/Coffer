import { useMemo, useState } from "react";
import {
  FileCode2,
  Globe,
  Play,
  Plus,
  Server,
  ShieldAlert,
  Sparkles,
  Terminal,
  Trash2,
  Wrench,
} from "lucide-react";
import { api } from "../api";
import type {
  AgentStatusItem,
  McpServerConfig,
  ThemeMode,
  ToolCallResponse,
  ToolSummary,
} from "../types";
import { AgentBrandIcon } from "../components/BrandIcons";
import { Drawer, Modal, ToggleSwitch } from "../components/UiPrimitives";

const SAMPLE_HTTP_TOML = `[group]
name = "github"
description = "GitHub repository and issue tools"
default_env = "test"

[env.test]
base_url = "https://httpbin.org"

[env.live]
base_url = "https://api.github.com"

[[tool]]
name = "get_status"
description = "Inspect service status (read-only)"
method = "GET"
path = "/get"
risk = "read"

[[tool]]
name = "delete_release"
description = "Delete a production release tag"
method = "DELETE"
path = "/anything/releases/{tag}"
risk = "destructive"
`;

export function ToolsPage({
  tools,
  mcpServers,
  agents,
  theme,
  onRefresh,
  onSyncAgents,
  onToast,
}: {
  tools: ToolSummary[];
  mcpServers: McpServerConfig[];
  agents: AgentStatusItem[];
  theme: ThemeMode;
  onRefresh: () => Promise<void>;
  onSyncAgents: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [onboardingDismissed, setOnboardingDismissed] = useState(false);
  const [showMcpModal, setShowMcpModal] = useState(false);
  const [mcpName, setMcpName] = useState("");
  const [mcpTransport, setMcpTransport] = useState<"stdio" | "http">("stdio");
  const [mcpCommand, setMcpCommand] = useState("npx");
  const [mcpArgs, setMcpArgs] = useState("-y @modelcontextprotocol/server-filesystem .");
  const [mcpUrl, setMcpUrl] = useState("https://mcp.linear.app/mcp");

  const [tomlModal, setTomlModal] = useState<{
    mode: "create" | "edit";
    filename: string;
    content: string;
    error?: string;
  } | null>(null);

  const [testTool, setTestTool] = useState<ToolSummary | null>(null);
  const [testArgs, setTestArgs] = useState("{}");
  const [testOutput, setTestOutput] = useState<ToolCallResponse | { error: string } | null>(null);
  const [busy, setBusy] = useState(false);

  const groupedTools = useMemo(() => {
    const map = new Map<string, ToolSummary[]>();
    for (const t of tools) {
      const list = map.get(t.group) ?? [];
      list.push(t);
      map.set(t.group, list);
    }
    return Array.from(map.entries());
  }, [tools]);

  const installedAgents = agents.filter((a) => a.installed);

  async function saveMcp(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    const payload =
      mcpTransport === "stdio"
        ? {
            name: mcpName.trim(),
            enabled: true,
            transport: "stdio",
            command: mcpCommand.trim(),
            args: mcpArgs.trim() ? mcpArgs.trim().split(/\s+/) : [],
            env: {},
          }
        : {
            name: mcpName.trim(),
            enabled: true,
            transport: "http",
            url: mcpUrl.trim(),
            headers: {},
          };
    const res = await api("/v1/mcp", { method: "POST", body: JSON.stringify(payload) });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to save MCP server", "err");
      return;
    }
    setShowMcpModal(false);
    setMcpName("");
    onToast(`Saved MCP server "${payload.name}" to vault/mcp.toml`);
    await onRefresh();
  }

  async function toggleMcp(name: string) {
    const res = await api(`/v1/mcp/${encodeURIComponent(name)}/toggle`, { method: "POST" });
    if (res.ok) {
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to toggle MCP server", "err");
    }
  }

  async function deleteMcp(name: string) {
    const res = await api(`/v1/mcp/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      onToast(`Removed MCP server "${name}"`);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to delete MCP server", "err");
    }
  }

  async function openEditToml(group: string) {
    const res = await api<{ group: string; filename: string; toml_content: string }>(
      `/v1/tools/group/${encodeURIComponent(group)}`,
    );
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Failed to load group TOML", "err");
      return;
    }
    setTomlModal({
      mode: "edit",
      filename: res.data.filename.replace(/\.toml$/, ""),
      content: res.data.toml_content,
    });
  }

  async function saveToml(e: React.FormEvent) {
    e.preventDefault();
    if (!tomlModal) return;
    setBusy(true);
    const res = await api<{ group: string; tool_count: number }>("/v1/tools/group", {
      method: "POST",
      body: JSON.stringify({
        filename: tomlModal.filename,
        toml_content: tomlModal.content,
      }),
    });
    setBusy(false);
    if (!res.ok) {
      setTomlModal({ ...tomlModal, error: res.error?.message ?? "Invalid TOML" });
      return;
    }
    setTomlModal(null);
    onToast(`Saved ${res.data?.group} (${res.data?.tool_count ?? 0} tools)`);
    await onRefresh();
  }

  async function deleteGroup(group: string) {
    const res = await api(`/v1/tools/group/${encodeURIComponent(group)}`, { method: "DELETE" });
    if (res.ok) {
      onToast(`Deleted HTTP tool group "${group}"`);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to delete tool group", "err");
    }
  }

  async function switchEnv(group: string, env: string) {
    const res = await api(`/v1/tools/${encodeURIComponent(group)}/env`, {
      method: "POST",
      body: JSON.stringify({ env }),
    });
    if (res.ok) {
      onToast(`Switched ${group} to ${env.toUpperCase()}`);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to switch environment", "err");
    }
  }

  async function runToolTest(dryRun: boolean) {
    if (!testTool) return;
    let parsedArgs: Record<string, unknown> = {};
    try {
      parsedArgs = testArgs.trim() ? JSON.parse(testArgs) : {};
    } catch {
      setTestOutput({ error: "Arguments must be valid JSON (e.g. {\"tag\":\"v1.0\"})" });
      return;
    }
    setBusy(true);
    const res = await api<ToolCallResponse>("/v1/tools/call", {
      method: "POST",
      body: JSON.stringify({
        name: testTool.name,
        args: parsedArgs,
        dry_run: dryRun,
      }),
    });
    setBusy(false);
    if (res.ok && res.data) {
      setTestOutput(res.data);
    } else {
      setTestOutput({
        error: `${res.error?.error_code ?? "error"}: ${res.error?.message ?? "Call failed"}`,
      });
      if (res.error?.error_code === "approval_required") {
        onToast("Queued in Touch ID Approval Inbox (open Menu Bar)", "ok");
        await onRefresh();
      }
    }
  }

  return (
    <div className="page-container">
      {!onboardingDismissed && tools.length === 0 && mcpServers.length === 0 && (
        <div className="card" style={{ borderColor: "rgba(67, 83, 216, 0.28)" }}>
          <div className="card-row">
            <div className="card-head">
              <div className="icon-tile" style={{ background: "var(--accent-soft)", color: "var(--accent-text)" }}>
                <Sparkles size={18} />
              </div>
              <div>
                <h3 className="card-title">Connect your local coding agents</h3>
                <p className="card-sub">
                  Detected {installedAgents.length} local agent{installedAgents.length === 1 ? "" : "s"} — symlink{" "}
                  <span className="mono">coffer-guide</span> in one click so agents discover tools on demand.
                </p>
              </div>
            </div>
            <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
              <button type="button" className="btn primary sm" onClick={onSyncAgents}>
                Sync Agents
              </button>
              <button
                type="button"
                className="btn ghost sm"
                onClick={() => setOnboardingDismissed(true)}
              >
                Dismiss
              </button>
            </div>
          </div>
          {installedAgents.length > 0 && (
            <div className="meta-line">
              {installedAgents.map((a) => (
                <span key={a.id} className="avatar-chip">
                  <AgentBrandIcon agentId={a.id} theme={theme} size={14} />
                  {a.display_name}
                </span>
              ))}
            </div>
          )}
        </div>
      )}

      {/* Section 1: MCP Servers */}
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Server size={13} /> MCP Servers ({mcpServers.length})
          </h2>
          <button
            type="button"
            className="btn primary sm"
            onClick={() => setShowMcpModal(true)}
          >
            <Plus size={14} /> Add MCP Server
          </button>
        </div>

        {mcpServers.length === 0 ? (
          <div className="empty-card">
            <Server size={22} style={{ color: "var(--text-muted)" }} />
            <div>
              <div className="card-title">No MCP servers configured</div>
              <p className="card-sub">Connect stdio or Streamable HTTP MCP servers directly into vault/mcp.toml.</p>
            </div>
            <button type="button" className="btn sm" onClick={() => setShowMcpModal(true)}>
              <Plus size={13} /> Add MCP Server
            </button>
          </div>
        ) : (
          <div className="card-grid">
            {mcpServers.map((srv) => {
              const enabled = srv.enabled ?? true;
              return (
                <div key={srv.name} className="card interactive">
                  <div className="card-row">
                    <div className="card-head">
                      <div className="icon-tile">
                        {srv.transport === "stdio" ? (
                          <Terminal size={17} style={{ color: "var(--accent-text)" }} />
                        ) : (
                          <Globe size={17} style={{ color: "var(--emerald)" }} />
                        )}
                      </div>
                      <div style={{ minWidth: 0 }}>
                        <h3 className="card-title">{srv.name}</h3>
                        <p className="card-sub mono">
                          {srv.transport === "stdio"
                            ? `${srv.command} ${(srv.args ?? []).join(" ")}`.trim()
                            : srv.url}
                        </p>
                      </div>
                    </div>
                    <ToggleSwitch
                      checked={enabled}
                      onChange={() => toggleMcp(srv.name)}
                      label={`Toggle ${srv.name}`}
                    />
                  </div>
                  <div className="card-row" style={{ marginTop: 14 }}>
                    <div style={{ display: "flex", gap: 6 }}>
                      <span className="badge accent">{srv.transport.toUpperCase()}</span>
                      <span className={`badge ${enabled ? "emerald" : ""}`}>
                        {enabled ? "Active" : "Paused"}
                      </span>
                    </div>
                    <button
                      type="button"
                      className="btn ghost sm"
                      aria-label={`Delete ${srv.name}`}
                      onClick={() => deleteMcp(srv.name)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Section 2: Custom HTTP Tools */}
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Wrench size={13} /> Custom HTTP Tools ({tools.length})
          </h2>
          <button
            type="button"
            className="btn primary sm"
            onClick={() =>
              setTomlModal({ mode: "create", filename: "github", content: SAMPLE_HTTP_TOML })
            }
          >
            <Plus size={14} /> New HTTP Tool
          </button>
        </div>

        {groupedTools.length === 0 ? (
          <div className="empty-card">
            <FileCode2 size={22} style={{ color: "var(--text-muted)" }} />
            <div>
              <div className="card-title">No declarative HTTP tool groups yet</div>
              <p className="card-sub">
                Author multi-environment <span className="mono">[test | LIVE]</span> HTTP tools with fail-closed risk guards.
              </p>
            </div>
            <button
              type="button"
              className="btn sm"
              onClick={() =>
                setTomlModal({ mode: "create", filename: "github", content: SAMPLE_HTTP_TOML })
              }
            >
              <Plus size={13} /> New HTTP Tool
            </button>
          </div>
        ) : (
          <div className="card-stack">
            {groupedTools.map(([group, items]) => {
              const first = items[0];
              const envs = first?.available_envs ?? ["test", "live"];
              const activeEnv = first?.active_env ?? "test";
              return (
                <div key={group} className="card">
                  <div className="card-row" style={{ marginBottom: 12 }}>
                    <div className="card-head">
                      <div className="icon-tile">
                        <Wrench size={17} style={{ color: "var(--accent-text)" }} />
                      </div>
                      <div>
                        <h3 className="card-title">{group}</h3>
                        <p className="card-sub">
                          {items.length} endpoint{items.length === 1 ? "" : "s"} · vault/http-tools/{group}.toml
                        </p>
                      </div>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                      <div className="env-segmented" role="group" aria-label={`${group} environment`}>
                        {envs.map((env) => {
                          const isLive = env.toLowerCase() === "live" || env.toLowerCase() === "prod";
                          const isActive = env === activeEnv;
                          return (
                            <button
                              key={env}
                              type="button"
                              className={`env-seg-btn ${isActive ? "active" : ""} ${isLive ? "live" : ""}`}
                              onClick={() => switchEnv(group, env)}
                            >
                              {isLive ? "LIVE" : env}
                            </button>
                          );
                        })}
                      </div>
                      <button type="button" className="btn sm" onClick={() => openEditToml(group)}>
                        <FileCode2 size={13} /> Edit TOML
                      </button>
                      <button
                        type="button"
                        className="btn ghost sm"
                        aria-label={`Delete group ${group}`}
                        onClick={() => deleteGroup(group)}
                      >
                        <Trash2 size={13} />
                      </button>
                    </div>
                  </div>

                  <div className="card-stack" style={{ gap: 8 }}>
                    {items.map((tool) => (
                      <div
                        key={tool.name}
                        className="card-row"
                        style={{
                          padding: "10px 12px",
                          borderRadius: 10,
                          background: "var(--bg-sunken)",
                          border: "1px solid var(--border)",
                        }}
                      >
                        <div style={{ minWidth: 0 }}>
                          <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                            <span className="mono" style={{ fontWeight: 600, fontSize: 12.5 }}>
                              {tool.name}
                            </span>
                            <span
                              className={`badge ${
                                tool.risk === "destructive"
                                  ? "crimson"
                                  : tool.risk === "write"
                                    ? "amber"
                                    : "emerald"
                              }`}
                            >
                              {tool.risk === "destructive" && <ShieldAlert size={11} />}
                              {tool.risk}
                            </span>
                          </div>
                          <div className="card-sub">{tool.description}</div>
                        </div>
                        <button
                          type="button"
                          className="btn sm"
                          onClick={() => {
                            setTestTool(tool);
                            setTestArgs("{}");
                            setTestOutput(null);
                          }}
                        >
                          <Play size={12} /> Test
                        </button>
                      </div>
                    ))}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Add MCP Server Modal */}
      {showMcpModal && (
        <Modal
          title="Add MCP Server"
          subtitle="Persists directly to ~/.coffer-v2/vault/mcp.toml"
          onClose={() => setShowMcpModal(false)}
        >
          <form onSubmit={saveMcp} style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div className="field">
              <label className="field-label">Server Name</label>
              <input
                className="input"
                placeholder="playwright"
                value={mcpName}
                onChange={(e) => setMcpName(e.target.value)}
                required
              />
            </div>

            <div className="field">
              <label className="field-label">Transport</label>
              <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
                {(["stdio", "http"] as const).map((t) => (
                  <button
                    key={t}
                    type="button"
                    className={`protocol-pill ${mcpTransport === t ? "active" : ""}`}
                    style={{ flexDirection: "row", justifyContent: "center", padding: "9px 12px" }}
                    onClick={() => setMcpTransport(t)}
                  >
                    {t === "stdio" ? <Terminal size={15} /> : <Globe size={15} />}
                    {t === "stdio" ? "Stdio Subprocess" : "Streamable HTTP"}
                  </button>
                ))}
              </div>
            </div>

            {mcpTransport === "stdio" ? (
              <>
                <div className="field">
                  <label className="field-label">Command</label>
                  <input
                    className="input mono"
                    value={mcpCommand}
                    onChange={(e) => setMcpCommand(e.target.value)}
                    required
                  />
                </div>
                <div className="field">
                  <label className="field-label">Arguments (space-separated)</label>
                  <input
                    className="input mono"
                    value={mcpArgs}
                    onChange={(e) => setMcpArgs(e.target.value)}
                  />
                </div>
              </>
            ) : (
              <div className="field">
                <label className="field-label">Endpoint URL</label>
                <input
                  className="input mono"
                  value={mcpUrl}
                  onChange={(e) => setMcpUrl(e.target.value)}
                  required
                />
              </div>
            )}

            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 4 }}>
              <button type="button" className="btn ghost" onClick={() => setShowMcpModal(false)}>
                Cancel
              </button>
              <button type="submit" className="btn primary" disabled={busy}>
                Save Server
              </button>
            </div>
          </form>
        </Modal>
      )}

      {/* Create / Edit HTTP Tool TOML Modal */}
      {tomlModal && (
        <Modal
          title={tomlModal.mode === "create" ? "New HTTP Tool Group" : `Edit ${tomlModal.filename}.toml`}
          subtitle="Declarative TOML validated by Rust before writing to vault/http-tools/"
          wide
          onClose={() => setTomlModal(null)}
        >
          <form onSubmit={saveToml} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="field">
              <label className="field-label">Filename (without .toml)</label>
              <input
                className="input mono"
                value={tomlModal.filename}
                onChange={(e) => setTomlModal({ ...tomlModal, filename: e.target.value })}
                disabled={tomlModal.mode === "edit"}
                required
              />
            </div>
            <div className="field">
              <label className="field-label">TOML Definition</label>
              <textarea
                className="textarea mono"
                style={{ minHeight: 260, fontSize: 12 }}
                value={tomlModal.content}
                onChange={(e) => setTomlModal({ ...tomlModal, content: e.target.value, error: undefined })}
                required
              />
            </div>
            {tomlModal.error && (
              <div className="badge crimson wrap-anywhere" style={{ borderRadius: 10, padding: "8px 12px" }}>
                {tomlModal.error}
              </div>
            )}
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" className="btn ghost" onClick={() => setTomlModal(null)}>
                Cancel
              </button>
              <button type="submit" className="btn primary" disabled={busy}>
                Validate & Save TOML
              </button>
            </div>
          </form>
        </Modal>
      )}

      {/* Dry-Run & Live Call Drawer */}
      {testTool && (
        <Drawer
          title={testTool.name}
          subtitle={`${testTool.group} · active env: ${testTool.active_env.toUpperCase()} · risk: ${testTool.risk}`}
          onClose={() => setTestTool(null)}
        >
          <p className="card-sub" style={{ fontSize: 13 }}>{testTool.description}</p>
          <div className="field">
            <label className="field-label">JSON Arguments</label>
            <textarea
              className="textarea mono"
              style={{ minHeight: 100 }}
              value={testArgs}
              onChange={(e) => setTestArgs(e.target.value)}
            />
          </div>
          <div style={{ display: "flex", gap: 8 }}>
            <button type="button" className="btn" disabled={busy} onClick={() => runToolTest(true)}>
              Dry-Run Preview
            </button>
            <button
              type="button"
              className={`btn ${testTool.risk === "destructive" ? "danger" : "primary"}`}
              disabled={busy}
              onClick={() => runToolTest(false)}
            >
              <Play size={13} /> Execute Call
            </button>
          </div>
          {testOutput && (
            <div className="field">
              <label className="field-label">Daemon Response</label>
              <pre className="code-block mono">{JSON.stringify(testOutput, null, 2)}</pre>
            </div>
          )}
        </Drawer>
      )}
    </div>
  );
}
