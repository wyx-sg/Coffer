import { useEffect, useState } from "react";
import { Clock, Copy, Eye, KeyRound, RefreshCw, Trash2 } from "lucide-react";
import { api, revealSecretWithPresence } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import {
  ConfirmDialog,
  DetailHeader,
  DetailSection,
  EmptyState,
  EntityCard,
  EntityGrid,
  ErrorCallout,
  FormRow,
  PageHeader,
  PathLine,
  SearchField,
  SkeletonCards,
  StatusPill,
} from "@/components/AppUi";
import { copyText, formatEpoch, formatRelative, humanizeSecretName, navigate, useApi, useFilter, useQueryState } from "@/lib/hooks";
import type {
  PendingApproval,
  SecretBindingView,
  SecretDetail,
  SecretSummaryItem,
  SecretUsageItem,
} from "@/types";

export function SecretsPage({ secretName }: { secretName?: string }) {
  if (secretName) return <SecretDetailPage name={secretName} />;
  return <SecretsListPage />;
}

function SecretsListPage() {
  const { toast } = useToast();
  const [q, setQ] = useQueryState("q");
  const details = useApi<{ items: SecretSummaryItem[] }>("/v1/secrets/details");
  const approvals = useApi<{ pending: PendingApproval[] }>("/v1/approvals");
  const [addOpen, setAddOpen] = useState(false);
  const [name, setName] = useState("");
  const [label, setLabel] = useState("");
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);

  const pendingSecrets = new Set(
    (approvals.data?.pending ?? [])
      .filter((item) => item.kind === "secret_destination_binding")
      .map((item) => item.env),
  );
  const items = useFilter(details.data?.items ?? [], q, (item) => [
    item.name,
    humanizeSecretName(item.name),
    ...item.bound_targets,
  ]);

  async function addSecret() {
    const clean = name.trim().toUpperCase();
    if (!clean || !value) {
      toast.error("Name and value are required");
      return;
    }
    setBusy(true);
    const res = await api("/v1/secrets", {
      method: "POST",
      body: JSON.stringify({ name: clean, value: value.trim(), label: label.trim() || undefined }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(`Stored secret://${clean}`);
      setAddOpen(false);
      setName("");
      setLabel("");
      setValue("");
      await details.reload();
    } else {
      toast.error(res.error?.message ?? "Store failed", { description: res.error?.next_action });
    }
  }

  return (
    <div>
      <PageHeader
        title="Secrets"
        subtitle="Encrypted secret:// references injected only at execution time."
        actions={
          <>
            <SearchField value={q} onChange={setQ} placeholder="Search secrets…" />
            <Button size="sm" onClick={() => setAddOpen(true)}><KeyRound /> Add secret</Button>
          </>
        }
      />
      {pendingSecrets.size > 0 ? (
        <div className="mb-3 flex items-center justify-between gap-2 rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">
          <span>{pendingSecrets.size} destination(s) waiting for approval in the menu bar</span>
          <Button size="sm" variant="outline" onClick={() => navigate("/settings/security")}>Open approvals info</Button>
        </div>
      ) : null}
      <ErrorCallout error={details.error} onRetry={() => void details.reload()} />
      {details.loading && !details.data ? <SkeletonCards count={4} /> : null}
      {details.data ? (
        <EntityGrid>
          {items.map((item) => {
            const local = item.bound_targets.includes("local_process");
            const pending = pendingSecrets.has(item.name);
            const tone = pending ? "pending" : item.bound_targets.length > 0 ? "ok" : "off";
            const statusLabel = pending ? "Pending approval" : item.bound_targets.length > 0 ? "In use" : "Unused";
            return (
              <EntityCard
                key={item.name}
                icon={<KeyRound className="size-4" />}
                title={humanizeSecretName(item.name)}
                subtitle={item.uri}
                pill={<StatusPill tone={tone} label={statusLabel} />}
                rows={[
                  { label: "Destinations", value: String(item.bound_targets.length) },
                  { label: "Local processes", value: local ? "Any process" : "No" },
                  { label: "Cipher", value: item.cipher },
                  { label: "Reference", value: item.name },
                ]}
                onClick={() => navigate(`/secrets/${encodeURIComponent(item.name)}`)}
              />
            );
          })}
          {items.length === 0 && q ? (
            <EmptyState className="entity-grid-span" title={`No secrets match "${q}"`} action={<Button size="sm" onClick={() => setQ("")}>Clear search</Button>} />
          ) : null}
          {items.length === 0 && !q ? (
            <EmptyState
              className="entity-grid-span"
              icon={<KeyRound className="size-5" />}
              title="No secrets yet"
              description="Store credentials once, then reference them as secret://<name> in providers, channels, MCP servers and HTTP tools."
              action={<Button size="sm" onClick={() => setAddOpen(true)}><KeyRound /> Add secret</Button>}
            />
          ) : null}
        </EntityGrid>
      ) : null}

      <Dialog open={addOpen} onOpenChange={setAddOpen}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader><DialogTitle>Add secret</DialogTitle></DialogHeader>
          <div className="grid gap-3">
            <FormRow label="Name" hint="Stored as secret://<NAME>">
              <div className="flex items-center gap-2">
                <span className="font-mono text-xs text-text-muted">secret://</span>
                <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="JIRA_TOKEN" className="flex-1 font-mono" />
              </div>
            </FormRow>
            <FormRow label="Readable label (optional)">
              <Input value={label} onChange={(e) => setLabel(e.target.value)} placeholder="Jira API token" />
            </FormRow>
            <FormRow label="Value">
              <PasswordInput value={value} onChange={(e) => setValue(e.target.value)} placeholder="Paste secret value" />
            </FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setAddOpen(false)}>Cancel</Button>
            <Button loading={busy} onClick={() => void addSecret()}>Save secret</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function SecretDetailPage({ name }: { name: string }) {
  const { toast } = useToast();
  const detail = useApi<SecretDetail>(`/v1/secrets/${encodeURIComponent(name)}`);
  const usage = useApi<{ name: string; used_by: SecretUsageItem[] }>(`/v1/secrets/${encodeURIComponent(name)}/usage`);
  const [replaceOpen, setReplaceOpen] = useState(false);
  const [newValue, setNewValue] = useState("");
  const [revealOpen, setRevealOpen] = useState(false);
  const [revealed, setRevealed] = useState<string | null>(null);
  const [countdown, setCountdown] = useState(30);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [confirmName, setConfirmName] = useState("");
  const [revokeTarget, setRevokeTarget] = useState<SecretBindingView | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!revealOpen) {
      setRevealed(null);
      setCountdown(30);
      return;
    }
    const timer = setInterval(() => {
      setCountdown((value) => {
        if (value <= 1) {
          setRevealOpen(false);
          setRevealed(null);
          return 30;
        }
        return value - 1;
      });
    }, 1000);
    return () => clearInterval(timer);
  }, [revealOpen]);

  async function replaceValue() {
    if (!newValue.trim()) return;
    setBusy(true);
    const res = await api("/v1/secrets", {
      method: "POST",
      body: JSON.stringify({ name, value: newValue.trim() }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success("Secret value replaced");
      setReplaceOpen(false);
      setNewValue("");
      await detail.reload();
    } else toast.error(res.error?.message ?? "Replace failed", { description: res.error?.next_action });
  }

  async function reveal() {
    const res = await revealSecretWithPresence<{ value: string; expires_in_seconds: number }>(name);
    if (res.ok && res.data) {
      setRevealed(res.data.value);
      setCountdown(res.data.expires_in_seconds ?? 30);
      setRevealOpen(true);
    } else {
      toast.error(res.error?.message ?? "Reveal failed", { description: res.error?.next_action });
    }
  }

  async function revoke() {
    if (!revokeTarget) return;
    const res = await api(`/v1/secrets/${encodeURIComponent(name)}/bindings/${revokeTarget.id}`, { method: "DELETE" });
    if (res.ok) {
      toast.success("Binding revoked");
      setRevokeTarget(null);
      await detail.reload();
    } else toast.error(res.error?.message ?? "Revoke failed");
  }

  async function deleteSecret() {
    if (confirmName !== name) return;
    const res = await api(`/v1/secrets/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success("Secret deleted");
      navigate("/secrets");
    } else toast.error(res.error?.message ?? "Delete failed");
  }

  if (detail.loading && !detail.data) return <SkeletonCards count={2} />;
  if (!detail.data) {
    return (
      <div>
        <DetailHeader title="Secret not found" onBack={() => navigate("/secrets")} />
        <ErrorCallout error={detail.error ?? { error_code: "secret_not_found", message: `Secret not found: secret://${name}` }} />
      </div>
    );
  }
  const data = detail.data;
  const inUse = data.bindings.length > 0;

  return (
    <div>
      <DetailHeader
        icon={<KeyRound className="size-4" />}
        title={data.label || humanizeSecretName(data.name)}
        subtitle={data.uri}
        pill={<StatusPill tone={inUse ? "ok" : "off"} label={inUse ? "In use" : "Unused"} />}
        onBack={() => navigate("/secrets")}
        actions={
          <>
            <Button size="sm" variant="outline" onClick={() => void copyText(data.uri).then((ok) => toast.success(ok ? "Reference copied" : "Copy failed"))}><Copy /> Copy reference</Button>
            <Button size="sm" variant="outline" onClick={() => setReplaceOpen(true)}>Replace value…</Button>
            <Button size="sm" onClick={() => void reveal()}><Eye /> Reveal…</Button>
          </>
        }
      />
      <ErrorCallout error={detail.error} onRetry={() => void detail.reload()} />

      <DetailSection title={`Destinations · ${data.bindings.length}`}>
        {data.bindings.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">
            No approved destinations. Approvals appear in the menu bar when a provider, channel, MCP server or HTTP tool first uses this secret.
          </div>
        ) : (
          <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
            {data.bindings.map((binding) => (
              <div key={binding.id} className="flex items-center gap-2 border-b border-border-subtle px-3 py-2.5 last:border-0">
                <StatusPill tone={binding.kind === "local_process" ? "warn" : "ok"} label={binding.kind} />
                <span className="mono-wrap min-w-0 flex-1 truncate text-xs">{binding.target === "local_process" ? "Any process on this Mac (coffer run)" : binding.target}</span>
                <Button size="sm" variant="danger" onClick={() => setRevokeTarget(binding)}>Revoke</Button>
              </div>
            ))}
          </div>
        )}
      </DetailSection>

      <DetailSection title={`Used by · ${usage.data?.used_by?.length ?? 0}`}>
        {(usage.data?.used_by ?? []).length === 0 ? (
          <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">Not referenced by any configured object.</div>
        ) : (
          <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
            {(usage.data?.used_by ?? []).map((item, index) => (
              <button
                type="button"
                key={`${item.kind}:${item.id}:${index}`}
                onClick={() => navigate(item.route)}
                className="flex w-full items-center gap-3 border-b border-border-subtle px-3 py-2 text-left text-xs last:border-0 hover:bg-surface-hover"
              >
                <StatusPill tone="off" label={item.kind} />
                <span className="font-label">{item.name}</span>
                <span className="truncate text-text-muted">{item.detail}</span>
                <span className="ml-auto font-mono text-2xs text-text-subtle">{item.route}</span>
              </button>
            ))}
          </div>
        )}
      </DetailSection>

      <DetailSection title="Details">
        <div className="grid gap-2 rounded-xl border border-border bg-surface-raised p-3 text-xs sm:grid-cols-3">
          <div><span className="text-text-subtle">Cipher</span><div>{data.cipher}</div></div>
          <div><span className="text-text-subtle">Created</span><div>{formatEpoch(data.created_at)}</div></div>
          <div><span className="text-text-subtle">Updated</span><div>{formatEpoch(data.updated_at)}</div></div>
          {data.description ? <div className="sm:col-span-3"><span className="text-text-subtle">Description</span><div>{data.description}</div></div> : null}
        </div>
      </DetailSection>

      <DetailSection title="Danger zone">
        <div className="flex items-center justify-between gap-3 rounded-xl border border-danger/30 bg-danger-soft/40 px-3 py-2.5">
          <div className="text-xs text-text-muted">
            {inUse ? "This secret is in use. Deleting it breaks every reference until replaced." : "Permanently remove this encrypted secret."}
          </div>
          <Button size="sm" variant="danger" onClick={() => { setConfirmName(""); setDeleteOpen(true); }}><Trash2 /> Delete secret…</Button>
        </div>
      </DetailSection>

      <Dialog open={replaceOpen} onOpenChange={setReplaceOpen}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader><DialogTitle>Replace secret value</DialogTitle></DialogHeader>
          <div className="grid gap-3">
            <p className="text-xs text-text-muted">Existing destinations stay approved; the next call uses the new value.</p>
            <FormRow label="New value"><PasswordInput value={newValue} onChange={(e) => setNewValue(e.target.value)} /></FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setReplaceOpen(false)}>Cancel</Button>
            <Button loading={busy} disabled={!newValue.trim()} onClick={() => void replaceValue()}>Save</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={revealOpen} onOpenChange={setRevealOpen}>
        <DialogContent className="max-w-[460px]">
          <DialogHeader><DialogTitle>secret://{name}</DialogTitle></DialogHeader>
          <div className="rounded-lg border border-warning/30 bg-warning-soft p-3">
            <div className="flex items-center justify-between text-2xs text-warning"><span>Visible for {countdown}s</span><Clock className="size-3.5" /></div>
            <pre className="mono-wrap mt-2 whitespace-pre-wrap break-all text-xs font-medium">{revealed}</pre>
          </div>
          <DialogFooter>
            <Button variant="outline" onClick={() => void copyText(revealed ?? "").then((ok) => toast.success(ok ? "Copied" : "Copy failed"))}><Copy /> Copy</Button>
            <Button onClick={() => { setRevealOpen(false); setRevealed(null); }}>Close</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={!!revokeTarget}
        onOpenChange={(open) => { if (!open) setRevokeTarget(null); }}
        title="Revoke destination binding?"
        description={`${revokeTarget?.target ?? ""} will need approval again next time.`}
        confirmLabel="Revoke binding"
        onConfirm={() => void revoke()}
      />

      <Dialog open={deleteOpen} onOpenChange={setDeleteOpen}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader><DialogTitle>Delete secret://{name}?</DialogTitle></DialogHeader>
          <div className="grid gap-3 text-xs text-text-muted">
            <p>This is irreversible. Type <span className="font-mono font-label text-text">{name}</span> to confirm.</p>
            <Input value={confirmName} onChange={(e) => setConfirmName(e.target.value)} placeholder={name} />
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDeleteOpen(false)}>Cancel</Button>
            <Button variant="danger-solid" disabled={confirmName !== name} onClick={() => void deleteSecret()}>Delete secret</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
