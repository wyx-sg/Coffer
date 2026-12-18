import { useState } from "react";
import { BookOpen, Eye, Plus, RefreshCw, Sparkles, Trash2 } from "lucide-react";
import { api } from "../api";
import type { AgentStatusItem, SkillSummary, ThemeMode } from "../types";
import { AgentBrandIcon } from "../components/BrandIcons";
import { Drawer, Modal } from "../components/UiPrimitives";

const DEFAULT_SKILL_MD = `---
name: code-review
description: Structured local code review checklist for pull requests.
---

# Code Review

1. Verify error handling and security boundaries first.
2. Check for unintended side effects or regressions.
3. Keep feedback concise and actionable.
`;

export function SkillsPage({
  skills,
  agents,
  theme,
  onRefresh,
  onSyncAgents,
  onToast,
}: {
  skills: SkillSummary[];
  agents: AgentStatusItem[];
  theme: ThemeMode;
  onRefresh: () => Promise<void>;
  onSyncAgents: () => Promise<void>;
  onToast: (msg: string, tone?: "ok" | "err") => void;
}) {
  const [addModal, setAddModal] = useState(false);
  const [newName, setNewName] = useState("");
  const [newContent, setNewContent] = useState(DEFAULT_SKILL_MD);
  const [drawer, setDrawer] = useState<{ name: string; content: string; dirty?: boolean } | null>(
    null,
  );
  const [busy, setBusy] = useState(false);

  async function openSkill(name: string) {
    const res = await api<{ name: string; content: string }>(
      `/v1/skills/${encodeURIComponent(name)}`,
    );
    if (!res.ok || !res.data) {
      onToast(res.error?.message ?? "Failed to read SKILL.md", "err");
      return;
    }
    setDrawer({ name: res.data.name, content: res.data.content, dirty: false });
  }

  async function createSkill(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    const res = await api("/v1/skills", {
      method: "POST",
      body: JSON.stringify({ name: newName.trim(), content: newContent }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to save skill", "err");
      return;
    }
    setAddModal(false);
    setNewName("");
    onToast(`Saved skill "${newName.trim()}"`);
    await onRefresh();
  }

  async function saveDrawerSkill() {
    if (!drawer) return;
    setBusy(true);
    const res = await api("/v1/skills", {
      method: "POST",
      body: JSON.stringify({ name: drawer.name, content: drawer.content }),
    });
    setBusy(false);
    if (!res.ok) {
      onToast(res.error?.message ?? "Failed to update skill", "err");
      return;
    }
    setDrawer({ ...drawer, dirty: false });
    onToast(`Updated ${drawer.name}/SKILL.md`);
    await onRefresh();
  }

  async function deleteSkill(name: string) {
    const res = await api(`/v1/skills/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      onToast(`Removed skill "${name}"`);
      if (drawer?.name === name) setDrawer(null);
      await onRefresh();
    } else {
      onToast(res.error?.message ?? "Failed to delete skill", "err");
    }
  }

  const agentNameById = Object.fromEntries(agents.map((a) => [a.id, a.display_name]));

  return (
    <div className="page-container">
      <section>
        <div className="section-head">
          <h2 className="section-title">
            <Sparkles size={13} /> Shared Agent Skills ({skills.length})
          </h2>
          <div style={{ display: "flex", gap: 8 }}>
            <button type="button" className="btn sm" onClick={onSyncAgents}>
              <RefreshCw size={13} /> Sync Agents
            </button>
            <button type="button" className="btn primary sm" onClick={() => setAddModal(true)}>
              <Plus size={14} /> Add Skill
            </button>
          </div>
        </div>

        {skills.length === 0 ? (
          <div className="empty-card">
            <BookOpen size={24} style={{ color: "var(--text-muted)" }} />
            <div className="card-title">No shared skills in vault yet</div>
            <p className="card-sub">
              Click <strong>Sync Agents</strong> to generate <span className="mono">coffer-guide</span> or add a custom skill.
            </p>
            <div style={{ display: "flex", gap: 8 }}>
              <button type="button" className="btn sm" onClick={onSyncAgents}>
                <RefreshCw size={13} /> Sync Agents
              </button>
              <button type="button" className="btn primary sm" onClick={() => setAddModal(true)}>
                <Plus size={14} /> Add Skill
              </button>
            </div>
          </div>
        ) : (
          <div className="card-grid">
            {skills.map((summary) => {
              const skill = summary.name;
              const syncedIds = agents
                .filter((a) => a.installed && a.synced_skills > 0)
                .map((a) => a.id);
              const isGuide = skill === "coffer-guide";
              const requires = summary.requires ?? { commands: [], secrets: [], tools: [] };
              const requiresCount =
                (requires.commands?.length ?? 0) +
                (requires.secrets?.length ?? 0) +
                (requires.tools?.length ?? 0);
              return (
                <div key={skill} className="card interactive">
                  <div className="card-row">
                    <div className="card-head">
                      <div
                        className="icon-tile"
                        style={
                          isGuide
                            ? { background: "var(--accent-soft)", color: "var(--accent-text)" }
                            : undefined
                        }
                      >
                        {isGuide ? <Sparkles size={17} /> : <BookOpen size={17} />}
                      </div>
                      <div style={{ minWidth: 0 }}>
                        <h3 className="card-title mono">{skill}</h3>
                        <p className="card-sub">
                          {isGuide
                            ? "Auto-generated CLI + Knowledge TOC skill"
                            : `vault/skills/${skill}/SKILL.md`}
                        </p>
                      </div>
                    </div>
                    {isGuide && <span className="badge accent">Built-in</span>}
                  </div>

                  <div className="meta-line">
                    {syncedIds.length === 0 ? (
                      <span className="badge">Not symlinked yet</span>
                    ) : (
                      <div className="avatar-stack">
                        {syncedIds.map((aid) => (
                          <span key={aid} className="avatar-chip" title={`Synced to ${agentNameById[aid] ?? aid}`}>
                            <AgentBrandIcon agentId={aid} theme={theme} size={13} />
                            {agentNameById[aid] ?? aid}
                          </span>
                        ))}
                      </div>
                    )}
                    {requiresCount > 0 && (
                      <span className="badge accent" title={[
                        requires.commands?.length ? `commands: ${requires.commands.join(", ")}` : "",
                        requires.secrets?.length ? `secrets: ${requires.secrets.join(", ")}` : "",
                        requires.tools?.length ? `tools: ${requires.tools.join(", ")}` : "",
                      ].filter(Boolean).join(" · ")}>
                        requires: {requiresCount}
                      </span>
                    )}
                    {summary.valid ? (
                      <span className="badge emerald">valid</span>
                    ) : (
                      <span className="badge crimson">invalid</span>
                    )}
                    {!summary.enabled && <span className="badge amber">disabled</span>}
                  </div>

                  <div className="card-row" style={{ marginTop: 14, justifyContent: "flex-end", gap: 6 }}>
                    <button
                      type="button"
                      className="btn ghost sm"
                      onClick={async () => {
                        const res = await api(`/v1/skills/${encodeURIComponent(skill)}/toggle`, {
                          method: "POST",
                          body: JSON.stringify({ enabled: !summary.enabled }),
                        });
                        if (!res.ok) {
                          onToast(res.error?.message ?? "Failed to toggle skill", "err");
                          return;
                        }
                        onToast(`${skill} ${summary.enabled ? "disabled" : "enabled"}`);
                        await onRefresh();
                      }}
                    >
                      {summary.enabled ? "Disable" : "Enable"}
                    </button>
                    <button type="button" className="btn sm" onClick={() => openSkill(skill)}>
                      <Eye size={13} /> {isGuide ? "Preview" : "Inspect / Edit"}
                    </button>
                    {!isGuide && (
                      <button
                        type="button"
                        className="btn ghost sm"
                        aria-label={`Delete ${skill}`}
                        onClick={() => deleteSkill(skill)}
                      >
                        <Trash2 size={13} />
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {addModal && (
        <Modal
          title="Add Shared Skill"
          subtitle="Writes vault/skills/<name>/SKILL.md and can be symlinked into all installed agents"
          wide
          onClose={() => setAddModal(false)}
        >
          <form onSubmit={createSkill} style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div className="field">
              <label className="field-label">Skill Slug</label>
              <input
                className="input mono"
                placeholder="code-review"
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                required
              />
            </div>
            <div className="field">
              <label className="field-label">SKILL.md Content</label>
              <textarea
                className="textarea mono"
                style={{ minHeight: 240, fontSize: 12.5 }}
                value={newContent}
                onChange={(e) => setNewContent(e.target.value)}
                required
              />
            </div>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" className="btn ghost" onClick={() => setAddModal(false)}>
                Cancel
              </button>
              <button type="submit" className="btn primary" disabled={busy}>
                Create Skill
              </button>
            </div>
          </form>
        </Modal>
      )}

      {drawer && (
        <Drawer
          title={drawer.name}
          subtitle={`~/.coffer-v2/vault/skills/${drawer.name}/SKILL.md`}
          onClose={() => setDrawer(null)}
        >
          {drawer.name === "coffer-guide" ? (
            <>
              <pre className="code-block mono" style={{ flex: 1 }}>
                {drawer.content}
              </pre>
              <div style={{ display: "flex", justifyContent: "flex-end" }}>
                <button type="button" className="btn primary sm" onClick={onSyncAgents}>
                  <RefreshCw size={13} /> Regenerate & Sync
                </button>
              </div>
            </>
          ) : (
            <>
              <textarea
                className="textarea mono"
                style={{ flex: 1, minHeight: 360 }}
                value={drawer.content}
                onChange={(e) => setDrawer({ ...drawer, content: e.target.value, dirty: true })}
              />
              <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
                <button type="button" className="btn ghost" onClick={() => setDrawer(null)}>
                  Close
                </button>
                <button
                  type="button"
                  className="btn primary"
                  disabled={busy || !drawer.dirty}
                  onClick={saveDrawerSkill}
                >
                  Save SKILL.md
                </button>
              </div>
            </>
          )}
        </Drawer>
      )}
    </div>
  );
}
