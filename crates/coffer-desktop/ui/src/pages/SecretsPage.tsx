import { useState } from "react";
import { KeyRound, Lock, Plus, RefreshCw, ShieldCheck, Trash2 } from "lucide-react";
import { api } from "../api";
import type { SecretDetailItem } from "../types";
import { Modal } from "../components/UiPrimitives";

export function SecretsPage({
  secrets,
  onRefresh,
  onToast,
}: {
  secrets: SecretDetailItem[];
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [modal, setModal] = useState<{ mode: "add" | "rotate"; name: string } | null>(null);
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);

  async function saveSecret(e: React.FormEvent) {
    e.preventDefault();
    if (!modal) return;
    setBusy(true);
    const res = await api("/v1/secrets", {
      method: "POST",
      body: JSON.stringify({ name: modal.name.trim(), value: value.trim() }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to encrypt secret", "err");
      return;
    }
    const action = modal.mode === "add" ? "Encrypted" : "Rotated";
    onToast(`${action} secret://${modal.name.trim()} with XChaCha20-Poly1305`);
    setModal(null);
    setValue("");
    await onRefresh();
  }

  async function deleteSecret(name: string) {
    const res = await api(`/v1/secrets/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      onToast(`Deleted secret://${name}`);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to delete secret", "err");
    }
  }

  return (
    <div className="page-container">
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Lock size={13} /> Encrypted Vault Secrets ({secrets.length})
          </h2>
          <button
            type="button"
            className="btn primary sm"
            onClick={() => {
              setValue("");
              setModal({ mode: "add", name: "" });
            }}
          >
            <Plus size={14} /> Add Secret
          </button>
        </div>

        {secrets.length === 0 ? (
          <div className="empty-card">
            <ShieldCheck size={24} style={{ color: "var(--emerald)" }} />
            <div className="card-title">Zero plaintext keys on disk</div>
            <p className="card-sub">
              Store API keys encrypted with <span className="mono">XChaCha20-Poly1305</span> + HKDF-SHA256 AAD binding.
            </p>
            <button
              type="button"
              className="btn primary sm"
              onClick={() => {
                setValue("");
                setModal({ mode: "add", name: "" });
              }}
            >
              <Plus size={14} /> Add Secret
            </button>
          </div>
        ) : (
          <div className="card-grid">
            {secrets.map((item) => (
              <div key={item.name} className="card interactive">
                <div className="card-row">
                  <div className="card-head">
                    <div className="icon-tile">
                      <KeyRound size={17} style={{ color: "var(--emerald)" }} />
                    </div>
                    <div style={{ minWidth: 0 }}>
                      <h3 className="card-title mono">{item.uri}</h3>
                      <p className="card-sub">Sealed at rest · injected in memory only</p>
                    </div>
                  </div>
                </div>

                <div className="meta-line">
                  <span className="badge emerald">
                    <ShieldCheck size={11} /> {item.cipher}
                  </span>
                  {item.bound_targets.length === 0 ? (
                    <span className="badge">Unbound</span>
                  ) : (
                    item.bound_targets.map((target) => (
                      <span key={target} className="badge accent mono">
                        {target}
                      </span>
                    ))
                  )}
                </div>

                <div className="card-row" style={{ marginTop: 14, justifyContent: "flex-end", gap: 6 }}>
                  <button
                    type="button"
                    className="btn sm"
                    onClick={() => {
                      setValue("");
                      setModal({ mode: "rotate", name: item.name });
                    }}
                  >
                    <RefreshCw size={12} /> Rotate
                  </button>
                  <button
                    type="button"
                    className="btn ghost sm"
                    aria-label={`Delete ${item.name}`}
                    onClick={() => deleteSecret(item.name)}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {modal && (
        <Modal
          title={modal.mode === "add" ? "Add Encrypted Secret" : `Rotate secret://${modal.name}`}
          subtitle="Encrypted locally with XChaCha20-Poly1305 and ref-bound AAD"
          onClose={() => setModal(null)}
        >
          <form onSubmit={saveSecret} style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div className="field">
              <label className="field-label">Secret Name</label>
              <input
                className="input mono"
                placeholder="anthropic-api-key"
                value={modal.name}
                disabled={modal.mode === "rotate"}
                onChange={(e) => setModal({ ...modal, name: e.target.value })}
                required
              />
            </div>
            <div className="field">
              <label className="field-label">Secret Value (never persisted in plaintext)</label>
              <input
                className="input mono"
                type="password"
                placeholder="Paste API key or token..."
                value={value}
                onChange={(e) => setValue(e.target.value)}
                required
              />
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" className="btn ghost" onClick={() => setModal(null)}>
                Cancel
              </button>
              <button type="submit" className="btn primary" disabled={busy}>
                {modal.mode === "add" ? "Encrypt & Store" : "Rotate Value"}
              </button>
            </div>
          </form>
        </Modal>
      )}
    </div>
  );
}
