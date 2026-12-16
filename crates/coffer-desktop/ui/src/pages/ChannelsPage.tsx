import { useEffect, useState } from "react";
import { Copy, Plug, Plus, Radio, Terminal, Trash2 } from "lucide-react";
import { api } from "../api";
import type {
  ChannelsConfig,
  RemoteSessionItem,
  SecretDetailItem,
  ThemeMode,
} from "../types";
import { AgentBrandIcon, TelegramBrandIcon } from "../components/BrandIcons";
import { formatRelativeTs, Modal, ToggleSwitch } from "../components/UiPrimitives";

export function ChannelsPage({
  channels,
  secrets,
  sessions,
  theme,
  onRefresh,
  onToast,
}: {
  channels: ChannelsConfig;
  secrets: SecretDetailItem[];
  sessions: RemoteSessionItem[];
  theme: ThemeMode;
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [tgEnabled, setTgEnabled] = useState(channels.telegram.enabled);
  const [tgSecret, setTgSecret] = useState(channels.telegram.bot_token_secret);
  const [tgChats, setTgChats] = useState(channels.telegram.allowed_chat_ids.join(", "));
  const [bridgeModal, setBridgeModal] = useState(false);
  const [bridgeName, setBridgeName] = useState("");
  const [bridgeCmd, setBridgeCmd] = useState("");
  const [bridgeArgs, setBridgeArgs] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setTgEnabled(channels.telegram.enabled);
    setTgSecret(channels.telegram.bot_token_secret);
    setTgChats(channels.telegram.allowed_chat_ids.join(", "));
  }, [channels]);

  async function saveTelegram(nextEnabled = tgEnabled) {
    setBusy(true);
    const allowed_chat_ids = tgChats
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);
    const res = await api("/v1/channels/telegram", {
      method: "POST",
      body: JSON.stringify({
        enabled: nextEnabled,
        bot_token_secret: tgSecret.trim(),
        allowed_chat_ids,
      }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to save Telegram config", "err");
      return;
    }
    setTgEnabled(nextEnabled);
    onToast("Saved Telegram configuration to vault/channels.toml");
    await onRefresh();
  }

  async function saveBridge(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    const res = await api("/v1/channels/bridges", {
      method: "POST",
      body: JSON.stringify({
        name: bridgeName.trim(),
        enabled: true,
        command: bridgeCmd.trim(),
        args: bridgeArgs.trim() ? bridgeArgs.trim().split(/\s+/) : [],
      }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to save bridge", "err");
      return;
    }
    setBridgeModal(false);
    setBridgeName("");
    setBridgeCmd("");
    setBridgeArgs("");
    onToast(`Saved External Channel Bridge "${bridgeName.trim()}"`);
    await onRefresh();
  }

  async function deleteBridge(name: string) {
    const res = await api(`/v1/channels/bridges/${encodeURIComponent(name)}`, {
      method: "DELETE",
    });
    if (res.ok) {
      onToast(`Removed bridge "${name}"`);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to remove bridge", "err");
    }
  }

  function copyResume(session: RemoteSessionItem) {
    const cmd = `coffer resume ${session.id}`;
    navigator.clipboard?.writeText(cmd).catch(() => {});
    onToast(`Copied: ${cmd}`);
  }

  return (
    <div className="page-container">
      {/* Telegram Channel Card */}
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Radio size={13} /> Outbound Telegram Bot
          </h2>
        </div>

        <div className="card">
          <div className="card-row" style={{ marginBottom: 14 }}>
            <div className="card-head">
              <div className="icon-tile">
                <TelegramBrandIcon size={22} />
              </div>
              <div>
                <h3 className="card-title">Telegram</h3>
                <p className="card-sub">
                  Outbound-only Bot API adapter — zero inbound ports, encrypted <span className="mono">secret://</span> token.
                </p>
              </div>
            </div>
            <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
              <span className={`badge ${tgEnabled ? "emerald" : ""}`}>
                {tgEnabled ? "Enabled" : "Disabled"}
              </span>
              <ToggleSwitch
                checked={tgEnabled}
                onChange={() => saveTelegram(!tgEnabled)}
                label="Toggle Telegram channel"
                disabled={busy}
              />
            </div>
          </div>

          <div
            style={{
              display: "grid",
              gridTemplateColumns: "repeat(auto-fit, minmax(220px, 1fr))",
              gap: 12,
            }}
          >
            <div className="field">
              <label className="field-label">Bot Token Secret (secret://)</label>
              <input
                list="secret-uri-options"
                className="input mono"
                placeholder="secret://telegram-bot-token"
                value={tgSecret}
                onChange={(e) => setTgSecret(e.target.value)}
              />
              <datalist id="secret-uri-options">
                {secrets.map((s) => (
                  <option key={s.uri} value={s.uri} />
                ))}
              </datalist>
            </div>
            <div className="field">
              <label className="field-label">Allowed Chat IDs (comma-separated)</label>
              <input
                className="input mono"
                placeholder="123456789"
                value={tgChats}
                onChange={(e) => setTgChats(e.target.value)}
              />
            </div>
          </div>

          <div style={{ display: "flex", justifyContent: "flex-end", marginTop: 14 }}>
            <button
              type="button"
              className="btn primary sm"
              disabled={busy}
              onClick={() => saveTelegram(tgEnabled)}
            >
              Save Telegram Config
            </button>
          </div>
        </div>
      </section>

      {/* External Channel Bridges */}
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Plug size={13} /> External Channel Bridges ({channels.bridge.length})
          </h2>
          <button type="button" className="btn primary sm" onClick={() => setBridgeModal(true)}>
            <Plus size={14} /> Add Bridge Plugin
          </button>
        </div>

        {channels.bridge.length === 0 ? (
          <div className="empty-card">
            <Plug size={22} style={{ color: "var(--text-muted)" }} />
            <div className="card-title">No external channel bridges attached</div>
            <p className="card-sub">
              Connect any IM platform via stdin/stdout NDJSON bridge plugins in <span className="mono">vault/channels.toml</span>.
            </p>
            <button type="button" className="btn sm" onClick={() => setBridgeModal(true)}>
              <Plus size={13} /> Add Bridge Plugin
            </button>
          </div>
        ) : (
          <div className="card-grid">
            {channels.bridge.map((b) => (
              <div key={b.name} className="card interactive">
                <div className="card-row">
                  <div className="card-head">
                    <div className="icon-tile">
                      <Plug size={17} style={{ color: "var(--accent-text)" }} />
                    </div>
                    <div style={{ minWidth: 0 }}>
                      <h3 className="card-title">{b.name}</h3>
                      <p className="card-sub mono">
                        {b.command} {b.args.join(" ")}
                      </p>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="btn ghost sm"
                    aria-label={`Delete bridge ${b.name}`}
                    onClick={() => deleteBridge(b.name)}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
                <div className="meta-line">
                  <span className="badge accent">NDJSON stdin/stdout</span>
                  <span className={`badge ${b.enabled ? "emerald" : ""}`}>
                    {b.enabled ? "Active" : "Paused"}
                  </span>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {/* Recent Remote Sessions */}
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Terminal size={13} /> Recent Remote Sessions ({sessions.length})
          </h2>
        </div>

        {sessions.length === 0 ? (
          <div className="card" style={{ padding: "18px 20px" }}>
            <p className="card-sub" style={{ margin: 0 }}>
              No remote sessions recorded yet. Sessions launched via Telegram or an external bridge appear here with 1-click <span className="mono">coffer resume</span>.
            </p>
          </div>
        ) : (
          <div className="card-stack">
            {sessions.map((s) => (
              <div key={s.id} className="card interactive">
                <div className="card-row">
                  <div className="card-head">
                    <div className="icon-tile">
                      <AgentBrandIcon agentId={s.agent} theme={theme} size={20} />
                    </div>
                    <div style={{ minWidth: 0 }}>
                      <h3 className="card-title">{s.title || s.native_session_id}</h3>
                      <p className="card-sub mono">
                        {s.source} · {s.cwd} · {formatRelativeTs(s.updated_at)}
                      </p>
                    </div>
                  </div>
                  <button type="button" className="btn sm" onClick={() => copyResume(s)}>
                    <Copy size={12} /> coffer resume
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {bridgeModal && (
        <Modal
          title="Add External Channel Bridge"
          subtitle="Spawns a local NDJSON stdin/stdout bridge plugin configured in vault/channels.toml"
          onClose={() => setBridgeModal(false)}
        >
          <form onSubmit={saveBridge} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="field">
              <label className="field-label">Bridge Name</label>
              <input
                className="input"
                placeholder="slack-bridge"
                value={bridgeName}
                onChange={(e) => setBridgeName(e.target.value)}
                required
              />
            </div>
            <div className="field">
              <label className="field-label">Executable Command</label>
              <input
                className="input mono"
                placeholder="/usr/local/bin/coffer-bridge-slack"
                value={bridgeCmd}
                onChange={(e) => setBridgeCmd(e.target.value)}
                required
              />
            </div>
            <div className="field">
              <label className="field-label">Arguments (optional, space-separated)</label>
              <input
                className="input mono"
                placeholder="--stdio"
                value={bridgeArgs}
                onChange={(e) => setBridgeArgs(e.target.value)}
              />
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" className="btn ghost" onClick={() => setBridgeModal(false)}>
                Cancel
              </button>
              <button type="submit" className="btn primary" disabled={busy}>
                Save Bridge
              </button>
            </div>
          </form>
        </Modal>
      )}
    </div>
  );
}
