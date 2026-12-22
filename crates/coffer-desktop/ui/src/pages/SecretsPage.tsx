import { useEffect, useState } from "react";
import { Clock, Copy, Eye, KeyRound, RefreshCw, Trash2 } from "lucide-react";
import { api, revealSecretWithPresence } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import {
  ConfirmDialog,
  DangerZone,
  DetailHeader,
  DetailSection,
  EmptyState,
  EntityCard,
  EntityGrid,
  ErrorCallout,
  FormRow,
  InfoGrid,
  PageHeader,
  Panel,
  SearchField,
  SkeletonCards,
  StatusPill,
} from "@/components/AppUi";
import {
  copyText,
  formatEpoch,
  formatRelative,
  humanizeSecretName,
  navigate,
  useApi,
  useFilter,
  useQueryState,
} from "@/lib/hooks";
import type { PendingApproval, SecretBindingView, SecretDetail, SecretSummaryItem, SecretUsageItem } from "@/types";

export function SecretsPage({ secretName }: { secretName?: string }) {
  if (secretName) return <SecretDetailPage name={secretName} />;
  return <SecretsListPage />;
}

function secretKindLabel(kind: string): string {
  const labels: Record<string, string> = {
    local_process: "Local process",
    provider: "Provider",
    channel: "Channel",
    mcp: "MCP server",
    http_tool: "HTTP tool",
    skill: "Skill",
    other: "Other",
  };
  return tr(labels[kind] ?? kind);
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
      toast.error(tr("Name and value are required"));
      return;
    }
    setBusy(true);
    const res = await api("/v1/secrets", {
      method: "POST",
      body: JSON.stringify({ name: clean, value: value.trim(), label: label.trim() || undefined }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Stored secret://{name}", { name: clean }));
      setAddOpen(false);
      setName("");
      setLabel("");
      setValue("");
      await details.reload();
    } else {
      toast.error(res.error?.message ?? tr("Store failed"), { description: res.error?.next_action });
    }
  }

  return (
    <div>
      <PageHeader
        title={tr("Secrets")}
        subtitle={tr("Encrypted secret:// references injected only at execution time.")}
        actions={
          <Button size="sm" onClick={() => setAddOpen(true)}>
            <KeyRound /> {tr("Add secret")}
          </Button>
        }
        toolbar={<SearchField value={q} onChange={setQ} placeholder={tr("Search secrets…")} />}
      />
      {pendingSecrets.size > 0 ? (
        <div className="mb-3 flex items-center justify-between gap-2 rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">
          <span>
            {tr("{count} destination(s) waiting for approval in the menu bar", { count: pendingSecrets.size })}
          </span>
          <Button size="sm" variant="outline" onClick={() => navigate("/settings/security")}>
            {tr("Open approvals info")}
          </Button>
        </div>
      ) : null}
      <ErrorCallout error={details.error} onRetry={() => void details.reload()} />
      {details.loading && !details.data ? <SkeletonCards count={4} /> : null}
      {details.data ? (
        <EntityGrid>
          {items.map((item) => {
            const local = item.bound_targets.some(
              (target) => target === "local_process" || target.startsWith("local_process:"),
            );
            const pending = pendingSecrets.has(item.name);
            const tone = pending ? "pending" : item.bound_targets.length > 0 ? "ok" : "off";
            const statusLabel = pending
              ? tr("Pending approval")
              : item.bound_targets.length > 0
                ? tr("In use")
                : tr("Unused");
            return (
              <EntityCard
                key={item.name}
                icon={<KeyRound className="size-4" />}
                title={humanizeSecretName(item.name)}
                subtitle={item.uri}
                pill={<StatusPill tone={tone} label={statusLabel} />}
                rows={[
                  { label: tr("Destinations"), value: String(item.bound_targets.length) },
                  { label: tr("Local processes"), value: local ? tr("Any process") : tr("No") },
                ]}
                onClick={() => navigate(`/secrets/${encodeURIComponent(item.name)}`)}
              />
            );
          })}
          {items.length === 0 && q ? (
            <EmptyState
              className="entity-grid-span"
              title={tr('No secrets match "{query}"', { query: q })}
              action={
                <Button size="sm" onClick={() => setQ("")}>
                  {tr("Clear search")}
                </Button>
              }
            />
          ) : null}
          {items.length === 0 && !q ? (
            <EmptyState
              className="entity-grid-span"
              icon={<KeyRound className="size-5" />}
              title={tr("No secrets yet")}
              description={tr(
                "Store credentials once, then reference them as secret://<name> in providers, channels, MCP servers and HTTP tools.",
              )}
              action={
                <Button size="sm" onClick={() => setAddOpen(true)}>
                  <KeyRound /> {tr("Add secret")}
                </Button>
              }
            />
          ) : null}
        </EntityGrid>
      ) : null}

      <Dialog open={addOpen} onOpenChange={setAddOpen}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader>
            <DialogTitle>{tr("Add secret")}</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3">
            <FormRow label={tr("Name")} hint={tr("Stored as secret://<NAME>")}>
              <div className="flex items-center gap-2">
                <span className="font-mono text-xs text-text-muted">secret://</span>
                <Input
                  value={name}
                  onChange={(e) => setName(e.target.value)}
                  placeholder="JIRA_TOKEN"
                  className="flex-1 font-mono"
                />
              </div>
            </FormRow>
            <FormRow label={tr("Readable label (optional)")}>
              <Input value={label} onChange={(e) => setLabel(e.target.value)} placeholder={tr("Jira API token")} />
            </FormRow>
            <FormRow label={tr("Value")}>
              <PasswordInput
                value={value}
                onChange={(e) => setValue(e.target.value)}
                placeholder={tr("Paste secret value")}
              />
            </FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setAddOpen(false)}>
              {tr("Cancel")}
            </Button>
            <Button loading={busy} onClick={() => void addSecret()}>
              {tr("Save secret")}
            </Button>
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
      toast.success(tr("Secret value replaced"));
      setReplaceOpen(false);
      setNewValue("");
      await detail.reload();
    } else toast.error(res.error?.message ?? tr("Replace failed"), { description: res.error?.next_action });
  }

  async function reveal() {
    const res = await revealSecretWithPresence<{ value: string; expires_in_seconds: number }>(name);
    if (res.ok && res.data) {
      setRevealed(res.data.value);
      setCountdown(res.data.expires_in_seconds ?? 30);
      setRevealOpen(true);
    } else {
      toast.error(res.error?.message ?? tr("Reveal failed"), { description: res.error?.next_action });
    }
  }

  async function revoke() {
    if (!revokeTarget) return;
    const res = await api(`/v1/secrets/${encodeURIComponent(name)}/bindings/${encodeURIComponent(revokeTarget.id)}`, {
      method: "DELETE",
    });
    if (res.ok) {
      toast.success(tr("Binding revoked"));
      setRevokeTarget(null);
      await detail.reload();
    } else toast.error(res.error?.message ?? tr("Revoke failed"));
  }

  async function deleteSecret() {
    if (confirmName !== name) return;
    const res = await api(`/v1/secrets/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success(tr("Secret deleted"));
      navigate("/secrets");
    } else toast.error(res.error?.message ?? tr("Delete failed"));
  }

  if (detail.loading && !detail.data) return <SkeletonCards count={2} />;
  if (!detail.data) {
    return (
      <div>
        <DetailHeader title={tr("Secret not found")} onBack={() => navigate("/secrets")} />
        <ErrorCallout
          error={
            detail.error ?? {
              error_code: "secret_not_found",
              message: tr("Secret not found: secret://{name}", { name }),
            }
          }
        />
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
        pill={<StatusPill tone={inUse ? "ok" : "off"} label={inUse ? tr("In use") : tr("Unused")} />}
        onBack={() => navigate("/secrets")}
        actions={
          <>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                void copyText(data.uri).then((ok) => toast.success(ok ? tr("Reference copied") : tr("Copy failed")))
              }
            >
              <Copy /> {tr("Copy reference")}
            </Button>
            <Button size="sm" variant="outline" onClick={() => setReplaceOpen(true)}>
              {tr("Replace value…")}
            </Button>
            <Button size="sm" onClick={() => void reveal()}>
              <Eye /> {tr("Reveal…")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={detail.error} onRetry={() => void detail.reload()} />

      <DetailSection title={tr("Destinations · {count}", { count: data.bindings.length })}>
        {data.bindings.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">
            {tr(
              "No approved destinations. Approvals appear in the menu bar when a provider, channel, MCP server or HTTP tool first uses this secret.",
            )}
          </div>
        ) : (
          <div className="list-panel">
            {data.bindings.map((binding) => (
              <div
                key={binding.id}
                className="list-row flex items-center gap-2 border-b border-border-subtle px-3 py-2.5 last:border-0"
              >
                <StatusPill
                  tone={binding.kind === "local_process" ? "warn" : "ok"}
                  label={secretKindLabel(binding.kind)}
                />
                <span className="mono-wrap min-w-0 flex-1 truncate text-xs">
                  {binding.target === "local_process" ? tr("Any process on this Mac (coffer run)") : binding.target}
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  className="text-danger hover:bg-danger-soft/60"
                  onClick={() => setRevokeTarget(binding)}
                >
                  {tr("Revoke")}
                </Button>
              </div>
            ))}
          </div>
        )}
      </DetailSection>

      <DetailSection title={tr("Used by · {count}", { count: usage.data?.used_by?.length ?? 0 })}>
        {(usage.data?.used_by ?? []).length === 0 ? (
          <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">
            {tr("Not referenced by any configured object.")}
          </div>
        ) : (
          <div className="list-panel">
            {(usage.data?.used_by ?? []).map((item, index) => (
              <button
                type="button"
                key={`${item.kind}:${item.id}:${index}`}
                onClick={() => navigate(item.route)}
                className="list-row flex w-full items-center gap-3 border-b border-border-subtle px-3 py-2 text-left text-xs last:border-0"
              >
                <StatusPill tone="off" label={secretKindLabel(item.kind)} />
                <span className="font-label">{item.name}</span>
                <span className="truncate text-text-muted">{item.detail}</span>
                <span className="ml-auto font-mono text-2xs text-text-subtle">{item.route}</span>
              </button>
            ))}
          </div>
        )}
      </DetailSection>

      <DetailSection title={tr("Details")}>
        <Panel className="p-4">
          <InfoGrid
            items={[
              { label: tr("Cipher"), value: <span className="font-mono text-[11.5px]">{data.cipher}</span> },
              { label: tr("Created"), value: formatEpoch(data.created_at) },
              { label: tr("Updated"), value: formatEpoch(data.updated_at) },
              ...(data.description ? [{ label: tr("Description"), value: data.description, wide: true }] : []),
            ]}
          />
        </Panel>
      </DetailSection>

      <DangerZone
        description={
          inUse
            ? tr("This secret is in use. Deleting it breaks every reference until replaced.")
            : tr("Permanently remove this encrypted secret.")
        }
        action={
          <Button
            size="sm"
            variant="danger"
            onClick={() => {
              setConfirmName("");
              setDeleteOpen(true);
            }}
          >
            <Trash2 /> {tr("Delete secret…")}
          </Button>
        }
      />

      <Dialog open={replaceOpen} onOpenChange={setReplaceOpen}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader>
            <DialogTitle>{tr("Replace secret value")}</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3">
            <p className="text-xs text-text-muted">
              {tr("Existing destinations stay approved; the next call uses the new value.")}
            </p>
            <FormRow label={tr("New value")}>
              <PasswordInput value={newValue} onChange={(e) => setNewValue(e.target.value)} />
            </FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setReplaceOpen(false)}>
              {tr("Cancel")}
            </Button>
            <Button loading={busy} disabled={!newValue.trim()} onClick={() => void replaceValue()}>
              {tr("Save")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={revealOpen} onOpenChange={setRevealOpen}>
        <DialogContent className="max-w-[460px]">
          <DialogHeader>
            <DialogTitle>secret://{name}</DialogTitle>
          </DialogHeader>
          <div className="rounded-lg border border-warning/30 bg-warning-soft p-3">
            <div className="flex items-center justify-between text-2xs text-warning">
              <span>{tr("Visible for {countdown}s", { countdown })}</span>
              <Clock className="size-3.5" />
            </div>
            <pre className="mono-wrap mt-2 whitespace-pre-wrap break-all text-xs font-medium">{revealed}</pre>
          </div>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() =>
                void copyText(revealed ?? "").then((ok) => toast.success(ok ? tr("Copied") : tr("Copy failed")))
              }
            >
              <Copy /> {tr("Copy")}
            </Button>
            <Button
              onClick={() => {
                setRevealOpen(false);
                setRevealed(null);
              }}
            >
              {tr("Close")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={!!revokeTarget}
        onOpenChange={(open) => {
          if (!open) setRevokeTarget(null);
        }}
        title={tr("Revoke destination binding?")}
        description={tr("{target} will need approval again next time.", { target: revokeTarget?.target ?? "" })}
        confirmLabel={tr("Revoke binding")}
        onConfirm={() => void revoke()}
      />

      <Dialog open={deleteOpen} onOpenChange={setDeleteOpen}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader>
            <DialogTitle>{tr("Delete secret://{name}?", { name })}</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3 text-xs text-text-muted">
            <p>
              {tr("This is irreversible. Type")} <span className="font-mono font-label text-text">{name}</span>{" "}
              {tr("to confirm.")}
            </p>
            <Input value={confirmName} onChange={(e) => setConfirmName(e.target.value)} placeholder={name} />
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDeleteOpen(false)}>
              {tr("Cancel")}
            </Button>
            <Button variant="danger-solid" disabled={confirmName !== name} onClick={() => void deleteSecret()}>
              {tr("Delete secret")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
