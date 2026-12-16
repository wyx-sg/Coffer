import { useState } from "react";
import { FileText, Plus, Save, Trash2 } from "lucide-react";
import { api } from "../api";
import type { KnowledgeDocItem } from "../types";
import { Drawer, Modal } from "../components/UiPrimitives";

export function KnowledgePage({
  docs,
  onRefresh,
  onToast,
}: {
  docs: KnowledgeDocItem[];
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [newModal, setNewModal] = useState(false);
  const [newPath, setNewPath] = useState("");
  const [newContent, setNewContent] = useState("# New Note\n\nWrite concise operational context for your agents.\n");
  const [drawer, setDrawer] = useState<{ path: string; content: string; dirty?: boolean } | null>(
    null,
  );
  const [busy, setBusy] = useState(false);

  async function openDoc(path: string) {
    const res = await api<{ path: string; content: string }>(
      `/v1/knowledge/doc?path=${encodeURIComponent(path)}`,
    );
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Failed to read note", "err");
      return;
    }
    setDrawer({ path: res.data.path, content: res.data.content, dirty: false });
  }

  async function createNote(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    const res = await api<{ path: string }>("/v1/knowledge", {
      method: "POST",
      body: JSON.stringify({ path: newPath.trim(), content: newContent }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to create note", "err");
      return;
    }
    setNewModal(false);
    setNewPath("");
    onToast(`Created vault/knowledge/${res.data?.path}`);
    await onRefresh();
  }

  async function saveDrawer() {
    if (!drawer) return;
    setBusy(true);
    const res = await api("/v1/knowledge", {
      method: "POST",
      body: JSON.stringify({ path: drawer.path, content: drawer.content }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to save note", "err");
      return;
    }
    setDrawer({ ...drawer, dirty: false });
    onToast(`Saved ${drawer.path}`);
    await onRefresh();
  }

  async function deleteDoc(path: string) {
    const res = await api(`/v1/knowledge?path=${encodeURIComponent(path)}`, { method: "DELETE" });
    if (res.ok) {
      onToast(`Deleted ${path}`);
      if (drawer?.path === path) setDrawer(null);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to delete note", "err");
    }
  }

  return (
    <div className="page-container">
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <FileText size={13} /> Local Knowledge Notes ({docs.length})
          </h2>
          <button
            type="button"
            className="btn primary sm"
            onClick={() => {
              setNewPath("");
              setNewContent("# Runbook Title\n\n- Step 1\n- Step 2\n");
              setNewModal(true);
            }}
          >
            <Plus size={14} /> New Note
          </button>
        </div>

        {docs.length === 0 ? (
          <div className="empty-card">
            <FileText size={24} style={{ color: "var(--text-muted)" }} />
            <div className="card-title">No Markdown notes yet</div>
            <p className="card-sub">
              Create clean <span className="mono">.md</span> runbooks indexed progressively in <span className="mono">coffer-guide</span>.
            </p>
            <button type="button" className="btn primary sm" onClick={() => setNewModal(true)}>
              <Plus size={14} /> New Note
            </button>
          </div>
        ) : (
          <div className="card-grid">
            {docs.map((doc) => (
              <div
                key={doc.path}
                className="card interactive"
                style={{ cursor: "pointer" }}
                onClick={() => openDoc(doc.path)}
              >
                <div className="card-row">
                  <div className="card-head">
                    <div className="icon-tile">
                      <FileText size={17} style={{ color: "var(--accent-text)" }} />
                    </div>
                    <div style={{ minWidth: 0 }}>
                      <h3 className="card-title">{doc.title}</h3>
                      <p className="card-sub mono">{doc.path}</p>
                    </div>
                  </div>
                  <button
                    type="button"
                    className="btn ghost sm"
                    aria-label={`Delete ${doc.path}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      deleteDoc(doc.path);
                    }}
                  >
                    <Trash2 size={13} />
                  </button>
                </div>
                <div className="meta-line">
                  <span className="badge">Markdown</span>
                  <span className="badge emerald">Pull-on-demand</span>
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      {newModal && (
        <Modal
          title="New Knowledge Note"
          subtitle="Creates a Markdown document inside ~/.coffer-v2/vault/knowledge/"
          wide
          onClose={() => setNewModal(false)}
        >
          <form onSubmit={createNote} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="field">
              <label className="field-label">Filename (.md)</label>
              <input
                className="input mono"
                placeholder="deploy-checklist.md"
                value={newPath}
                onChange={(e) => setNewPath(e.target.value)}
                required
              />
            </div>
            <div className="field">
              <label className="field-label">Markdown Content</label>
              <textarea
                className="textarea mono"
                style={{ minHeight: 240 }}
                value={newContent}
                onChange={(e) => setNewContent(e.target.value)}
                required
              />
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" className="btn ghost" onClick={() => setNewModal(false)}>
                Cancel
              </button>
              <button type="submit" className="btn primary" disabled={busy}>
                Save Note
              </button>
            </div>
          </form>
        </Modal>
      )}

      {drawer && (
        <Drawer
          title={drawer.path}
          subtitle="~/.coffer-v2/vault/knowledge/"
          onClose={() => setDrawer(null)}
        >
          <textarea
            className="textarea mono"
            style={{ flex: 1, minHeight: 380 }}
            value={drawer.content}
            onChange={(e) => setDrawer({ ...drawer, content: e.target.value, dirty: true })}
          />
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
            <button
              type="button"
              className="btn danger sm"
              onClick={() => deleteDoc(drawer.path)}
            >
              <Trash2 size={13} /> Delete
            </button>
            <div style={{ display: "flex", gap: 8 }}>
              <button type="button" className="btn ghost" onClick={() => setDrawer(null)}>
                Close
              </button>
              <button
                type="button"
                className="btn primary"
                disabled={busy || !drawer.dirty}
                onClick={saveDrawer}
              >
                <Save size={13} /> Save Changes
              </button>
            </div>
          </div>
        </Drawer>
      )}
    </div>
  );
}
