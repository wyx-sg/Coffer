import { useState } from "react";
import { Activity, Copy, KeyRound, MoreHorizontal, Plus, RefreshCw, RotateCw, Trash2 } from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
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
  DangerZone,
  DetailHeader,
  DetailSection,
  EmptyState,
  InfoGrid,
  Panel,
  SettingRow,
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
import type { AgentProviderBinding, ProviderEntry, ProviderHealth, StatusSnapshot, UsageSummary } from "@/types";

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
  return (record.agents && typeof record.agents === "object" ? record.agents : record) as Record<
    string,
    AgentProviderBinding
  >;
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
  const totalTokens =
    (usage.data?.input_tokens ?? 0) + (usage.data?.output_tokens ?? 0) + (usage.data?.cache_read_tokens ?? 0);

  async function rotateToken() {
    setBusy(true);
    const res = await api<{ warning?: string | null }>("/v1/proxy/token/rotate", { method: "POST", body: "{}" });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Proxy tokens rotated"));
      if (res.data?.warning) toast.info(tr("Some bound agents need reprojection"), { description: res.data.warning });
      await status.reload();
    } else toast.error(res.error?.message ?? tr("Rotate failed"), { description: res.error?.next_action });
  }

  return (
    <div>
      <PageHeader
        title={tr("Providers")}
        subtitle={tr("Model provider routing through the local Coffer proxy.")}
        actions={
          <Button
            size="sm"
            onClick={() => {
              setEditing(null);
              setEditOpen(true);
            }}
          >
            <Plus /> {tr("Add provider")}
          </Button>
        }
        toolbar={<SearchField value={q} onChange={setQ} placeholder={tr("Search providers…")} />}
      />

      <Panel className="mb-4 p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="flex min-w-0 items-center gap-2.5">
            <span className="icon-tile size-8">
              <Activity className="size-4 text-accent" />
            </span>
            <div className="min-w-0">
              <div className="flex items-center gap-2 text-[12.5px] font-label text-text">
                {tr("Proxy")}
                <span className="font-mono text-[11.5px] font-normal text-text-muted">{proxyAddr}</span>
                <StatusPill tone={toneForStatus(proxy?.status ?? "running")} label={tr(proxy?.status ?? "running")} />
              </div>
              <div className="mt-0.5 text-[11px] text-text-subtle">{tr("Today")}</div>
            </div>
          </div>
          <div className="flex items-center gap-2">
            <div className="flex items-center gap-4 rounded-lg border border-border-subtle bg-surface-sunken/60 px-3 py-2">
              <div>
                <div className="font-mono text-[12px] font-label text-text">
                  {tr("{count} req", { count: formatNumber(usage.data?.requests) })}
                </div>
                <div className="text-[10px] text-text-subtle">{tr("Requests")}</div>
              </div>
              <div className="h-6 w-px bg-border-subtle" />
              <div>
                <div className="font-mono text-[12px] font-label text-text">
                  {tr("{count} tok", { count: formatNumber(totalTokens) })}
                </div>
                <div className="text-[10px] text-text-subtle">{tr("Tokens")}</div>
              </div>
              <div className="h-6 w-px bg-border-subtle" />
              <div>
                <div className="font-mono text-[12px] font-label text-success">
                  {tr("{percent}% cache", { percent: Math.round(usage.data?.cache_hit_ratio_pct ?? 0) })}
                </div>
                <div className="text-[10px] text-text-subtle">{tr("Cache")}</div>
              </div>
              <div className="h-6 w-px bg-border-subtle" />
              <div>
                <div className="font-mono text-[12px] font-label text-text">
                  {tr("{ms} ms avg", { ms: Math.round(usage.data?.avg_latency_ms ?? 0) })}
                </div>
                <div className="text-[10px] text-text-subtle">{tr("Latency")}</div>
              </div>
            </div>
            <Popover>
              <PopoverTrigger asChild>
                <Button size="icon-sm" variant="ghost" aria-label={tr("Proxy actions")}>
                  <MoreHorizontal />
                </Button>
              </PopoverTrigger>
              <PopoverContent align="end" className="w-[230px] p-1.5">
                <button
                  type="button"
                  className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors hover:bg-surface-hover"
                  onClick={() =>
                    void copyText(`http://${proxyAddr}`).then((ok) =>
                      toast.success(ok ? tr("Proxy URL copied") : tr("Copy failed")),
                    )
                  }
                >
                  <Copy className="size-3.5" /> {tr("Copy proxy URL")}
                </button>
                <button
                  type="button"
                  className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors hover:bg-surface-hover"
                  onClick={() => setRotateOpen(true)}
                >
                  <RotateCw className="size-3.5" /> {tr("Rotate proxy token…")}
                </button>
                <button
                  type="button"
                  className="flex w-full items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs transition-colors hover:bg-surface-hover"
                  onClick={() =>
                    void copyText("coffer usage --json").then((ok) =>
                      toast.success(ok ? tr("Command copied") : tr("Copy failed")),
                    )
                  }
                >
                  <Copy className="size-3.5" /> {tr("Copy usage command")}
                </button>
              </PopoverContent>
            </Popover>
          </div>
        </div>
      </Panel>
      {proxy?.status === "degraded" ? (
        <ErrorCallout
          error={{
            error_code: "proxy_degraded",
            message: proxy.degraded_reason ?? tr("Managed proxy is degraded"),
            next_action: tr("Check Settings › Service and daemon logs"),
          }}
        />
      ) : null}
      <ErrorCallout error={providers.error ?? health.error} onRetry={() => void providers.reload()} />
      {providers.loading && !providers.data ? <SkeletonCards count={4} /> : null}
      {providers.data ? (
        <EntityGrid>
          {list.map((provider) => {
            const healthItem = healthByProvider[provider.name];
            const enabled = provider.enabled !== false;
            const state = !enabled ? "Paused" : (healthItem?.status ?? "Not checked");
            const usedBy = usedByAgents(bindingMap, provider.name);
            const keyRejected = healthItem?.status === "key_rejected";
            return (
              <EntityCard
                key={provider.name}
                icon={<ProviderBrandIcon kind={provider.kind} theme={theme} size={18} />}
                title={provider.name}
                subtitle={provider.base_url}
                pill={
                  <span className="flex shrink-0 items-center gap-2">
                    <StatusPill
                      tone={!enabled ? "off" : toneForStatus(state)}
                      label={tr(state.replace(/_/g, " "))}
                      title={healthItem?.message}
                    />
                    <Switch
                      checked={enabled}
                      aria-label={tr("Enable {name}", { name: provider.name })}
                      onCheckedChange={async () => {
                        const res = await api(`/v1/providers/${encodeURIComponent(provider.name)}/toggle`, {
                          method: "POST",
                          body: "{}",
                        });
                        if (res.ok) await providers.reload();
                        else toast.error(res.error?.message ?? tr("Toggle failed"));
                      }}
                    />
                  </span>
                }
                rows={[
                  { label: tr("Kind"), value: provider.kind },
                  { label: tr("Models"), value: String(provider.models?.length ?? 0) },
                  {
                    label: tr("Used by"),
                    value: usedBy.length
                      ? tr(usedBy.length > 1 ? "{count} agents" : "{count} agent", { count: usedBy.length })
                      : tr("None"),
                  },
                ]}
                onClick={() => navigate(`/providers/${encodeURIComponent(provider.name)}`)}
              />
            );
          })}
          {list.length === 0 && q ? (
            <EmptyState
              className="entity-grid-span"
              title={tr('No providers match "{q}"', { q })}
              action={
                <Button size="sm" onClick={() => setQ("")}>
                  {tr("Clear search")}
                </Button>
              }
            />
          ) : null}
          {list.length === 0 && !q ? (
            <EmptyState
              className="entity-grid-span"
              icon={<KeyRound className="size-5" />}
              title={tr("No model providers yet")}
              description={tr(
                "Add an Anthropic, OpenAI or Gemini-compatible endpoint to route agents through the local proxy.",
              )}
              action={
                <Button
                  size="sm"
                  onClick={() => {
                    setEditing(null);
                    setEditOpen(true);
                  }}
                >
                  <Plus /> {tr("Add provider")}
                </Button>
              }
            />
          ) : null}
        </EntityGrid>
      ) : null}

      <ProviderDialog
        open={editOpen}
        onOpenChange={setEditOpen}
        initial={editing}
        onSaved={() => {
          void providers.reload();
          void health.reload();
          void bindings.reload();
        }}
      />
      <ConfirmDialog
        open={rotateOpen}
        onOpenChange={setRotateOpen}
        title={tr("Rotate proxy token?")}
        description={tr(
          "Every stored agent proxy token is replaced and bound agents are re-projected. Running agent sessions may need restart.",
        )}
        confirmLabel={tr("Rotate token")}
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
      models: models
        .split(",")
        .map((v) => v.trim())
        .filter(Boolean),
      secret_value: secretValue.trim() || undefined,
    };
    if (!payload.name || !payload.base_url || !secret.trim()) {
      toast.error(tr("Name, base URL and secret name are required"));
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
      toast.success(tr("Provider saved"), {
        description: tr("If this uses a new secret destination, approve it in the menu bar."),
      });
      setConfirmBaseUrl(false);
      onOpenChange(false);
      onSaved();
    } else toast.error(res.error?.message ?? tr("Save failed"), { description: res.error?.next_action });
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[540px]">
        <DialogHeader>
          <DialogTitle>{initial ? tr("Edit {name}", { name: initial.name }) : tr("Add provider")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <div className="grid grid-cols-2 gap-3">
            <FormRow label={tr("Name")}>
              <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="anthropic" />
            </FormRow>
            <FormRow label={tr("Kind")}>
              <Select value={kind} onValueChange={(value) => setKind(value as ProviderEntry["kind"])}>
                <SelectTrigger>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="anthropic">Anthropic</SelectItem>
                  <SelectItem value="openai">OpenAI</SelectItem>
                  <SelectItem value="gemini">Gemini</SelectItem>
                </SelectContent>
              </Select>
            </FormRow>
          </div>
          <FormRow label={tr("Base URL")}>
            <Input
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder="https://api.anthropic.com"
            />
          </FormRow>
          <div className="grid grid-cols-2 gap-3">
            <FormRow label={tr("Key secret name")}>
              <Input
                value={secret}
                onChange={(e) => setSecret(e.target.value)}
                placeholder="ANTHROPIC_KEY"
                className="font-mono"
              />
            </FormRow>
            <FormRow label={initial ? tr("New key value (optional)") : tr("Key value")}>
              <PasswordInput
                value={secretValue}
                onChange={(e) => setSecretValue(e.target.value)}
                placeholder={initial ? tr("Leave blank to keep") : "sk-…"}
              />
            </FormRow>
          </div>
          <FormRow label={tr("Models")} hint={tr("Comma separated model IDs (optional)")}>
            <Input
              value={models}
              onChange={(e) => setModels(e.target.value)}
              placeholder="claude-sonnet-4-5, claude-haiku-4-5"
            />
          </FormRow>
          {confirmBaseUrl ? (
            <div className="rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">
              {tr("Your key secret:{secret} will be sent to", { secret })} <b>{baseUrl}</b>{" "}
              {tr("instead of {previous}. Saving requires a new destination approval in the menu bar.", {
                previous: initial?.base_url ?? "",
              })}
            </div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={() => void save()}>
            {confirmBaseUrl ? tr("Save with new endpoint") : tr("Save provider")}
          </Button>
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
    const res = await api<ProviderHealth>(`/v1/providers/${encodeURIComponent(name)}/health`, {
      method: "POST",
      body: "{}",
    });
    setBusy(false);
    if (res.ok && res.data) {
      toast.success(tr("Health: {status}", { status: tr(res.data.status.replace(/_/g, " ")) }), {
        description: res.data.message,
      });
      await health.reload();
    } else toast.error(res.error?.message ?? tr("Health probe failed"), { description: res.error?.next_action });
  }

  async function replaceKey() {
    if (!provider || !newKey.trim()) return;
    const secretName = provider.secret.replace(/^secret:\/\//, "");
    setBusy(true);
    const res = await api("/v1/secrets", {
      method: "POST",
      body: JSON.stringify({ name: secretName, value: newKey.trim() }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Key replaced"));
      setReplaceOpen(false);
      setNewKey("");
      await testHealth();
    } else toast.error(res.error?.message ?? tr("Replace failed"), { description: res.error?.next_action });
  }

  async function toggle(enabled: boolean) {
    const res = await api(`/v1/providers/${encodeURIComponent(name)}/toggle`, { method: "POST", body: "{}" });
    if (res.ok) await providers.reload();
    else toast.error(res.error?.message ?? tr("Toggle failed"));
  }

  async function removeProvider() {
    const res = await api(`/v1/providers/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success(tr("Provider deleted"));
      navigate("/providers");
    } else toast.error(res.error?.message ?? tr("Delete failed"), { description: res.error?.next_action });
  }

  if (providers.loading && !provider) return <SkeletonCards count={2} />;
  if (!provider) {
    return (
      <div>
        <DetailHeader title={tr("Provider not found")} onBack={() => navigate("/providers")} />
        <ErrorCallout
          error={
            providers.error ?? { error_code: "provider_not_found", message: tr("Provider not found: {name}", { name }) }
          }
        />
      </div>
    );
  }
  const enabled = provider.enabled !== false;
  const state = !enabled ? "Paused" : (healthItem?.status ?? "Not checked");

  return (
    <div>
      <DetailHeader
        icon={<ProviderBrandIcon kind={provider.kind} theme={theme} size={20} />}
        title={provider.name}
        subtitle={provider.base_url}
        pill={<StatusPill tone={!enabled ? "off" : toneForStatus(state)} label={tr(state.replace(/_/g, " "))} />}
        onBack={() => navigate("/providers")}
        actions={
          <>
            <Button size="sm" variant="outline" onClick={() => setReplaceOpen(true)}>
              {tr("Replace key")}
            </Button>
            <Button size="sm" variant="outline" loading={busy} onClick={() => void testHealth()}>
              <RefreshCw /> {tr("Test")}
            </Button>
            <Button size="sm" onClick={() => setEditOpen(true)}>
              {tr("Edit")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={providers.error ?? health.error} onRetry={() => void health.reload()} />

      <DetailSection title={tr("Endpoint")}>
        <Panel className="p-4">
          <InfoGrid
            items={[
              { label: tr("Base URL"), value: <PathLine value={provider.base_url} />, wide: true },
              { label: tr("Kind"), value: provider.kind },
              {
                label: tr("Secret"),
                value: (
                  <button
                    className="font-mono text-[11.5px] text-accent-text hover:underline"
                    onClick={() =>
                      navigate(`/secrets/${encodeURIComponent(provider.secret.replace(/^secret:\/\//, ""))}`)
                    }
                  >
                    {provider.secret}
                  </button>
                ),
              },
            ]}
          />
          <div className="mt-3.5 border-t border-border-subtle pt-3.5">
            <SettingRow title={tr("Enabled")} hint={tr("Route requests through this provider.")}>
              <Switch checked={enabled} onCheckedChange={(checked) => void toggle(checked)} />
            </SettingRow>
          </div>
        </Panel>
      </DetailSection>

      {healthItem ? (
        <DetailSection title={tr("Health")}>
          <Panel className="p-4">
            <InfoGrid
              items={[
                { label: tr("Status"), value: tr(healthItem.status.replace(/_/g, " ")) },
                { label: tr("Latency"), value: healthItem.latency_ms ? `${healthItem.latency_ms} ms` : "—" },
                { label: tr("Message"), value: healthItem.message || "—", wide: true },
              ]}
            />
          </Panel>
        </DetailSection>
      ) : null}

      <DetailSection title={tr("Models · {count}", { count: provider.models?.length ?? 0 })}>
        <Panel className="p-3">
          <div className="flex flex-wrap gap-1.5">
            {(provider.models ?? []).map((model) => (
              <span key={model} className="rounded-md bg-chip px-2 py-1 font-mono text-[11px] text-text-muted">
                {model}
              </span>
            ))}
            {(provider.models ?? []).length === 0 ? (
              <span className="text-xs text-text-muted">
                {tr("No model IDs listed; agents may still enter one manually.")}
              </span>
            ) : null}
          </div>
        </Panel>
      </DetailSection>

      <DetailSection title={tr("Used by · {count}", { count: usedBy.length })}>
        {usedBy.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">
            {tr("No agents projected to this provider.")}
          </div>
        ) : (
          <div className="flex flex-wrap gap-2">
            {usedBy.map((agent) => (
              <Button key={agent} size="sm" variant="outline" onClick={() => navigate(`/agents/${agent}`)}>
                {agent}
              </Button>
            ))}
          </div>
        )}
      </DetailSection>

      <DangerZone
        title={tr("Danger zone")}
        description={
          usedBy.length
            ? tr("Affected agents: {agents}. Their projected configs will need host default or regeneration.", {
                agents: usedBy.join(", "),
              })
            : tr("This provider will be removed from providers.toml.")
        }
        action={
          <Button size="sm" variant="danger" onClick={() => setDeleteOpen(true)}>
            <Trash2 /> {tr("Delete")}
          </Button>
        }
      />

      <ProviderDialog
        open={editOpen}
        onOpenChange={setEditOpen}
        initial={provider}
        onSaved={() => {
          void providers.reload();
          void health.reload();
        }}
      />

      <Dialog open={replaceOpen} onOpenChange={setReplaceOpen}>
        <DialogContent className="max-w-[420px]">
          <DialogHeader>
            <DialogTitle>{tr("Replace key value")}</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3">
            <p className="text-xs text-text-muted">
              {tr("Updates {secret}. Existing destinations stay approved; the next call uses the new value.", {
                secret: provider.secret,
              })}
            </p>
            <FormRow label={tr("New key value")}>
              <PasswordInput value={newKey} onChange={(e) => setNewKey(e.target.value)} />
            </FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setReplaceOpen(false)}>
              {tr("Cancel")}
            </Button>
            <Button loading={busy} disabled={!newKey.trim()} onClick={() => void replaceKey()}>
              {tr("Save key")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={tr('Delete provider "{name}"?', { name })}
        description={
          usedBy.length
            ? tr("Affected agents: {agents}. Their projected configs will need host default or regeneration.", {
                agents: usedBy.join(", "),
              })
            : tr("This provider will be removed from providers.toml.")
        }
        confirmLabel={tr("Delete provider")}
        onConfirm={() => void removeProvider()}
      />
    </div>
  );
}
