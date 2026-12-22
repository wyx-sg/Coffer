import { useEffect, useMemo, useState } from "react";
import { Bot, Copy, Plug, RefreshCw, Sparkles, Terminal } from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  ConfirmDialog,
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
  PathLine,
  SettingRow,
  SkeletonCards,
  StatusPill,
  toneForStatus,
} from "@/components/AppUi";
import { AgentBrandIcon } from "@/components/BrandIcons";
import { copyText, errorText, formatRelative, navigate, useApi, useFilter } from "@/lib/hooks";
import { useResolvedTheme } from "@/theme";
import type {
  AgentHostStatus,
  AgentProviderBinding,
  McpServerConfig,
  ProviderEntry,
  RemoteSessionItem,
  SkillSummary,
  SkillUnmanagedEntry,
} from "@/types";

interface AgentsResponse {
  agents: AgentHostStatus[];
  warnings: string[];
}

function agentStatus(agent: AgentHostStatus): { label: string; tone: ReturnType<typeof toneForStatus> } {
  if (!agent.installed) return { label: tr("Not detected"), tone: "absent" };
  if (!agent.enabled) return { label: tr("Detected · Off"), tone: "off" };
  if (agent.drift_count > 0 || agent.global_instructions_status === "malformed" || agent.mcp_status === "stale") {
    return { label: tr("Needs attention"), tone: "warn" };
  }
  return { label: tr("Connected"), tone: "ok" };
}

function deliveryStatusLabel(status: string): string {
  const labels: Record<string, string> = {
    synced: "Synced",
    missing: "Missing",
    stale: "Stale",
    outdated: "Outdated",
    malformed: "Malformed",
    unsupported: "Unsupported",
  };
  return tr(labels[status] ?? status);
}

function bindingFor(data: unknown, agentId: string): AgentProviderBinding | null {
  if (!data || typeof data !== "object") return null;
  const record = data as Record<string, unknown>;
  const map = (record.agents && typeof record.agents === "object" ? record.agents : record) as Record<string, unknown>;
  const binding = map[agentId];
  if (binding && typeof binding === "object" && "provider" in binding) {
    return binding as AgentProviderBinding;
  }
  return null;
}

export function AgentsPage({ agentId }: { agentId?: string }) {
  if (agentId) return <AgentDetailPage agentId={agentId} />;
  return <AgentsListPage />;
}

function AgentsListPage() {
  const { toast } = useToast();
  const theme = useResolvedTheme();
  const state = useApi<AgentsResponse>("/v1/agents");
  const bindings = useApi<Record<string, unknown>>("/v1/providers/bindings");
  const [syncBusy, setSyncBusy] = useState(false);

  async function syncAll() {
    setSyncBusy(true);
    const res = await api("/v1/agents/sync", {
      method: "POST",
      body: JSON.stringify({ agent: null }),
    });
    setSyncBusy(false);
    if (res.ok) {
      toast.success(tr("All agents synced"));
      await state.reload();
      await bindings.reload();
    } else {
      toast.error(res.error?.message ?? tr("Sync failed"), { description: res.error?.next_action });
    }
  }

  return (
    <div>
      <PageHeader
        title={tr("Agents")}
        subtitle={tr("Local coding hosts connected through Coffer's skills, MCP gateway and instructions.")}
        actions={
          <Button size="sm" onClick={() => void syncAll()} loading={syncBusy}>
            <RefreshCw /> {tr("Sync all")}
          </Button>
        }
      />
      <ErrorCallout error={state.error} onRetry={() => void state.reload()} />
      {state.loading && !state.data ? <SkeletonCards count={4} /> : null}
      {state.data ? (
        <EntityGrid>
          {state.data.agents.map((agent) => {
            const status = agentStatus(agent);
            const binding = bindingFor(bindings.data, agent.id);
            const model = binding ? `${binding.provider} / ${binding.model}` : tr("Host default");
            return (
              <EntityCard
                key={agent.id}
                icon={<AgentBrandIcon agentId={agent.id} theme={theme} size={18} />}
                title={agent.display_name}
                subtitle={agent.root_dir}
                pill={<StatusPill tone={status.tone} label={status.label} />}
                rows={[
                  {
                    label: tr("Skills"),
                    value: agent.drift_count
                      ? tr("{count} linked · {drift} drift", { count: agent.synced_skills, drift: agent.drift_count })
                      : tr("{count} linked", { count: agent.synced_skills }),
                  },
                  { label: tr("MCP gateway"), value: deliveryStatusLabel(agent.mcp_status) },
                  { label: tr("Instructions"), value: deliveryStatusLabel(agent.global_instructions_status) },
                  { label: tr("Model"), value: model },
                ]}
                onClick={agent.installed ? () => navigate(`/agents/${agent.id}`) : undefined}
                disabled={!agent.installed}
              />
            );
          })}
        </EntityGrid>
      ) : null}
    </div>
  );
}

function AgentDetailPage({ agentId }: { agentId: string }) {
  const { toast } = useToast();
  const theme = useResolvedTheme();
  const agents = useApi<AgentsResponse>(`/v1/agents?agent=${encodeURIComponent(agentId)}`);
  const providers = useApi<{ providers: ProviderEntry[] }>("/v1/providers");
  const bindings = useApi<Record<string, unknown>>("/v1/providers/bindings");
  const skills = useApi<{ skills: SkillSummary[] }>("/v1/skills");
  const unmanaged = useApi<{ skills: SkillUnmanagedEntry[] }>(
    `/v1/skills/unmanaged?agent=${encodeURIComponent(agentId)}`,
  );
  const mcp = useApi<{ servers: McpServerConfig[] }>("/v1/mcp");
  const ownMcp = useApi<{
    candidates: { name: string; transport: string; summary: string; already_managed: boolean }[];
  }>(`/v1/agents/${encodeURIComponent(agentId)}/mcp/own`);
  const sessions = useApi<{ sessions: RemoteSessionItem[] }>("/v1/sessions?limit=200");
  const [busy, setBusy] = useState(false);
  const [provider, setProvider] = useState("");
  const [model, setModel] = useState("");
  const [confirmDisable, setConfirmDisable] = useState(false);
  const [adopting, setAdopting] = useState<string | null>(null);

  const agent = agents.data?.agents?.[0] ?? null;
  const binding = bindingFor(bindings.data, agentId);
  const selectedProvider = providers.data?.providers.find((p) => p.name === provider);

  useEffect(() => {
    if (binding) {
      setProvider(binding.provider);
      setModel(binding.model);
    }
  }, [binding?.provider, binding?.model]);

  const channelSessions = useMemo(
    () => (sessions.data?.sessions ?? []).filter((s) => s.agent === agentId && s.place),
    [sessions.data, agentId],
  );
  const ownSkills = unmanaged.data?.skills ?? [];
  const deliveredSkills = useFilter(skills.data?.skills ?? [], "", () => []);
  const connected = agent ? agentStatus(agent) : null;

  async function syncOne(dryRun = false) {
    setBusy(true);
    const res = await api("/v1/agents/sync", {
      method: "POST",
      body: JSON.stringify({ agent: agentId, dry_run: dryRun }),
    });
    setBusy(false);
    if (res.ok) {
      if (!dryRun) toast.success(tr("{name} synced", { name: agent?.display_name ?? agentId }));
      await agents.reload();
      await bindings.reload();
      await skills.reload();
    } else {
      toast.error(res.error?.message ?? tr("Sync failed"), { description: res.error?.next_action });
    }
  }

  async function toggleEnabled(enabled: boolean) {
    setBusy(true);
    const res = await api(`/v1/agents/${agentId}/toggle`, {
      method: "POST",
      body: JSON.stringify({ enabled }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(enabled ? tr("Agent enabled") : tr("Agent disabled and unsynced"));
      await agents.reload();
      await bindings.reload();
    } else {
      toast.error(res.error?.message ?? tr("Failed to update agent"), { description: res.error?.next_action });
    }
  }

  async function projectModel() {
    if (!provider) return;
    setBusy(true);
    const res = await api("/v1/providers/project", {
      method: "POST",
      body: JSON.stringify({ agent_id: agentId, provider, model: model || undefined }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Model projected"));
      await bindings.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("Projection failed"), { description: res.error?.next_action });
    }
  }

  async function useHostDefault() {
    setBusy(true);
    const res = await api("/v1/providers/deproject", {
      method: "POST",
      body: JSON.stringify({ agent_id: agentId }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Restored host default"));
      await bindings.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("Failed to reset projection"), { description: res.error?.next_action });
    }
  }

  async function adoptSkill(entry: SkillUnmanagedEntry) {
    setAdopting(entry.path);
    const res = await api("/v1/skills/adopt", {
      method: "POST",
      body: JSON.stringify({ agent: entry.agent, dir_name: entry.dir_name, location: entry.path }),
    });
    setAdopting(null);
    if (res.ok) {
      toast.success(tr("Adopted {name}", { name: entry.name ?? entry.dir_name }));
      await unmanaged.reload();
      await skills.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("Adopt failed"), { description: res.error?.next_action });
    }
  }

  async function adoptAgentMcp() {
    setBusy(true);
    const res = await api<{ adopted: string[] }>(`/v1/agents/${agentId}/mcp/adopt`, {
      method: "POST",
      body: "{}",
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Adopted {count} MCP server(s)", { count: res.data?.adopted?.length ?? 0 }));
      await mcp.reload();
      await ownMcp.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("MCP adopt failed"), { description: res.error?.next_action });
    }
  }

  if (agents.loading && !agent) {
    return <SkeletonCards count={2} />;
  }
  if (!agent) {
    return (
      <div>
        <DetailHeader title={tr("Agent not found")} onBack={() => navigate("/agents")} />
        <ErrorCallout error={agents.error ?? { error_code: "agent_not_found", message: tr("Agent not found") }} />
      </div>
    );
  }

  return (
    <div>
      <DetailHeader
        icon={<AgentBrandIcon agentId={agent.id} theme={theme} size={20} />}
        title={agent.display_name}
        subtitle={agent.root_dir}
        pill={connected ? <StatusPill tone={connected.tone} label={connected.label} /> : null}
        onBack={() => navigate("/agents")}
        actions={
          <Button size="sm" variant="outline" disabled={!agent.installed || busy} onClick={() => void syncOne()}>
            <RefreshCw /> {tr("Sync now")}
          </Button>
        }
      />

      <ErrorCallout error={agents.error ?? unmanaged.error ?? null} onRetry={() => void agents.reload()} />

      {!agent.installed ? (
        <EmptyState
          icon={<Bot className="size-5" />}
          title={tr("{name} isn't installed", { name: agent.display_name })}
          description={tr("Install the host and run it once; it will appear here automatically.")}
        />
      ) : (
        <>
          <DetailSection title={tr("Connection")}>
            <Panel className="p-4">
              <SettingRow
                title={tr("Enabled for Coffer")}
                hint={tr("Deliver skills, gateway entry, instructions and model projection")}
              >
                <Switch
                  checked={agent.enabled}
                  disabled={busy}
                  onCheckedChange={(checked) => {
                    if (!checked) setConfirmDisable(true);
                    else void toggleEnabled(true);
                  }}
                />
              </SettingRow>
              <div className="mt-3.5 border-t border-border-subtle pt-3.5">
                <InfoGrid
                  items={[
                    {
                      label: tr("Config folder"),
                      value: <PathLine value={agent.root_dir} />,
                      wide: true,
                    },
                    {
                      label: tr("Skills dir"),
                      value: (
                        <span
                          className="mono-wrap block truncate text-[11px] font-normal text-text-muted"
                          title={agent.skills_dir}
                        >
                          {agent.skills_dir}
                        </span>
                      ),
                    },
                    {
                      label: tr("MCP config"),
                      value: (
                        <span
                          className="mono-wrap block truncate text-[11px] font-normal text-text-muted"
                          title={agent.mcp_path ?? ""}
                        >
                          {agent.mcp_path ?? "—"}
                        </span>
                      ),
                    },
                    {
                      label: tr("Provider config"),
                      value: (
                        <span
                          className="mono-wrap block truncate text-[11px] font-normal text-text-muted"
                          title={agent.provider_file ?? ""}
                        >
                          {agent.provider_file ?? "—"}
                        </span>
                      ),
                    },
                  ]}
                />
              </div>
            </Panel>
          </DetailSection>

          <DetailSection title={tr("Model")}>
            <Panel className="p-4">
              <div className="flex flex-wrap items-end gap-3">
                <FormRow label={tr("Model provider")} className="min-w-[170px] flex-1">
                  <Select value={provider} onValueChange={setProvider}>
                    <SelectTrigger>
                      <SelectValue placeholder={tr("Host default")} />
                    </SelectTrigger>
                    <SelectContent>
                      {(providers.data?.providers ?? [])
                        .filter((item) => item.enabled !== false)
                        .map((item) => (
                          <SelectItem key={item.name} value={item.name}>
                            {item.name} · {item.kind}
                          </SelectItem>
                        ))}
                    </SelectContent>
                  </Select>
                </FormRow>
                <FormRow label={tr("Model")} className="min-w-[180px] flex-1">
                  <input
                    className="h-control-md w-full rounded-lg border border-border bg-surface-raised px-2.5 text-[13px] text-text shadow-card outline-none transition-[border-color,box-shadow] hover:border-border-strong focus-visible:border-accent focus-visible:ring-[3px] focus-visible:ring-accent/15"
                    value={model}
                    list={`models-${agentId}`}
                    onChange={(event) => setModel(event.target.value)}
                    placeholder="claude-sonnet-4-5"
                  />
                  <datalist id={`models-${agentId}`}>
                    {(selectedProvider?.models ?? []).map((item) => (
                      <option key={item} value={item} />
                    ))}
                  </datalist>
                </FormRow>
                <div className="flex items-center gap-2 pb-0.5">
                  <Button size="sm" variant="ghost" disabled={busy} onClick={() => void useHostDefault()}>
                    {tr("Use host default")}
                  </Button>
                  <Button
                    size="sm"
                    disabled={busy || !provider || agent.provider_status === "unsupported"}
                    onClick={() => void projectModel()}
                  >
                    {tr("Change model")}
                  </Button>
                </div>
              </div>
              {agent.provider_status === "unsupported" ? (
                <div className="mt-2.5 text-[11.5px] text-text-muted">
                  {tr("Coffer can't set the model for {name}. Configure it in {name}.", { name: agent.display_name })}
                </div>
              ) : binding ? (
                <div className="mt-2.5 flex items-center gap-1.5 text-[11.5px] text-success">
                  <span className="size-1.5 rounded-full bg-current" />
                  {tr("Projected: {provider} / {model}", { provider: binding.provider, model: binding.model })}
                </div>
              ) : null}
            </Panel>
          </DetailSection>

          <Tabs defaultValue="skills">
            <TabsList>
              <TabsTrigger value="skills">{tr("Skills")}</TabsTrigger>
              <TabsTrigger value="mcp">{tr("MCP servers")}</TabsTrigger>
              <TabsTrigger value="sessions">{tr("Sessions")}</TabsTrigger>
            </TabsList>

            <TabsContent value="skills">
              <DetailSection
                title={tr("Delivered skills · {count}", { count: deliveredSkills.length })}
                action={
                  <Button size="sm" variant="ghost" onClick={() => navigate("/skills")}>
                    {tr("Open Skills")}
                  </Button>
                }
              >
                <div className="grid gap-2 rounded-xl border border-border bg-surface-raised p-3 sm:grid-cols-2">
                  {deliveredSkills.slice(0, 8).map((skill) => (
                    <button
                      type="button"
                      key={skill.name}
                      onClick={() => navigate(`/skills/${encodeURIComponent(skill.name)}`)}
                      className="flex min-w-0 items-center gap-2 rounded-lg px-2 py-1.5 text-left hover:bg-surface-hover"
                    >
                      <Sparkles className="size-3.5 shrink-0 text-text-subtle" />
                      <span className="truncate text-xs font-medium">{skill.name}</span>
                      <StatusPill
                        tone={skill.valid ? "ok" : "error"}
                        label={skill.valid ? tr("Valid") : tr("Invalid")}
                        className="ml-auto"
                      />
                    </button>
                  ))}
                  {deliveredSkills.length === 0 ? (
                    <div className="col-span-full py-3 text-center text-xs text-text-muted">
                      {tr("No vault skills yet.")}
                    </div>
                  ) : null}
                </div>
              </DetailSection>
              <DetailSection title={tr("Agent-owned skills · {count}", { count: ownSkills.length })}>
                {ownSkills.length === 0 ? (
                  <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">
                    {tr("No unmanaged skills found in {name}'s folders.", { name: agent.display_name })}
                  </div>
                ) : (
                  <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
                    {ownSkills.map((entry) => (
                      <div
                        key={`${entry.agent}:${entry.path}`}
                        className="flex items-center gap-2 border-b border-border-subtle px-3 py-2 last:border-0"
                      >
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-xs font-label">{entry.name ?? entry.dir_name}</div>
                          <div className="mono-wrap truncate text-2xs text-text-muted">{entry.path}</div>
                        </div>
                        {entry.valid ? (
                          <Button
                            size="sm"
                            variant="outline"
                            loading={adopting === entry.path}
                            disabled={entry.foreign_link}
                            onClick={() => void adoptSkill(entry)}
                          >
                            {tr("Adopt")}
                          </Button>
                        ) : (
                          <StatusPill tone="error" label={entry.reason ?? tr("Invalid")} />
                        )}
                      </div>
                    ))}
                  </div>
                )}
              </DetailSection>
            </TabsContent>

            <TabsContent value="mcp">
              <DetailSection
                title={tr("Coffer MCP gateway")}
                action={
                  <div className="flex gap-2">
                    <Button size="sm" variant="outline" disabled={busy} onClick={() => void adoptAgentMcp()}>
                      <Plug /> {tr("Adopt agent MCP servers")}
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => navigate("/tools")}>
                      {tr("Open Tools")}
                    </Button>
                  </div>
                }
              >
                <div className="mb-3 flex items-center justify-between rounded-xl border border-border bg-surface-raised px-3 py-2.5 text-xs">
                  <span>
                    {tr("Gateway entry in {name}:", { name: agent.display_name })}{" "}
                    <span className="font-label">{deliveryStatusLabel(agent.mcp_status)}</span>
                  </span>
                  <span className="mono-wrap truncate text-text-muted">{agent.mcp_path ?? "—"}</span>
                </div>
                {(ownMcp.data?.candidates ?? []).length > 0 ? (
                  <div className="mb-3 overflow-hidden rounded-xl border border-border bg-surface-raised">
                    <div className="border-b border-border-subtle px-3 py-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
                      {tr("Agent-owned MCP servers · {count}", { count: ownMcp.data?.candidates.length ?? 0 })}
                    </div>
                    {(ownMcp.data?.candidates ?? []).map((candidate) => (
                      <div
                        key={candidate.name}
                        className="flex items-center gap-2 border-b border-border-subtle px-3 py-2 last:border-0"
                      >
                        <Plug className="size-3.5 shrink-0 text-text-subtle" />
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-xs font-label">
                            {candidate.name}{" "}
                            <span className="ml-1 text-2xs text-text-muted">· {candidate.transport}</span>
                          </div>
                          <div className="mono-wrap truncate text-2xs text-text-muted">{candidate.summary}</div>
                        </div>
                        {candidate.already_managed ? (
                          <StatusPill tone="ok" label={tr("Adopted")} />
                        ) : (
                          <Button
                            size="sm"
                            variant="outline"
                            disabled={busy}
                            onClick={async () => {
                              setBusy(true);
                              const res = await api(`/v1/agents/${agentId}/mcp/adopt`, {
                                method: "POST",
                                body: JSON.stringify({ names: [candidate.name] }),
                              });
                              setBusy(false);
                              if (res.ok) {
                                toast.success(tr("Adopted {name}", { name: candidate.name }));
                                await ownMcp.reload();
                                await mcp.reload();
                              } else toast.error(res.error?.message ?? tr("Adopt failed"));
                            }}
                          >
                            {tr("Adopt")}
                          </Button>
                        )}
                      </div>
                    ))}
                  </div>
                ) : null}
                <div className="grid gap-2 sm:grid-cols-2">
                  {(mcp.data?.servers ?? []).map((server) => (
                    <button
                      type="button"
                      key={server.name}
                      onClick={() => navigate(`/tools/mcp/${encodeURIComponent(server.name)}`)}
                      className="flex items-center gap-2 rounded-lg border border-border-subtle bg-surface-raised px-3 py-2 text-left hover:bg-surface-hover"
                    >
                      <Plug className="size-3.5 text-text-subtle" />
                      <span className="truncate text-xs font-medium">{server.name}</span>
                      <span className="ml-auto text-2xs text-text-muted">{server.transport}</span>
                    </button>
                  ))}
                  {(mcp.data?.servers ?? []).length === 0 ? (
                    <div className="col-span-full rounded-xl border border-dashed border-border py-4 text-center text-xs text-text-muted">
                      {tr("No MCP servers configured in Coffer.")}
                    </div>
                  ) : null}
                </div>
              </DetailSection>
            </TabsContent>

            <TabsContent value="sessions">
              <DetailSection
                title={tr("Channel conversations · {count}", { count: channelSessions.length })}
                action={
                  <Button size="sm" variant="ghost" onClick={() => navigate("/channels")}>
                    {tr("Open Channels")}
                  </Button>
                }
              >
                {channelSessions.length === 0 ? (
                  <EmptyState
                    icon={<Terminal className="size-5" />}
                    title={tr("No channel conversations yet")}
                    description={tr("Conversations started from Coffer channels for this agent appear here.")}
                  />
                ) : (
                  <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
                    {channelSessions.map((session) => {
                      const cmd =
                        session.agent === "claude"
                          ? `claude --resume ${session.native_session_id}`
                          : session.agent === "codex"
                            ? `codex resume ${session.native_session_id}`
                            : `gemini --resume ${session.native_session_id}`;
                      return (
                        <div
                          key={session.id}
                          className="flex items-center gap-2 border-b border-border-subtle px-3 py-2 last:border-0"
                        >
                          <div className="min-w-0 flex-1">
                            <div className="truncate text-xs font-label">
                              {session.title || session.native_session_id}
                            </div>
                            <div className="truncate text-2xs text-text-muted">
                              {session.place?.channel_name} · {session.place?.chat_kind} ·{" "}
                              {formatRelative(session.updated_at)}
                            </div>
                          </div>
                          <Button
                            size="sm"
                            variant="ghost"
                            title={tr("Copy resume command")}
                            onClick={() =>
                              void copyText(`cd ${session.cwd} && ${cmd}`).then((ok) =>
                                toast.success(ok ? tr("Resume command copied") : tr("Copy failed")),
                              )
                            }
                          >
                            <Copy /> {tr("Resume")}
                          </Button>
                        </div>
                      );
                    })}
                  </div>
                )}
              </DetailSection>
            </TabsContent>
          </Tabs>

          <ConfirmDialog
            open={confirmDisable}
            onOpenChange={setConfirmDisable}
            title={tr("Disable {name}?", { name: agent.display_name })}
            description={tr(
              "Coffer will remove its skill links, MCP entry, instructions block and model projection. Your own files stay untouched.",
            )}
            confirmLabel={tr("Disable agent")}
            onConfirm={() => toggleEnabled(false)}
          />
        </>
      )}
    </div>
  );
}

export const _agentErrorText = errorText;
