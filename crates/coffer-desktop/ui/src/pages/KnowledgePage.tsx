import { useState } from "react";
import {
  ExternalLink,
  FileText,
  FolderOpen,
  RefreshCw,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { api } from "../api";
import type { KnowledgeDocItem, StatusSnapshot } from "../types";

interface LintResponse {
  collections_checked: number;
  docs_checked: number;
  error_count: number;
  warning_count: number;
  findings: unknown[];
}

export function KnowledgePage({
  docs,
  onRefresh,
  onToast,
}: {
  docs: KnowledgeDocItem[];
  onRefresh: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [busyPath, setBusyPath] = useState<string | null>(null);
  const [lintBusy, setLintBusy] = useState(false);

  async function vaultFilePath(rel: string): Promise<string | null> {
    const status = await api<StatusSnapshot>("/v1/status");
    const home = status.data?.home_dir;
    if (!home) {
      onToast("Daemon status unavailable", "err");
      return null;
    }
    return `${home}/vault/${rel}`;
  }

  async function openExternal(rel: string, reveal: boolean) {
    const path = await vaultFilePath(rel);
    if (!path) return;
    setBusyPath(rel);
    const res = await api("/v1/os/open-file", {
      method: "POST",
      body: JSON.stringify({ path, reveal }),
    });
    setBusyPath(null);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to open file externally", "err");
    }
  }

  async function deleteDoc(path: string) {
    const res = await api(`/v1/knowledge?path=${encodeURIComponent(path)}`, { method: "DELETE" });
    if (res.ok) {
      onToast(`Deleted ${path}`);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to delete note", "err");
    }
  }

  async function runLinkCheck() {
    setLintBusy(true);
    const res = await api<LintResponse>("/v1/knowledge/lint", {
      method: "POST",
      body: "{}",
    });
    setLintBusy(false);
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Knowledge link check failed", "err");
      return;
    }
    const data = res.data;
    onToast(
      `Checked ${data.docs_checked} docs in ${data.collections_checked} collections: ` +
        `${data.error_count} errors, ${data.warning_count} warnings`,
      data.error_count > 0 ? "err" : "ok",
    );
  }

  return (
    <div className="page-container">
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <FileText size={13} /> Knowledge Index ({docs.length})
          </h2>
          <div style={{ display: "flex", gap: 8 }}>
            <button type="button" className="btn sm" onClick={() => openExternal("knowledge", true)}>
              <FolderOpen size={13} /> Reveal Knowledge Folder
            </button>
            <button type="button" className="btn primary sm" disabled={lintBusy} onClick={runLinkCheck}>
              <ShieldCheck size={13} /> {lintBusy ? "Checking..." : "Run Link Check"}
            </button>
          </div>
        </div>

        {docs.length === 0 ? (
          <div className="empty-card">
            <FileText size={24} style={{ color: "var(--text-muted)" }} />
            <div>
              <div className="card-title">No Markdown documents indexed yet</div>
              <p className="card-sub">
                Author Markdown files outside Coffer under <span className="mono">vault/knowledge/</span> and reopen this page to index them.
              </p>
            </div>
          </div>
        ) : (
          <div className="card-grid">
            {docs.map((doc) => {
              const rel = `knowledge/${doc.path}`;
              const busy = busyPath === rel;
              return (
                <div key={doc.path} className="card">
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
                      onClick={() => deleteDoc(doc.path)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                  <div className="meta-line">
                    <span className="badge">Markdown</span>
                    <span className="badge emerald">Pull-on-demand</span>
                  </div>
                  <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 12 }}>
                    <button
                      type="button"
                      className="btn ghost sm"
                      disabled={busy}
                      onClick={() => openExternal(rel, true)}
                    >
                      <FolderOpen size={13} /> Reveal in Finder
                    </button>
                    <button
                      type="button"
                      className="btn sm"
                      disabled={busy}
                      onClick={() => openExternal(rel, false)}
                    >
                      <ExternalLink size={13} /> Open in Editor
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>
      <div className="card" style={{ padding: "12px 14px" }}>
        <div className="card-row">
          <span className="card-sub">
            Coffer indexes knowledge without an embedded editor. Update files in your preferred editor and use{" "}
            <span className="mono">coffer kb search</span> or <span className="mono">coffer__kb_search</span>.
          </span>
          <button type="button" className="btn ghost sm" onClick={() => void onRefresh()}>
            <RefreshCw size={13} /> Refresh Index
          </button>
        </div>
      </div>
    </div>
  );
}
