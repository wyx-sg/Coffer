import { useState } from "react";

const STARTER_TOML = `[group]
name = "jira"
default_env = "test"

[env.test]
base_url = "https://test.jira.local"
auth = { type = "bearer", secret = "secret://jira-token" }

[env.live]
base_url = "https://jira.local"
auth = { type = "bearer", secret = "secret://jira-token" }
require_confirm = true

[[tool]]
name = "get_issue"
method = "GET"
path = "/rest/api/2/issue/{key}"
description = "Fetch Jira issue details"

[[tool]]
name = "delete_issue"
method = "DELETE"
path = "/rest/api/2/issue/{key}"
description = "Delete a Jira issue (requires Touch ID)"
`;

export function AddSecretModal({
  onSubmit,
  onClose,
}: {
  onSubmit: (name: string, value: string) => Promise<void>;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [saving, setSaving] = useState(false);

  const submit = async () => {
    if (!name.trim() || !value) return;
    setSaving(true);
    await onSubmit(name.trim(), value);
    setSaving(false);
    onClose();
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <h2 className="page-title" style={{ fontSize: 16 }}>
          Add Encrypted Secret
        </h2>
        <p className="page-desc">
          Encrypted at rest with XChaCha20-Poly1305 + AAD under vault/secrets/.
        </p>
        <label className="field-label">Secret Name (referenced as secret://&lt;name&gt;)</label>
        <input
          className="input mono"
          autoFocus
          placeholder="jira-token"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <label className="field-label">Secret Value</label>
        <input
          className="input mono"
          type="password"
          placeholder="Paste API key or token..."
          value={value}
          onChange={(e) => setValue(e.target.value)}
        />
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 18 }}>
          <button className="btn" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" disabled={saving || !name.trim() || !value} onClick={submit}>
            {saving ? "Encrypting..." : "Encrypt & Save"}
          </button>
        </div>
      </div>
    </div>
  );
}

export function AddToolGroupModal({
  onSubmit,
  onClose,
}: {
  onSubmit: (filename: string, toml: string) => Promise<void>;
  onClose: () => void;
}) {
  const [filename, setFilename] = useState("jira");
  const [toml, setToml] = useState(STARTER_TOML);
  const [saving, setSaving] = useState(false);

  const submit = async () => {
    if (!filename.trim() || !toml.trim()) return;
    setSaving(true);
    await onSubmit(filename.trim(), toml);
    setSaving(false);
    onClose();
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-card" onClick={(e) => e.stopPropagation()}>
        <h2 className="page-title" style={{ fontSize: 16 }}>
          New Declarative HTTP Tool Group
        </h2>
        <p className="page-desc">
          Saved to ~/.coffer-v2/vault/http-tools/&lt;name&gt;.toml and indexed immediately by BM25.
        </p>
        <label className="field-label">File Name (.toml)</label>
        <input
          className="input mono"
          value={filename}
          onChange={(e) => setFilename(e.target.value)}
        />
        <label className="field-label">TOML Definition</label>
        <textarea
          className="textarea"
          value={toml}
          onChange={(e) => setToml(e.target.value)}
        />
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 8, marginTop: 18 }}>
          <button className="btn" onClick={onClose}>
            Cancel
          </button>
          <button className="btn primary" disabled={saving} onClick={submit}>
            {saving ? "Saving..." : "Save TOML"}
          </button>
        </div>
      </div>
    </div>
  );
}
