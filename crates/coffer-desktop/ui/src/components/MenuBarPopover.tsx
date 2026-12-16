import { ArrowUpRight, Fingerprint, Upload } from "lucide-react";
import type { PendingApproval, RemoteSessionRow } from "../types";

interface Props {
  approval: PendingApproval | null;
  sessions: RemoteSessionRow[];
  onApprove: () => void;
  onDeny: () => void;
  onClose: () => void;
}

export function MenuBarPopover({
  approval,
  sessions,
  onApprove,
  onDeny,
  onClose,
}: Props) {
  return (
    <div className="popover-overlay" role="dialog" aria-label="Coffer Menu Bar">
      <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <strong style={{ fontSize: 13.5 }}>Coffer</strong>
          <span className="badge emerald">Running</span>
        </div>
        <button className="btn" onClick={onClose} style={{ padding: "3px 7px" }}>
          Esc
        </button>
      </div>
      <div className="row-sub" style={{ marginTop: 4, marginBottom: 12 }}>
        Today · 142k tokens · 88% cache hit
      </div>

      {approval && (
        <div className="approval-card" style={{ marginBottom: 12 }}>
          <div style={{ fontSize: 12, fontWeight: 600, color: "var(--amber-fg)" }}>
            Touch ID Approval Required
          </div>
          <div className="mono" style={{ marginTop: 4 }}>
            {approval.tool} ({approval.env})
          </div>
          <div className="mono row-sub">{approval.summary}</div>
          <div style={{ display: "flex", gap: 8, marginTop: 10 }}>
            <button className="btn" onClick={onDeny} style={{ flex: 1, justifyContent: "center" }}>
              Deny
            </button>
            <button
              className="btn primary"
              onClick={onApprove}
              style={{ flex: 2, justifyContent: "center" }}
            >
              <Fingerprint size={14} /> Touch ID
            </button>
          </div>
        </div>
      )}

      <div className="section-label" style={{ marginTop: 6 }}>
        Recent Remote Sessions
      </div>
      <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
        {sessions.map((s) => (
          <div
            key={s.id}
            style={{
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              padding: "6px 8px",
              borderRadius: 7,
              background: "var(--bg-canvas)",
            }}
          >
            <div>
              <div style={{ fontSize: 12.5, fontWeight: 500 }}>
                {s.source} · {s.title}
              </div>
              <div className="mono row-sub">{s.cwd}</div>
            </div>
            <ArrowUpRight size={14} color="var(--text-secondary)" />
          </div>
        ))}
      </div>

      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          marginTop: 12,
          paddingTop: 10,
          borderTop: "1px solid var(--border-hairline)",
          fontSize: 12,
        }}
      >
        <span style={{ display: "inline-flex", alignItems: "center", gap: 5, color: "var(--text-secondary)" }}>
          <Upload size={13} /> Vault Push
        </span>
        <span style={{ color: "var(--text-secondary)" }}>⌘K Palette</span>
      </div>
    </div>
  );
}
