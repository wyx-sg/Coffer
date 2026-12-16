import { ArrowUpRight, Fingerprint, Upload } from "lucide-react";
import type { PendingApproval, RemoteSessionItem, StatusSnapshot, UsageSummary } from "../types";

interface Props {
  status: StatusSnapshot | null;
  usage: UsageSummary | null;
  approvals: PendingApproval[];
  sessions: RemoteSessionItem[];
  onResolve: (id: string, approved: boolean) => void;
  onVaultPush: () => void;
  onClose: () => void;
}

export function MenuBarPopover({
  status,
  usage,
  approvals,
  sessions,
  onResolve,
  onVaultPush,
  onClose,
}: Props) {
  const totalTok = (usage?.input_tokens ?? 0) + (usage?.output_tokens ?? 0);
  const hitPct = Math.round(usage?.cache_hit_ratio_pct ?? 0);

  return (
    <div className="popover-overlay" role="dialog" aria-label="Coffer Menu Bar">
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <strong style={{ fontSize: 13.5 }}>Coffer</strong>
          <span className={`badge ${status?.daemon_running ? "emerald" : "red"}`}>
            {status?.daemon_running ? "Running" : "Offline"}
          </span>
        </div>
        <button className="btn sm" onClick={onClose}>
          Esc
        </button>
      </div>
      <div className="row-sub" style={{ marginTop: 4, marginBottom: 12 }}>
        {usage?.requests ?? 0} reqs · {totalTok.toLocaleString()} tokens · {hitPct}% cache hit
      </div>

      {approvals.length > 0 ? (
        <div style={{ display: "flex", flexDirection: "column", gap: 8, marginBottom: 12 }}>
          {approvals.map((apr) => (
            <div key={apr.id} className="approval-card">
              <div style={{ fontSize: 12, fontWeight: 600, color: "var(--amber-fg)" }}>
                Touch ID Approval Required ({apr.id})
              </div>
              <div className="mono" style={{ marginTop: 4 }}>
                {apr.tool} ({apr.env})
              </div>
              <div className="mono row-sub">{apr.summary}</div>
              <div style={{ display: "flex", gap: 8, marginTop: 10 }}>
                <button
                  className="btn sm"
                  onClick={() => onResolve(apr.id, false)}
                  style={{ flex: 1, justifyContent: "center" }}
                >
                  Deny
                </button>
                <button
                  className="btn sm primary"
                  onClick={() => onResolve(apr.id, true)}
                  style={{ flex: 2, justifyContent: "center" }}
                >
                  <Fingerprint size={14} /> Approve
                </button>
              </div>
            </div>
          ))}
        </div>
      ) : (
        <div
          className="row-sub"
          style={{
            padding: "9px 11px",
            borderRadius: 8,
            background: "var(--bg-subtle)",
            marginBottom: 12,
          }}
        >
          No pending Touch ID approvals.
        </div>
      )}

      <div className="section-label" style={{ marginTop: 4 }}>
        Recent Remote Sessions
      </div>
      {sessions.length === 0 ? (
        <div className="row-sub" style={{ padding: "6px 2px" }}>
          No remote sessions recorded yet.
        </div>
      ) : (
        <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
          {sessions.map((s) => (
            <div
              key={s.id}
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
                padding: "7px 9px",
                borderRadius: 8,
                background: "var(--bg-subtle)",
              }}
            >
              <div>
                <div style={{ fontSize: 12.5, fontWeight: 550 }}>
                  {s.source} · {s.title}
                </div>
                <div className="mono row-sub">{s.cwd}</div>
              </div>
              <ArrowUpRight size={14} color="var(--text-secondary)" />
            </div>
          ))}
        </div>
      )}

      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
          marginTop: 12,
          paddingTop: 10,
          borderTop: "1px solid var(--border)",
        }}
      >
        <button className="btn sm" onClick={onVaultPush}>
          <Upload size={12} /> Vault Push
        </button>
        <span className="row-sub">{status?.security_tier ?? "unknown"}</span>
      </div>
    </div>
  );
}
