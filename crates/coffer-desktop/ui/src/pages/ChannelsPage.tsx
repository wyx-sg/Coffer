import { useState } from "react";
import { Copy, Radio, RefreshCw, ShieldCheck, Terminal, Users } from "lucide-react";
import { api } from "../api";
import type {
  ChannelPeer,
  ChannelStatus,
  ChannelSummary,
  PairingIssue,
  RemoteSessionItem,
  ThemeMode,
} from "../types";
import { AgentBrandIcon } from "../components/BrandIcons";
import { Drawer, formatRelativeTs, ToggleSwitch } from "../components/UiPrimitives";

export function ChannelsPage({
  channels,
  sessions,
  theme,
  onRefresh,
  onToast,
}: {
  channels: ChannelSummary[];
  sessions: RemoteSessionItem[];
  theme: ThemeMode;
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [busyUid, setBusyUid] = useState<string | null>(null);
  const [status, setStatus] = useState<{ uid: string; data: ChannelStatus } | null>(null);
  const [pairing, setPairing] = useState<PairingIssue | null>(null);

  async function toggleChannel(channel: ChannelSummary) {
    setBusyUid(channel.uid);
    const res = await api(`/v1/channels/${encodeURIComponent(channel.uid)}/toggle`, {
      method: "POST",
      body: "{}",
    });
    setBusyUid(null);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to toggle channel", "err");
      return;
    }
    onToast(`${channel.name} ${channel.enabled ? "disabled" : "enabled"}`);
    await onRefresh();
  }

  async function restartChannel(channel: ChannelSummary) {
    setBusyUid(channel.uid);
    const res = await api<{ ok: boolean; detail: string }>(
      `/v1/channels/${encodeURIComponent(channel.uid)}/restart`,
      { method: "POST", body: "{}" },
    );
    setBusyUid(null);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to restart channel", "err");
      return;
    }
    onToast(res.data?.detail ?? `Restarted ${channel.name}`);
    await onRefresh();
  }

  async function issuePairing(channel: ChannelSummary) {
    setBusyUid(channel.uid);
    const res = await api<PairingIssue>(
      `/v1/channels/${encodeURIComponent(channel.uid)}/pair`,
      { method: "POST", body: "{}" },
    );
    setBusyUid(null);
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Failed to issue pairing code", "err");
      return;
    }
    setPairing(res.data);
    onToast(`Pairing code issued for ${channel.name}`);
  }

  async function openStatus(channel: ChannelSummary) {
    setBusyUid(channel.uid);
    const res = await api<ChannelStatus>(
      `/v1/channels/${encodeURIComponent(channel.uid)}/status`,
    );
    setBusyUid(null);
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Failed to load channel status", "err");
      return;
    }
    setStatus({ uid: channel.uid, data: res.data });
  }

  function copyResume(session: RemoteSessionItem) {
    const cmd = `coffer resume ${session.id}`;
    navigator.clipboard?.writeText(cmd).catch(() => {});
    onToast(`Copied: ${cmd}`);
  }

  const activeStatus = status?.data ?? null;

  return (
    <div className="page-container">
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Radio size={13} /> Channels ({channels.length})
          </h2>
          <button type="button" className="btn sm" onClick={() => void onRefresh()}>
            <RefreshCw size={13} /> Refresh
          </button>
        </div>

        {channels.length === 0 ? (
          <div className="empty-card">
            <Radio size={22} style={{ color: "var(--text-muted)" }} />
            <div>
              <div className="card-title">No chat channels configured</div>
              <p className="card-sub">
                Configure Telegram, SeaTalk or external bridges via <span className="mono">coffer channel add</span>.
              </p>
            </div>
          </div>
        ) : (
          <div className="card-stack">
            {channels.map((channel) => {
              const healthy = channel.health_state === "healthy" || channel.health_state === "connected";
              return (
                <div key={channel.uid} className="card">
                  <div className="card-row">
                    <div className="card-head">
                      <div className="icon-tile">
                        <Radio size={18} style={{ color: "var(--accent-text)" }} />
                      </div>
                      <div style={{ minWidth: 0 }}>
                        <h3 className="card-title">{channel.name}</h3>
                        <p className="card-sub mono wrap-anywhere">
                          {channel.channel_type} · {channel.uid}
                        </p>
                        <p className="card-sub">
                          {channel.health_detail || (channel.enabled ? channel.health_state : "channel disabled")}
                        </p>
                      </div>
                    </div>
                    <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                      <span className={`badge ${channel.enabled ? "emerald" : ""}`}>
                        {channel.enabled ? "Enabled" : "Disabled"}
                      </span>
                      <span className={`badge ${healthy ? "emerald" : channel.enabled ? "amber" : ""}`}>
                        {channel.health_state}
                      </span>
                      <ToggleSwitch
                        checked={channel.enabled}
                        onChange={() => toggleChannel(channel)}
                        label={`Toggle ${channel.name}`}
                        disabled={busyUid === channel.uid}
                      />
                    </div>
                  </div>
                  <div className="card-row" style={{ marginTop: 14, flexWrap: "wrap" }}>
                    <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                      <span className="badge accent">
                        <Users size={11} /> {channel.paired_owners} paired owner{channel.paired_owners === 1 ? "" : "s"}
                      </span>
                      <span className="badge">local/channels.toml</span>
                    </div>
                    <div style={{ display: "flex", gap: 8, flexWrap: "wrap" }}>
                      <button
                        type="button"
                        className="btn sm"
                        disabled={busyUid === channel.uid}
                        onClick={() => openStatus(channel)}
                      >
                        <ShieldCheck size={13} /> Status & Peers
                      </button>
                      <button
                        type="button"
                        className="btn primary sm"
                        disabled={busyUid === channel.uid}
                        onClick={() => issuePairing(channel)}
                      >
                        Issue Pairing Code
                      </button>
                      <button
                        type="button"
                        className="btn sm"
                        disabled={busyUid === channel.uid}
                        onClick={() => restartChannel(channel)}
                      >
                        Restart
                      </button>
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {pairing && (
        <div className="card" style={{ padding: "14px 16px" }}>
          <div className="card-row">
            <div>
              <div className="card-title">Pairing code for {pairing.channel_uid}</div>
              <div className="mono" style={{ fontSize: 20, fontWeight: 700, letterSpacing: 2 }}>
                {pairing.code}
              </div>
              <p className="card-sub">
                Expires {formatRelativeTs(pairing.expires_at)} · send this code in a DM to the bot.
              </p>
            </div>
            <button type="button" className="btn ghost sm" onClick={() => setPairing(null)}>
              Dismiss
            </button>
          </div>
        </div>
      )}

      {activeStatus && (
        <Drawer
          title={`${activeStatus.name} status`}
          subtitle={`${activeStatus.channel_type} · ${activeStatus.health_state}`}
          onClose={() => setStatus(null)}
        >
          <p className="card-sub">{activeStatus.health_detail}</p>
          <div className="meta-line">
            <span className={`badge ${activeStatus.enabled ? "emerald" : ""}`}>
              {activeStatus.enabled ? "Enabled" : "Disabled"}
            </span>
            <span className="badge">{activeStatus.people.length} paired</span>
          </div>
          {activeStatus.diagnostics.length > 0 && (
            <div className="field">
              <label className="field-label">Diagnostics</label>
              <pre className="code-block mono">{activeStatus.diagnostics.join("\n")}</pre>
            </div>
          )}
          <div className="field">
            <label className="field-label">Paired People</label>
            {activeStatus.people.length === 0 ? (
              <p className="card-sub">No paired people yet. Issue a pairing code and DM the bot.</p>
            ) : (
              <div className="card-stack" style={{ gap: 8 }}>
                {activeStatus.people.map((peer: ChannelPeer) => (
                  <div key={`${peer.chat_id}-${peer.sender_id}`} className="card" style={{ padding: "10px 12px" }}>
                    <div className="card-row">
                      <div>
                        <div style={{ fontWeight: 600 }}>{peer.display_name || peer.sender_id}</div>
                        <div className="card-sub mono">
                          chat {peer.chat_id} · sender {peer.sender_id}
                        </div>
                      </div>
                      <span className="badge emerald">Owner</span>
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
        </Drawer>
      )}

      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Terminal size={13} /> Recent Remote Sessions ({sessions.length})
          </h2>
        </div>
        {sessions.length === 0 ? (
          <div className="card" style={{ padding: "18px 20px" }}>
            <p className="card-sub" style={{ margin: 0 }}>
              No remote sessions recorded yet. Conversations started in Telegram, SeaTalk or bridges appear here with 1-click{" "}
              <span className="mono">coffer resume</span>.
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
    </div>
  );
}
