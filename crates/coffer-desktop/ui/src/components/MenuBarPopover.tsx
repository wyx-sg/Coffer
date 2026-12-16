import {
  ArrowUpFromLine,
  Check,
  Copy,
  Fingerprint,
  ShieldCheck,
  X,
} from "lucide-react";
import { api } from "../api";
import type {
  PendingApproval,
  RemoteSessionItem,
  StatusSnapshot,
  ThemeMode,
  UsageSummary,
} from "../types";
import { AgentBrandIcon, CofferEmblem } from "./BrandIcons";
import { formatNumber } from "./UiPrimitives";

export function MenuBarPopover({
  status,
  usage,
  approvals,
  sessions,
  theme,
  onClose,
  onRefresh,
  onVaultPush,
  onToast,
}: {
  status: StatusSnapshot | null;
  usage: UsageSummary | null;
  approvals: PendingApproval[];
  sessions: RemoteSessionItem[];
  theme: ThemeMode;
  onClose: () => void;
  onRefresh: () => Promise<void>;
  onVaultPush: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  async function resolveApproval(id: string, approved: boolean) {
    const res = await api(`/v1/approvals/${encodeURIComponent(id)}/resolve`, {
      method: "POST",
      body: JSON.stringify({ approved }),
    });
    if (res.ok) {
      onToast(approved ? "Approved with Touch ID grant" : "Denied destructive call");
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to resolve approval", "err");
    }
  }

  const totalTokens = (usage?.input_tokens ?? 0) + (usage?.output_tokens ?? 0);
  const cachePct = Math.min(100, Math.max(0, usage?.cache_hit_ratio_pct ?? 0));

  return (
    <div className="menubar-anchor" role="dialog" aria-label="Coffer Menu Bar">
      {/* Header */}
      <div className="card-row">
        <div className="card-head" style={{ gap: 9 }}>
          <CofferEmblem size={22} />
          <div>
            <div style={{ fontWeight: 700, fontSize: 13.5, display: "flex", alignItems: "center", gap: 7 }}>
              Coffer Control
              <span
                className={`status-dot ${status?.daemon_running ? "healthy" : "offline"}`}
                title={status?.daemon_running ? "Daemon healthy" : "Daemon offline"}
              />
            </div>
            <div className="card-sub mono" style={{ fontSize: 11 }}>
              {status?.daemon_running ? `v${status.version} · Proxy :38471` : "Daemon offline"}
            </div>
          </div>
        </div>
        <button type="button" className="btn ghost icon-only" aria-label="Close menu bar" onClick={onClose}>
          <X size={15} />
        </button>
      </div>

      {/* Live Proxy Metrics */}
      <div
        style={{
          padding: "10px 12px",
          borderRadius: 12,
          background: "var(--bg-surface)",
          border: "1px solid var(--border)",
          display: "flex",
          flexDirection: "column",
          gap: 7,
        }}
      >
        <div className="card-row" style={{ fontSize: 12 }}>
          <span style={{ color: "var(--text-muted)" }}>Today Proxy</span>
          <span className="mono" style={{ fontWeight: 650 }}>
            {formatNumber(totalTokens)} tok ·{" "}
            <span style={{ color: "var(--emerald)" }}>{cachePct.toFixed(0)}% cache</span>
          </span>
        </div>
        <div className="cache-bar-track">
          <div className="cache-bar-fill" style={{ width: `${Math.max(cachePct, totalTokens > 0 ? 5 : 0)}%` }} />
        </div>
      </div>

      {/* Touch ID Approval Inbox */}
      <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
        <div className="card-row">
          <span className="section-title" style={{ margin: 0 }}>
            Approval Inbox ({approvals.length})
          </span>
          {approvals.length > 0 && <span className="badge amber">Touch ID Required</span>}
        </div>

        {approvals.length === 0 ? (
          <div
            style={{
              padding: "12px",
              borderRadius: 12,
              background: "var(--bg-surface)",
              border: "1px solid var(--border)",
              display: "flex",
              alignItems: "center",
              gap: 9,
              color: "var(--text-muted)",
              fontSize: 12.5,
            }}
          >
            <ShieldCheck size={16} style={{ color: "var(--emerald)" }} />
            No pending destructive approvals.
          </div>
        ) : (
          approvals.map((item) => (
            <div key={item.id} className="approval-card">
              <div style={{ display: "flex", gap: 11, alignItems: "flex-start", minWidth: 0 }}>
                <div className="touchid-ring" aria-hidden="true">
                  <Fingerprint size={18} />
                </div>
                <div style={{ minWidth: 0, flex: 1 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                    <span className="mono" style={{ fontWeight: 700, fontSize: 12.5 }}>
                      {item.tool}
                    </span>
                    <span className="badge amber">{item.env.toUpperCase()}</span>
                  </div>
                  <div
                    className="mono wrap-anywhere"
                    style={{
                      fontSize: 11.5,
                      color: "var(--text-secondary)",
                      marginTop: 4,
                      lineHeight: 1.45,
                    }}
                  >
                    {item.summary}
                  </div>
                  <div className="mono wrap-anywhere" style={{ fontSize: 10.5, color: "var(--text-muted)", marginTop: 4 }}>
                    sha256: {item.target_digest.slice(0, 16)}…
                  </div>
                </div>
              </div>
              <div style={{ display: "flex", gap: 8, justifyContent: "flex-end" }}>
                <button
                  type="button"
                  className="btn danger sm"
                  onClick={() => resolveApproval(item.id, false)}
                >
                  Deny
                </button>
                <button
                  type="button"
                  className="btn primary sm"
                  onClick={() => resolveApproval(item.id, true)}
                >
                  <Check size={13} /> Approve (Touch ID)
                </button>
              </div>
            </div>
          ))
        )}
      </div>

      {/* Recent Remote Sessions */}
      {sessions.length > 0 && (
        <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
          <span className="section-title" style={{ margin: 0 }}>
            Recent Sessions
          </span>
          {sessions.slice(0, 3).map((s) => (
            <div
              key={s.id}
              className="card-row"
              style={{
                padding: "8px 10px",
                borderRadius: 10,
                background: "var(--bg-surface)",
                border: "1px solid var(--border)",
              }}
            >
              <div className="card-head" style={{ gap: 8 }}>
                <AgentBrandIcon agentId={s.agent} theme={theme} size={16} />
                <span style={{ fontSize: 12.5, fontWeight: 500 }} className="wrap-anywhere">
                  {s.title || s.native_session_id}
                </span>
              </div>
              <button
                type="button"
                className="btn ghost sm"
                onClick={() => {
                  const cmd = `coffer resume ${s.id}`;
                  navigator.clipboard?.writeText(cmd).catch(() => {});
                  onToast(`Copied: ${cmd}`);
                }}
              >
                <Copy size={12} />
              </button>
            </div>
          ))}
        </div>
      )}

      {/* Footer Actions */}
      <div className="card-row" style={{ paddingTop: 6, borderTop: "1px solid var(--border)" }}>
        <span className="card-sub mono" style={{ fontSize: 11 }}>
          {status?.secret_count ?? 0} encrypted secrets
        </span>
        <button type="button" className="btn sm" onClick={onVaultPush}>
          <ArrowUpFromLine size={12} /> Vault Push
        </button>
      </div>
    </div>
  );
}
