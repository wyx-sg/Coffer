import { useState } from "react";
import { Activity, Copy, KeyRound, MoreHorizontal, Plus, RefreshCw, RotateCw, Trash2 } from "lucide-react";
import { api } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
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
  toneForStatus,
} from "@/components/AppUi";
import { ProviderBrandIcon } from "@/components/BrandIcons";
import { copyText, formatNumber, navigate, useApi, useFilter, useQueryState } from "@/lib/hooks";
import { useResolvedTheme } from "@/theme";
import type {
  AgentProviderBinding,
  ProviderEntry,
  ProviderHealth,
  StatusSnapshot,
  UsageSummary,
} from "@/types";

export function ProvidersPage({ providerName }: { providerName?: string }) {
  if (providerName) return <ProviderDetailPage name={providerName} />;
  return <ProvidersListPage />;
}

function healthMap(list: ProviderHealth[] | undefined): Record<string, ProviderHealth> {
  const map: Record<string, ProviderHealth> = {};
  for (const item of list ?? []) map[item.provider] = item;
  return map;
}

function bindingsMap(data: unknown): Record<string, AgentProviderBinding> {
  if (!data || typeof data !== "object") return {};
  const record = data as Record<string, unknown>;
  return ((record.agents && typeof record.agents === "object" ? record.agents : record) as Record<string, AgentProviderBinding>);
}

function usedByAgents(bindings: Record<string, AgentProviderBinding>, provider: string): string[] {
  return Object.entries(bindings)
    .filter(([, binding]) => binding && binding.provider === provider)
    .map(([agent]) => agent);
}

function ProvidersListPage() {
  const { toast } = useToast();
  const theme = useResolvedTheme();
  const [q, setQ] = useQueryState("q");
  const providers = useApi<{ providers: ProviderEntry[] }>("/v1/providers");
  const health = useApi<{ health: ProviderHealth[] }>("/v1/providers/health");
  const bindings = useApi<Record<string, unknown>>("/v1/providers/bindings");
  const usage = useApi<UsageSummary>("/v1/usage?window=today");
  const status = useApi<StatusSnapshot>("/v1/status");
  const [editOpen, setEditOpen] = useState(false);
  const [editing, setEditing] = useState<ProviderEntry | null>(null);
  const [rotateOpen, setRotateOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  const healthByProvider = healthMap(health.data?.health);
  const bindingMap = bindingsMap(bindings.data);
  const list = useFilter(providers.data?.providers ?? [], q, (provider) => [
    provider.name,
    provider.kind,
    provider.base_url,
    ...(provider.models ?? []),
  ]);
  const proxy = status.data?.proxy;
  const proxyAddr = proxy?.bound_addr || "127.0.0.1:38472";
  const totalTokens = (usage.data?.input_tokens ?? 0) + (usage.data?.output_tokens ?? 0) + (usage.data?.cache_read_tokens ?? 0);

  async function rotateToken() {
    setBusy(true);
    const res = await api<{ warning?: string | null }>("/v1/proxy/token/rotate", { method: "POST", body: "{}" });
    setBusy(false);
    if (res.ok) {
      toast.success("Proxy tokens rotated");
      if (res.data?.warning) toast.info("Some bound agents need reprojection", { description: res.data.warning });
      await status.reload();
    } else toast.error(res.error?.message ?? "Rotate failed", { description: res.error?.next_action });
  }

  return (
    <div>
      <PageHeader
        title="Providers"
        subtitle="Model provider routing through the local Coffer proxy."
        actions={
          <>
            <SearchField value={q} onChange={setQ} placeholder="Search providers…" />
            <Button size="sm" onClick={() => { setEditing(null); setEditOpen(true); }}><Plus /> Add provider</Button>
          </>
        }
      />

      <div className="mb-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-border bg-surface-raised px-4 py-3 shadow-lifted">
        <div className="flex min-w-0 flex-1 flex-wrap items-center gap-x-4 gap-y-1 text-xs">
          <span className="flex items-center gap-2 font-label">
            <Activity className="size-3.5 text-accent" /> Proxy <span className="font-mono">{proxyAddr}</span>
            <StatusPill tone={toneForStatus(proxy?.status ?? "running")} label={proxy?.status ?? "running"} />
          </span>
          <span className="text-text-muted">
            Today <span className="font-mono text-text">{formatNumber(usage.data?.requests)} req</span> ·{" "}
            <span className="font-mono text-text">{formatNumber(totalTokens)} tok</span> ·{" "}
            <span className="font-mono text-success">{Math.round(usage.data?.cache_hit_ratio_pct ?? 0)}% cache</span> ·{" "}
            <span className="font-mono text-text">{Math.round(usage.data?.avg_latency_ms ?? 0)} ms avg</span>
          </span>
        </div>
        <Popover>
          <PopoverTrigger asChild>
            <Button size="icon-sm" variant="ghost" aria-label="Proxy actions"><MoreHorizontal /></Button>
          </PopoverTrigger>
          <PopoverContent align="end" className="w-[230px] p-1.5">
            <button type="button" className="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-xs hover:bg-surface-hover" onClick={() => void copyText(`http://${proxyAddr}`).then((ok) => toast.success(ok ? "Proxy URL copied" : "Copy failed"))}>
              <Copy className="size-3.5" /> Copy proxy URL
            </button>
            <button type="button" className="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-xs hover:bg-surface-hover" onClick={() => setRotateOpen(true)}>
              <RotateCw className="size-3.5" /> Rotate proxy token…
            </button>
            <button type="button" className="flex w-full items-center gap-2 rounded px-2 py-1.5 text-left text-xs hover:bg-surface-hover" onClick={() => void copyText("coffer usage --json").then((ok) => toast.success(ok ? "Command copied" : "Copy failed"))}>
              <Copy className="size-3.5" /> Copy usage command
            </button>
          </PopoverContent>
        </Popover>
      </div>
      {proxy?.status === "degraded" ? (
        <ErrorCallout error={{ error_code: "proxy_degraded", message: proxy.degraded_reason ?? "Managed proxy is degraded", next_action: "Check Settings › Service and daemon logs" }} />
      ) : null}
      <ErrorCallout error={providers.error ?? health.error} onRetry={() => void providers.reload()} />
      {providers.loading && !providers.data ? <SkeletonCards count={4} /> : null}
      {providers.data ? (
        <EntityGrid>
          {list.map((provider) => {
            const healthItem = healthByProvider[provider.name];
            const enabled = provider.enabled !== false;
            const state = !enabled ? "Paused" : healthItem?.status ?? "Not checked";
            const usedBy = usedByAgents(bindingMap, provider.name);
            const keyRejected = healthItem?.status === "key_rejected";
            return (
              <EntityCard
                key={provider.name}
                icon={<ProviderBrandIcon kind={provider.kind} theme={theme} size={18} />}
                title={provider.name}
                subtitle={provider.base_url}
                pill={<StatusPill tone={!enabled ? "off" : toneForStatus(state)} label={state.replace(/_/g, " ")} title={healthItem?.message} />}
                rows={[
                  { label: "Kind", value: provider.kind },
                  { label: "Secret", value: provider.secret },
                  { label: "Models", value: String(provider.models?.length ?? 0) },
                  { label: "Used by", value: usedBy.length ? `${usedBy.length} agent${usedBy.length > 1 ? "s" : ""}` : "None" },
                ]}
                onClick={() => navigate(`/providers/${encodeURIComponent(provider.name)}`)}
                footer={
                  <div className="flex items-center gap-2" onClick={(event) => event.stopPropagation()}>
                    {keyRejected ? (
                      <Button size="sm" variant="outline" onClick={() => navigate(`/providers/${encodeURIComponent(provider.name)}`)}>Replace key</Button>
                    ) : null}
                    <Switch
                      checked={enabled}
                      aria-label={`Enable ${provider.name}`}
                      onCheckedChange={async () => {
                        const res = await api(`/v1/providers/${encodeURIComponent(provider.name)}/toggle`, { method: "POST", body: "{}" });
                        if (res.ok) await providers.reload();
                        else toast.error(res.error?.message ?? "Toggle failed");
                      }}
                    />
                  </div>
                }
              />
            );
          })}
          {list.length === 0 && q ? (
            <EmptyState className="entity-grid-span" title={`No providers match "${q}"`} action={<Button size="sm" onClick={() => setQ("")}>Clear search</Button>} />
          ) : null}
          {list.length === 0 && !q ? (
            <EmptyState
              className="entity-grid-span"
              icon={<KeyRound className="size-5" />}
              title="No model providers yet"
              description="Add an Anthropic, OpenAI or Gemini-compatible endpoint to route agents through the local proxy."
              action={<Button size="sm" onClick={() => { setEditing(null); setEditOpen(true); }}><Plus /> Add provider</Button>}
            />
          ) : null}
        </EntityGrid>
      ) : null}

      <ProviderDialog
        open={editOpen}
        onOpenChange={setEditOpen}
        initial={editing}
        onSaved={() => { void providers.reload(); void health.reload(); void bindings.reload(); }}
      />
      <ConfirmDialog
        open={rotateOpen}
        onOpenChange={setRotateOpen}
        title="Rotate proxy token?"
        description="Every stored agent proxy token is replaced and bound agents are re-projected. Running agent sessions may need restart."
        confirmLabel="Rotate token"
        onConfirm={() => void rotateToken()}
      />
    </div>
  );
}

function ProviderDialog({
  open,
  onOpenChange,
  initial,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initial: ProviderEntry | null;
  onSaved: () => void;
}) {
  const { toast } = useToast();
  const [name, setName] = useState(initial?.name ?? "");
  const [kind, setKind] = useState(initial?.kind ?? "anthropic");
  const [baseUrl, setBaseUrl] = useState(initial?.base_url ?? "");
  const [secret, setSecret] = useState(initial?.secret ?? "");
  const [secretValue, setSecretValue] = useState("");
  const [models, setModels] = useState((initial?.models ?? []).join(", "));
  const [busy, setBusy] = useState(false);
  const [confirmBaseUrl, setConfirmBaseUrl] = useState(false);

  async function save() {
    const payload = {
      name: name.trim(),
      kind,
      base_url: baseUrl.trim(),
      secret: secret.trim().startsWith("secret://") ? secret.trim() : `secret://${secret.trim()}`,
      models: models.split(",").map((v) => v.trim()).filter(Boolean),
      secret_value: secretValue.trim() || undefined,
    };
    if (!payload.name || !payload.base_url || !secret.trim()) {
      toast.error("Name, base URL and secret name are required");
      return;
    }
    if (initial && initial.base_url !== payload.base_url && !confirmBaseUrl) {
      setConfirmBaseUrl(true);
      return;
    }
    setBusy(true);
    const res = await api("/v1/providers", { method: "POST", body: JSON.stringify(payload) });
    setBusy(false);
    if (res.ok) {
      toast.success("Provider saved", { description: "If this uses a new secret destination, approve it in the menu bar." });
      setConfirmBaseUrl(false);
      onOpenChange(false);
      onSaved();
    } else toast.error(res.error?.message ?? "Save failed", { description: res.error?.next_action });
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[540px]">
        <DialogHeader><DialogTitle>{initial ? `Edit ${initial.name}` : "Add provider"}</DialogTitle></DialogHeader>
        <div className="grid gap-3">
          <div className="grid grid-cols-2 gap-3">
            <FormRow label="Name"><Input value={name} onChange={(e) => setName(e.target.value)} placeholder="anthropic" /></FormRow>
            <FormRow label="Kind">
              <Select value={kind} onValueChange={(value) => setKind(value as ProviderEntry["kind"])}>
                <SelectTrigger><SelectValue /></SelectTrigger>
                <SelectContent>
                  <SelectItem value="anthropic">Anthropic</SelectItem>
                  <SelectItem value="openai">OpenAI</SelectItem>
                  <SelectItem value="gemini">Gemini</SelectItem>
                </SelectContent>
              </Select>
            </FormRow>
          </div>
          <FormRow label="Base URL"><Input value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://api.anthropic.com" /></FormRow>
          <div className="grid grid-cols-2 gap-3">
            <FormRow label="Key secret name"><Input value={secret} onChange={(e) => setSecret(e.target.value)} placeholder="ANTHROPIC_KEY" className="font-mono" /></FormRow>
            <FormRow label={initial ? "New key value (optional)" : "Key value"}>
              <PasswordInput value={secretValue} onChange={(e) => setSecretValue(e.target.value)} placeholder={initial ? "Leave blank to keep" : "sk-…"} />
            </FormRow>
          </div>
          <FormRow label="Models" hint="Comma separated model IDs (optional)">
            <Input value={models} onChange={(e) => setModels(e.target.value)} placeholder="claude-sonnet-4-5, claude-haiku-4-5" />
          </FormRow>
          {confirmBaseUrl ? (
            <div className="rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">
              Your key secret:{secret} will be sent to <b>{baseUrl}</b> instead of {initial?.base_url}. Saving requires a new destination approval in the menu bar.
            </div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button loading={busy} onClick={() => void save()}>{confirmBaseUrl ? "Save with new endpoint" : "Save provider"}</Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function ProviderDetailPage({ name }: { name: string }) {
  const { toast } = useToast();
  const theme = useResolvedTheme();
  const providers = useApi<{ providers: ProviderEntry[] }>("/v1/providers");
  const health = useApi<{ health: ProviderHealth[] }>("/v1/providers/health");
  const bindings = useApi<Record<string, unknown>>("/v1/providers/bindings");
  const [editOpen, setEditOpen] = useState(false);
  const [replaceOpen, setReplaceOpen] = useState(false);
  const [newKey, setNewKey] = useState("");
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  const provider = providers.data?.providers.find((item) => item.name === name);
  const healthItem = health.data?.health.find((item) => item.provider === name);
  const usedBy = usedByAgents(bindingsMap(bindings.data), name);

  async function testHealth() {
    setBusy(true);
    const res = await api<ProviderHealth>(`/v1/providers/${encodeURIComponent(name)}/health`, { method: "POST", body: "{}" });
    setBusy(false);
    if (res.ok && res.data) {
      toast.success(`Health: ${res.data.status}`, { description: res.data.message });
      await health.reload();
    } else toast.error(res.error?.message ?? "Health probe failed", { description: res.error?.next_action });
  }

  async function replaceKey() {
    if (!provider || !newKey.trim()) return;
    const secretName = provider.secret.replace(/^secret:\/\//, "");
    setBusy(true);
    const res = await api("/v1/secrets", { method: "POST", body: JSON.stringify({ name: secretName, value: newKey.trim() }) });
    setBusy(false);
    if (res.ok) {
      toast.success("Key replaced");
      setReplaceOpen(false);
      setNewKey("");
      await testHealth();
    } else toast.error(res.error?.message ?? "Replace failed", { description: res.error?.next_action });
  }

  async function toggle(enabled: boolean) {
    const res = await api(`/v1/providers/${encodeURIComponent(name)}/toggle`, { method: "POST", body: "{}" });
    if (res.ok) await providers.reload();
    else toast.error(res.error?.message ?? "Toggle failed");
  }

  async function removeProvider() {
    const res = await api(`/v1/providers/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success("Provider deleted");
      navigate("/providers");
    } else toast.error(res.error?.message ?? "Delete failed", { description: res.error?.next_action });
  }

  if (providers.loading && !provider) return <SkeletonCards count={2} />;
  if (!provider) {
    return (
      <div>
        <DetailHeader title="Provider not found" onBack={() => navigate("/providers")} />
        <ErrorCallout error={providers.error ?? { error_code: "provider_not_found", message: `Provider not found: ${name}` }} />
      </div>
    );
  }
  const enabled = provider.enabled !== false;
  const state = !enabled ? "Paused" : healthItem?.status ?? "Not checked";

  return (
    <div>
      <DetailHeader
        icon={<ProviderBrandIcon kind={provider.kind} theme={theme} size={20} />}
        title={provider.name}
        subtitle={provider.base_url}
        pill={<StatusPill tone={!enabled ? "off" : toneForStatus(state)} label={state.replace(/_/g, " ")} />}
        onBack={() => navigate("/providers")}
        actions={
          <>
            <Button size="sm" variant="outline" loading={busy} onClick={() => void testHealth()}><RefreshCw /> Test</Button>
            <Button size="sm" variant="outline" onClick={() => setEditOpen(true)}>Edit</Button>
            <Button size="sm" variant="outline" onClick={() => setReplaceOpen(true)}>Replace key</Button>
            <Button size="sm" variant="danger" onClick={() => setDeleteOpen(true)}><Trash2 /> Delete</Button>
          </>
        }
      />
      <ErrorCallout error={providers.error ?? health.error} onRetry={() => void health.reload()} />

      <DetailSection title="Endpoint">
        <div className="grid gap-2 rounded-xl border border-border bg-surface-raised p-4 text-xs sm:grid-cols-2">
          <div><span className="text-text-subtle">Base URL</span><PathLine value={provider.base_url} /></div>
          <div><span className="text-text-subtle">Kind</span><div>{provider.kind}</div></div>
          <div><span className="text-text-subtle">Secret</span><button className="font-mono text-accent-text hover:underline" onClick={() => navigate(`/secrets/${encodeURIComponent(provider.secret.replace(/^secret:\/\//, ""))}`)}>{provider.secret}</button></div>
          <div className="flex items-center justify-between"><span className="text-text-subtle">Enabled</span><Switch checked={enabled} onCheckedChange={(checked) => void toggle(checked)} /></div>
          {healthItem ? (
            <>
              <div><span className="text-text-subtle">Latency</span><div>{healthItem.latency_ms ? `${healthItem.latency_ms} ms` : "—"}</div></div>
              <div><span className="text-text-subtle">Message</span><div className="truncate">{healthItem.message || "—"}</div></div>
            </>
          ) : null}
        </div>
      </DetailSection>

      <DetailSection title={`Models · ${provider.models?.length ?? 0}`}>
        <div className="flex flex-wrap gap-1.5 rounded-xl border border-border bg-surface-raised p-3">
          {(provider.models ?? []).map((model) => (
            <span key={model} className="rounded-md bg-chip px-2 py-1 font-mono text-xs">{model}</span>
          ))}
          {(provider.models ?? []).length === 0 ? <span className="text-xs text-text-muted">No model IDs listed; agents may still enter one manually.</span> : null}
        </div>
      </DetailSection>

      <DetailSection title={`Used by · ${usedBy.length}`}>
        {usedBy.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">No agents projected to this provider.</div>
        ) : (
          <div className="flex flex-wrap gap-2">
            {usedBy.map((agent) => (
              <Button key={agent} size="sm" variant="outline" onClick={() => navigate(`/agents/${agent}`)}>{agent}</Button>
            ))}
          </div>
        )}
      </DetailSection>

      <ProviderDialog open={editOpen} onOpenChange={setEditOpen} initial={provider} onSaved={() => { void providers.reload(); void health.reload(); }} />

      <Dialog open={replaceOpen} onOpenChange={setReplaceOpen}>
        <DialogContent className="max-w-[420px]">
          <DialogHeader><DialogTitle>Replace key value</DialogTitle></DialogHeader>
          <div className="grid gap-3">
            <p className="text-xs text-text-muted">Updates {provider.secret}. Existing destinations stay approved; the next call uses the new value.</p>
            <FormRow label="New key value"><PasswordInput value={newKey} onChange={(e) => setNewKey(e.target.value)} /></FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setReplaceOpen(false)}>Cancel</Button>
            <Button loading={busy} disabled={!newKey.trim()} onClick={() => void replaceKey()}>Save key</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={`Delete provider "${name}"?`}
        description={usedBy.length ? `Affected agents: ${usedBy.join(", ")}. Their projected configs will need host default or regeneration.` : "This provider will be removed from providers.toml."}
        confirmLabel="Delete provider"
        onConfirm={() => void removeProvider()}
      />
    </div>
  );
}
