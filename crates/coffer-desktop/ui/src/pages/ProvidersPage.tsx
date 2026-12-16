import { useState } from "react";
import { Activity, KeyRound, Pencil, Plus, Trash2 } from "lucide-react";
import { api } from "../api";
import type {
  ProviderEntry,
  ProviderKind,
  SecretDetailItem,
  ThemeMode,
  UsageSummary,
} from "../types";
import { ProviderBrandIcon } from "../components/BrandIcons";
import { formatNumber, Modal, ToggleSwitch } from "../components/UiPrimitives";

const PROTOCOLS: { kind: ProviderKind; label: string; defaultUrl: string; defaultName: string }[] = [
  {
    kind: "anthropic",
    label: "Anthropic",
    defaultUrl: "https://api.anthropic.com",
    defaultName: "anthropic",
  },
  {
    kind: "openai",
    label: "OpenAI",
    defaultUrl: "https://api.openai.com/v1",
    defaultName: "openai",
  },
  {
    kind: "gemini",
    label: "Gemini",
    defaultUrl: "https://generativelanguage.googleapis.com",
    defaultName: "gemini",
  },
];

export function ProvidersPage({
  providers,
  secrets,
  usage,
  theme,
  onRefresh,
  onToast,
}: {
  providers: ProviderEntry[];
  secrets: SecretDetailItem[];
  usage: UsageSummary | null;
  theme: ThemeMode;
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [modalOpen, setModalOpen] = useState(false);
  const [kind, setKind] = useState<ProviderKind>("anthropic");
  const [name, setName] = useState("anthropic");
  const [baseUrl, setBaseUrl] = useState("https://api.anthropic.com");
  const [secretMode, setSecretMode] = useState<"existing" | "new">(
    secrets.length > 0 ? "existing" : "new",
  );
  const [secretName, setSecretName] = useState(secrets[0]?.name ?? "anthropic-api-key");
  const [secretValue, setSecretValue] = useState("");
  const [busy, setBusy] = useState(false);

  function openNewModal(initialKind: ProviderKind = "anthropic") {
    const proto = PROTOCOLS.find((p) => p.kind === initialKind) ?? PROTOCOLS[0];
    setKind(proto.kind);
    setName(proto.defaultName);
    setBaseUrl(proto.defaultUrl);
    setSecretMode(secrets.length > 0 ? "existing" : "new");
    setSecretName(secrets[0]?.name ?? `${proto.kind}-api-key`);
    setSecretValue("");
    setModalOpen(true);
  }

  function openEditModal(entry: ProviderEntry) {
    setKind(entry.kind);
    setName(entry.name);
    setBaseUrl(entry.base_url);
    const bare = entry.secret.replace(/^secret:\/\//, "");
    setSecretMode("existing");
    setSecretName(bare);
    setSecretValue("");
    setModalOpen(true);
  }

  function selectProtocol(next: ProviderKind) {
    const prevProto = PROTOCOLS.find((p) => p.kind === kind);
    const nextProto = PROTOCOLS.find((p) => p.kind === next) ?? PROTOCOLS[0];
    setKind(next);
    if (!name || name === prevProto?.defaultName) setName(nextProto.defaultName);
    if (!baseUrl || baseUrl === prevProto?.defaultUrl) setBaseUrl(nextProto.defaultUrl);
    if (secretMode === "new" && (!secretName || secretName.endsWith("-api-key"))) {
      setSecretName(`${next}-api-key`);
    }
  }

  async function saveProvider(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    const res = await api("/v1/providers", {
      method: "POST",
      body: JSON.stringify({
        name: name.trim(),
        kind,
        base_url: baseUrl.trim(),
        secret: secretName.trim().startsWith("secret://")
          ? secretName.trim()
          : `secret://${secretName.trim()}`,
        enabled: true,
        secret_value: secretMode === "new" && secretValue.trim() ? secretValue.trim() : undefined,
      }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to save provider", "err");
      return;
    }
    setModalOpen(false);
    onToast(`Saved provider "${name.trim()}" to vault/providers.toml`);
    await onRefresh();
  }

  async function toggleProvider(providerName: string) {
    const res = await api(`/v1/providers/${encodeURIComponent(providerName)}/toggle`, {
      method: "POST",
    });
    if (res.ok) await onRefresh();
    else onToast(res.error?.message ?? "Failed to toggle provider", "err");
  }

  async function deleteProvider(providerName: string) {
    const res = await api(`/v1/providers/${encodeURIComponent(providerName)}`, {
      method: "DELETE",
    });
    if (res.ok) {
      onToast(`Removed provider "${providerName}"`);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to delete provider", "err");
    }
  }

  const totalTokens = (usage?.input_tokens ?? 0) + (usage?.output_tokens ?? 0);
  const cachePct = Math.min(100, Math.max(0, usage?.cache_hit_ratio_pct ?? 0));

  return (
    <div className="page-container">
      {/* Compact Real Proxy Token & Cache Hit Visualizer Bar */}
      <div className="telemetry-strip">
        <div className="telemetry-row">
          <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
            <Activity size={15} style={{ color: "var(--accent-text)" }} />
            <span style={{ fontWeight: 650, fontSize: 13 }}>Zero-Copy Local Proxy</span>
            <span className="badge mono">127.0.0.1:38471</span>
          </div>
          <div className="telemetry-metrics">
            <div className="metric-inline">
              <span className="metric-val">{formatNumber(usage?.requests ?? 0)}</span>
              <span className="metric-lbl">reqs</span>
            </div>
            <div className="metric-inline">
              <span className="metric-val">{formatNumber(totalTokens)}</span>
              <span className="metric-lbl">tokens</span>
            </div>
            <div className="metric-inline">
              <span className="metric-val" style={{ color: "var(--emerald)" }}>
                {cachePct.toFixed(1)}%
              </span>
              <span className="metric-lbl">cache hit</span>
            </div>
            <div className="metric-inline">
              <span className="metric-val">{Math.round(usage?.avg_latency_ms ?? 0)}ms</span>
              <span className="metric-lbl">avg TTFT</span>
            </div>
          </div>
        </div>
        <div className="cache-bar-track" title={`Cache hit ratio ${cachePct.toFixed(1)}%`}>
          <div className="cache-bar-fill" style={{ width: `${Math.max(cachePct, totalTokens > 0 ? 4 : 0)}%` }} />
        </div>
      </div>

      {/* Configured Providers */}
      <section>
        <div className="section-head">
          <h2 className="section-title">Configured Providers ({providers.length})</h2>
          <button type="button" className="btn primary sm" onClick={() => openNewModal("anthropic")}>
            <Plus size={14} /> Add Provider
          </button>
        </div>

        {providers.length === 0 ? (
          <div className="empty-card">
            <div style={{ display: "flex", gap: 14, marginBottom: 4 }}>
              <ProviderBrandIcon kind="anthropic" theme={theme} size={24} />
              <ProviderBrandIcon kind="openai" theme={theme} size={24} />
              <ProviderBrandIcon kind="gemini" theme={theme} size={24} />
            </div>
            <div className="card-title">Route Anthropic, OpenAI, or Gemini through Coffer</div>
            <p className="card-sub">
              Keys stay encrypted in <span className="mono">secret://</span> and are injected in memory at request time.
            </p>
            <button type="button" className="btn primary sm" onClick={() => openNewModal("anthropic")}>
              <Plus size={14} /> Add Provider
            </button>
          </div>
        ) : (
          <div className="card-grid">
            {providers.map((p) => {
              const enabled = p.enabled ?? true;
              const protoLabel =
                p.kind === "anthropic" ? "Anthropic" : p.kind === "openai" ? "OpenAI" : "Gemini";
              return (
                <div key={p.name} className="card interactive">
                  <div className="card-row">
                    <div className="card-head">
                      <div className="icon-tile">
                        <ProviderBrandIcon kind={p.kind} theme={theme} size={22} />
                      </div>
                      <div style={{ minWidth: 0 }}>
                        <h3 className="card-title">{p.name}</h3>
                        <p className="card-sub mono">{p.base_url}</p>
                      </div>
                    </div>
                    <ToggleSwitch
                      checked={enabled}
                      onChange={() => toggleProvider(p.name)}
                      label={`Toggle ${p.name}`}
                    />
                  </div>

                  <div className="meta-line">
                    <span className="badge accent">{protoLabel}</span>
                    <span className="badge mono">
                      <KeyRound size={11} /> {p.secret}
                    </span>
                    <span className={`badge ${enabled ? "emerald" : ""}`}>
                      {enabled ? "Routing" : "Paused"}
                    </span>
                  </div>

                  <div className="card-row" style={{ marginTop: 14, justifyContent: "flex-end", gap: 6 }}>
                    <button type="button" className="btn ghost sm" onClick={() => openEditModal(p)}>
                      <Pencil size={13} /> Edit
                    </button>
                    <button
                      type="button"
                      className="btn ghost sm"
                      aria-label={`Delete ${p.name}`}
                      onClick={() => deleteProvider(p.name)}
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

      {modalOpen && (
        <Modal
          title="Add Provider"
          subtitle="Select one of the 3 wire protocols and bind an encrypted secret://"
          onClose={() => setModalOpen(false)}
        >
          <form onSubmit={saveProvider} style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div className="field">
              <label className="field-label">Wire Protocol</label>
              <div className="protocol-grid">
                {PROTOCOLS.map((proto) => (
                  <button
                    key={proto.kind}
                    type="button"
                    className={`protocol-pill ${kind === proto.kind ? "active" : ""}`}
                    onClick={() => selectProtocol(proto.kind)}
                  >
                    <ProviderBrandIcon kind={proto.kind} theme={theme} size={22} />
                    <span>{proto.label}</span>
                  </button>
                ))}
              </div>
            </div>

            <div className="field">
              <label className="field-label">Provider Name</label>
              <input
                className="input"
                placeholder="anthropic"
                value={name}
                onChange={(e) => setName(e.target.value)}
                required
              />
            </div>

            <div className="field">
              <label className="field-label">Base URL (default or custom gateway)</label>
              <input
                className="input mono"
                value={baseUrl}
                onChange={(e) => setBaseUrl(e.target.value)}
                required
              />
            </div>

            <div className="field">
              <div className="card-row">
                <label className="field-label">Encrypted Credential (secret://)</label>
                <div style={{ display: "flex", gap: 6 }}>
                  <button
                    type="button"
                    className={`btn sm ${secretMode === "existing" ? "primary" : "ghost"}`}
                    onClick={() => setSecretMode("existing")}
                  >
                    Bind Existing
                  </button>
                  <button
                    type="button"
                    className={`btn sm ${secretMode === "new" ? "primary" : "ghost"}`}
                    onClick={() => setSecretMode("new")}
                  >
                    Create New
                  </button>
                </div>
              </div>

              {secretMode === "existing" && secrets.length > 0 ? (
                <select
                  className="select mono"
                  value={secretName}
                  onChange={(e) => setSecretName(e.target.value)}
                >
                  {secrets.map((s) => (
                    <option key={s.name} value={s.name}>
                      {s.uri}
                    </option>
                  ))}
                </select>
              ) : (
                <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
                  <input
                    className="input mono"
                    placeholder="anthropic-api-key"
                    value={secretName}
                    onChange={(e) => setSecretName(e.target.value)}
                    required
                  />
                  {secretMode === "new" && (
                    <input
                      className="input mono"
                      type="password"
                      placeholder="sk-ant-... (encrypted with XChaCha20-Poly1305)"
                      value={secretValue}
                      onChange={(e) => setSecretValue(e.target.value)}
                      required
                    />
                  )}
                </div>
              )}
            </div>

            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 4 }}>
              <button type="button" className="btn ghost" onClick={() => setModalOpen(false)}>
                Cancel
              </button>
              <button type="submit" className="btn primary" disabled={busy}>
                Save Provider
              </button>
            </div>
          </form>
        </Modal>
      )}
    </div>
  );
}
