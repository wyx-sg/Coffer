import { useEffect, useMemo, useState } from "react";
import { BookOpen, Bot, Boxes, Copy, FileCode2, Play, Plus, Plug, RefreshCw, Trash2, Wrench } from "lucide-react";
import { TestToolDialog } from "@/pages/tools/TestToolDialog";
import { tr } from "@/i18n";
import { api } from "@/api";
import { errorMessage } from "@/lib/api/errors";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { Segmented } from "@/components/ui/segmented";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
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
  PageHeader,
  Panel,
  PathLine,
  RiskPill,
  SearchField,
  SectionHeader,
  SettingRow,
  SkeletonCards,
  StatusPill,
  toneForStatus,
} from "@/components/AppUi";
import { copyText, formatRelative, navigate, useApi, useQueryState } from "@/lib/hooks";
import type { McpPrompt, McpResource, McpServerConfig, RiskLevel, ToolPolicy, ToolSummary } from "@/types";

const AGENT_IDS = ["claude", "codex", "antigravity", "opencode"] as const;

function riskLabel(risk: string): string {
  return tr(risk);
}

function parseKeyValues(text: string): Record<string, string> {
  const out: Record<string, string> = {};
  for (const line of text.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    const index = trimmed.indexOf("=");
    if (index <= 0) continue;
    out[trimmed.slice(0, index).trim()] = trimmed.slice(index + 1).trim();
  }
  return out;
}

function keyValuesText(map: Record<string, string>): string {
  return Object.entries(map)
    .map(([key, value]) => `${key}=${value}`)
    .join("\n");
}

export function ToolsPage({
  mcpName,
  httpGroup,
}: {
  mcpName?: string;
  httpGroup?: string;
}) {
  if (mcpName) return <McpDetailPage name={mcpName} />;
  if (httpGroup) return <HttpGroupDetailPage group={httpGroup} />;
  return <ToolsListPage />;
}

function ToolsListPage() {
  const { toast } = useToast();
  const [q, setQ] = useQueryState("q");
  const servers = useApi<{ servers: McpServerConfig[] }>("/v1/mcp");
  const tools = useApi<{ tools: ToolSummary[] }>("/v1/tools");
  const policy = useApi<ToolPolicy>("/v1/tools/policy");
  const [addOpen, setAddOpenRaw] = useState(false);
  const setAddOpen = setAddOpenRaw;
  const [newGroupOpen, setNewGroupOpen] = useState(false);
  const [newGroupName, setNewGroupName] = useState("");
  const [newGroupTemplate, setNewGroupTemplate] = useState<"blank" | "bearer" | "header">("blank");
  const [busy, setBusy] = useState(false);

  const toolList = tools.data?.tools ?? [];
  const mcpServers = servers.data?.servers ?? [];
  const httpGroups = useMemo(() => {
    const groups = new Map<string, ToolSummary[]>();
    for (const tool of toolList) {
      const list = groups.get(tool.group) ?? [];
      list.push(tool);
      groups.set(tool.group, list);
    }
    for (const server of mcpServers) groups.delete(server.name);
    return groups;
  }, [toolList, mcpServers]);

  const matches = (term: string, values: string[]) => {
    const terms = term.trim().toLowerCase().split(/\s+/).filter(Boolean);
    if (terms.length === 0) return true;
    const haystack = values.join(" ").toLowerCase();
    return terms.every((word) => haystack.includes(word));
  };

  const visibleMcp = mcpServers.filter((server) => {
    const related = toolList.filter((t) => t.group === server.name);
    return matches(q, [
      server.name,
      server.transport,
      server.transport === "stdio" ? server.command : server.url,
      ...(server.transport === "stdio" ? server.args : []),
      ...related.flatMap((t) => [t.name, t.description]),
    ]);
  });
  const visibleHttp = [...httpGroups.entries()].filter(([group, list]) =>
    matches(q, [group, ...list.flatMap((t) => [t.name, t.description, t.risk])]),
  );

  async function switchEnv(group: string, env: string) {
    const res = await api(`/v1/tools/${encodeURIComponent(group)}/env`, {
      method: "POST",
      body: JSON.stringify({ env }),
    });
    if (res.ok) {
      toast.success(tr("Switched {group} to {env}", { group, env }));
      await tools.reload();
    } else {
      toast.error(res.error?.message ?? tr("Switch failed"), { description: res.error?.next_action });
    }
  }

  async function createGroup() {
    const name = newGroupName
      .trim()
      .toLowerCase()
      .replace(/[^a-z0-9_-]/g, "");
    if (!name) return;
    const skeleton =
      newGroupTemplate === "blank"
        ? `[group]\nname = "${name}"\ndefault_env = "test"\n\n[env.test]\nbase_url = "https://api.example.com"\n\n[[tool]]\nname = "ping"\nmethod = "GET"\npath = "/"\ndescription = "Check connectivity"\nrisk = "read"\n`
        : newGroupTemplate === "bearer"
          ? `[group]\nname = "${name}"\ndefault_env = "test"\n\n[env.test]\nbase_url = "https://api.example.com"\nauth = { type = "bearer", secret = "secret://${name.toUpperCase()}_TOKEN" }\n\n[[tool]]\nname = "get_item"\nmethod = "GET"\npath = "/items/{id}"\ndescription = "Fetch one item"\nrisk = "read"\n`
          : `[group]\nname = "${name}"\ndefault_env = "test"\n\n[env.test]\nbase_url = "https://api.example.com"\n\n[env.test.secret_headers]\nX-API-Key = "secret://${name.toUpperCase()}_KEY"\n\n[[tool]]\nname = "get_item"\nmethod = "GET"\npath = "/items/{id}"\ndescription = "Fetch one item"\nrisk = "read"\n`;
    setBusy(true);
    const res = await api("/v1/tools/group", {
      method: "POST",
      body: JSON.stringify({ filename: name, toml_content: skeleton }),
    });
    setBusy(false);
    if (res.ok) {
      setNewGroupOpen(false);
      setNewGroupName("");
      toast.success(tr("Created HTTP tool group {name}", { name }));
      await tools.reload();
      navigate(`/tools/http/${encodeURIComponent(name)}`);
    } else {
      toast.error(res.error?.message ?? tr("Create failed"), { description: res.error?.next_action });
    }
  }

  return (
    <div>
      <PageHeader
        title={tr("Tools")}
        subtitle={tr("Upstream MCP servers and declarative HTTP tool groups exposed through one gateway.")}
        actions={
          <Button size="sm" onClick={() => setAddOpen(true)}>
            <Plus /> {tr("Add MCP server")}
          </Button>
        }
        toolbar={
          <>
            <SearchField value={q} onChange={setQ} placeholder={tr("Search tools…")} />
            <Button size="sm" variant="outline" onClick={() => setNewGroupOpen(true)}>
              <FileCode2 /> {tr("New HTTP group")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={servers.error ?? tools.error ?? policy.error} onRetry={() => void tools.reload()} />
      {servers.loading && !servers.data ? <SkeletonCards count={4} /> : null}

      <SectionHeader title={tr("MCP servers")} count={visibleMcp.length} />
      <EntityGrid>
        {visibleMcp.map((server) => {
          const related = toolList.filter((t) => t.group === server.name);
          const enabled = server.enabled !== false;
          const risks = related.reduce<Record<string, number>>((acc, tool) => {
            acc[tool.risk] = (acc[tool.risk] ?? 0) + 1;
            return acc;
          }, {});
          const refs =
            server.transport === "stdio"
              ? Object.values(server.env).filter((v) => v.startsWith("secret://"))
              : Object.values(server.headers).flatMap((v) => v.match(/secret:\/\/[A-Za-z0-9_.-]+/g) ?? []);
          return (
            <EntityCard
              key={server.name}
              icon={<Plug className="size-4" />}
              title={server.name}
              subtitle={
                server.transport === "stdio"
                  ? `stdio · ${server.command} ${server.args.join(" ")}`
                  : `http · ${server.url}`
              }
              pill={<StatusPill tone={enabled ? "ok" : "off"} label={enabled ? tr("Ready") : tr("Disabled")} />}
              rows={[
                {
                  label: tr("Tools"),
                  value: Object.keys(risks).length
                    ? tr("{count} · {risks}", {
                        count: related.length,
                        risks: Object.entries(risks)
                          .map(([k, v]) => `${v} ${riskLabel(k)}`)
                          .join(", "),
                      })
                    : String(related.length),
                },
                {
                  label: tr("Secrets"),
                  value: refs.length ? tr("{count} referenced", { count: refs.length }) : tr("None"),
                },
              ]}
              onClick={() => navigate(`/tools/mcp/${encodeURIComponent(server.name)}`)}
            />
          );
        })}
        {visibleMcp.length === 0 && !servers.loading ? (
          <EmptyState
            className="entity-grid-span"
            icon={<Plug className="size-5" />}
            title={tr("Connect an MCP server")}
            description={tr(
              "Add a stdio command or Streamable HTTP endpoint; tools, prompts and resources are discovered automatically.",
            )}
            action={
              <Button size="sm" onClick={() => setAddOpen(true)}>
                <Plus /> {tr("Add MCP server")}
              </Button>
            }
          />
        ) : null}
      </EntityGrid>

      <SectionHeader title={tr("HTTP tool groups")} count={visibleHttp.length} />
      <EntityGrid>
        {visibleHttp.map(([group, list]) => {
          const first = list[0];
          const live = first.active_env.toLowerCase() === "live" || first.active_env.toLowerCase() === "prod";
          return (
            <EntityCard
              key={group}
              icon={<Wrench className="size-4" />}
              title={group}
              subtitle={`vault/http-tools/${group}.toml`}
              pill={
                <span className="flex items-center gap-1">
                  {live ? <StatusPill tone="pending" label={tr("LIVE")} /> : null}
                  <StatusPill tone="ok" label={tr("Ready")} />
                </span>
              }
              rows={[
                {
                  label: tr("Tools"),
                  value: tr("{count} · {destructive} destructive", {
                    count: list.length,
                    destructive: list.filter((t) => t.risk === "destructive").length,
                  }),
                },
                { label: tr("Active env"), value: first.active_env },
                { label: tr("Environments"), value: first.available_envs.join(" / ") },
                { label: tr("Risk"), value: [...new Set(list.map((t) => t.risk))].map(riskLabel).join(", ") },
              ]}
              onClick={() => navigate(`/tools/http/${encodeURIComponent(group)}`)}
            />
          );
        })}
        {visibleHttp.length === 0 && !tools.loading ? (
          <EmptyState
            className="entity-grid-span"
            icon={<FileCode2 className="size-5" />}
            title={tr("Define HTTP tools in TOML")}
            description={tr("Create a group from a small template, then refine its tool definitions in your editor.")}
            action={
              <Button size="sm" onClick={() => setNewGroupOpen(true)}>
                <Plus /> {tr("New HTTP tool group")}
              </Button>
            }
          />
        ) : null}
      </EntityGrid>

      <SectionHeader title={tr("Built-in")} count={1} />
      <Panel className="flex flex-wrap items-center justify-between gap-3 px-4 py-3 text-xs">
        <div className="flex min-w-0 items-center gap-2.5">
          <span className="icon-tile size-7">
            <Boxes className="size-3.5 text-text-muted" />
          </span>
          <div className="min-w-0">
            <div className="flex items-center gap-2 font-label text-text">
              axrel <StatusPill tone="ok" label={tr("Ready")} />
            </div>
            <div className="truncate font-mono text-[11px] text-text-muted">
              axrel__search_tools · axrel__call_tool · axrel__kb_search
            </div>
          </div>
        </div>
        <div className="text-[11px] text-text-muted">
          {tr("Built-in gateway helpers")} · {tr("Every enabled agent")}
        </div>
      </Panel>

      <McpServerDialog open={addOpen} onOpenChange={setAddOpen} onSaved={() => void servers.reload()} />

      <ConfirmDialog
        open={newGroupOpen}
        onOpenChange={setNewGroupOpen}
        title={tr("New HTTP tool group")}
        description={tr("Creates a declarative TOML file under vault/http-tools/.")}
        confirmLabel={tr("Create group")}
        destructive={false}
        onConfirm={() => void createGroup()}
      >
        <div className="grid gap-3">
          <FormRow label={tr("Group name (slug)")}>
            <Input value={newGroupName} onChange={(e) => setNewGroupName(e.target.value)} placeholder="jira" />
          </FormRow>
          <FormRow label={tr("Template")}>
            <Select
              value={newGroupTemplate}
              onValueChange={(value) => setNewGroupTemplate(value as typeof newGroupTemplate)}
            >
              <SelectTrigger>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="blank">{tr("Blank")}</SelectItem>
                <SelectItem value="bearer">{tr("REST + Bearer secret")}</SelectItem>
                <SelectItem value="header">{tr("REST + API-key header")}</SelectItem>
              </SelectContent>
            </Select>
          </FormRow>
        </div>
      </ConfirmDialog>
    </div>
  );
}

function McpDetailPage({ name }: { name: string }) {
  const { toast } = useToast();
  const servers = useApi<{ servers: McpServerConfig[] }>("/v1/mcp");
  const tools = useApi<{ tools: ToolSummary[] }>("/v1/tools");
  const policy = useApi<ToolPolicy>("/v1/tools/policy");
  const prompts = useApi<{ prompts: McpPrompt[] }>(`/v1/mcp/${encodeURIComponent(name)}/prompts`);
  const resources = useApi<{ resources: McpResource[]; resource_templates: McpResource[] }>(
    `/v1/mcp/${encodeURIComponent(name)}/resources`,
  );
  const logs = useApi<{ entries: { tool: string; outcome: string; created_at?: number; latency_ms?: number }[] }>(
    `/v1/logs/mcp?limit=30&server=${encodeURIComponent(name)}`,
  );
  const [editOpen, setEditOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [resultOpen, setResultOpen] = useState<string | null>(null);

  const server = servers.data?.servers.find((item) => item.name === name);
  const related = (tools.data?.tools ?? []).filter((tool) => tool.group === name);

  async function refresh() {
    setBusy(true);
    const res = await api(`/v1/mcp/${encodeURIComponent(name)}/refresh`, { method: "POST", body: "{}" });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("MCP tools refreshed"));
      await tools.reload();
      await prompts.reload();
      await resources.reload();
    } else {
      toast.error(res.error?.message ?? tr("Refresh failed"), { description: res.error?.next_action });
    }
  }

  async function toggleServer(enabled: boolean) {
    const res = await api(`/v1/mcp/${encodeURIComponent(name)}/toggle`, { method: "POST", body: "{}" });
    if (res.ok) {
      await servers.reload();
      await tools.reload();
      toast.success(enabled ? tr("MCP server enabled") : tr("MCP server disabled"));
    } else {
      toast.error(res.error?.message ?? tr("Toggle failed"));
    }
  }

  async function readPrompt(prompt: McpPrompt) {
    const res = await api(`/v1/mcp/${encodeURIComponent(name)}/prompts/get`, {
      method: "POST",
      body: JSON.stringify({ name: prompt.name, arguments: {} }),
    });
    if (res.ok) setResultOpen(JSON.stringify(res.data, null, 2));
    else toast.error(res.error?.message ?? tr("Prompt failed"));
  }

  async function readResource(resource: McpResource) {
    const res = await api(`/v1/mcp/${encodeURIComponent(name)}/resources/read`, {
      method: "POST",
      body: JSON.stringify({ uri: resource.uri }),
    });
    if (res.ok) setResultOpen(JSON.stringify(res.data, null, 2));
    else toast.error(res.error?.message ?? tr("Resource read failed"));
  }

  async function removeServer() {
    const res = await api(`/v1/mcp/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success(tr("MCP server removed"));
      navigate("/tools");
    } else {
      toast.error(res.error?.message ?? tr("Delete failed"));
    }
  }

  if (servers.loading && !server) return <SkeletonCards count={2} />;
  if (!server) {
    return (
      <div>
        <DetailHeader title={tr("MCP server not found")} onBack={() => navigate("/tools")} />
        <ErrorCallout
          error={
            servers.error ?? { error_code: "mcp_not_found", message: tr("MCP server not found: {name}", { name }) }
          }
        />
      </div>
    );
  }
  const enabled = server.enabled !== false;
  const missingScript = /approval_required/.test((prompts.error?.message ?? "") + (tools.error?.message ?? ""));

  return (
    <div>
      <DetailHeader
        icon={<Plug className="size-4" />}
        title={server.name}
        subtitle={server.transport === "stdio" ? `${server.command} ${server.args.join(" ")}` : server.url}
        pill={<StatusPill tone={enabled ? "ok" : "off"} label={enabled ? tr("Ready") : tr("Disabled")} />}
        onBack={() => navigate("/tools")}
        actions={
          <>
            <Button size="sm" variant="outline" loading={busy} onClick={() => void refresh()}>
              <RefreshCw /> {tr("Refresh tools")}
            </Button>
            <Button size="sm" onClick={() => setEditOpen(true)}>
              {tr("Edit")}
            </Button>
          </>
        }
      />
      <ErrorCallout
        error={servers.error ?? tools.error ?? prompts.error ?? resources.error}
        onRetry={() => void refresh()}
      />

      <DetailSection title={tr("Connection")}>
        <Panel className="p-4">
          <SettingRow title={tr("Enabled")} hint={`${tr("Transport")}: ${server.transport.toUpperCase()}`}>
            <Switch checked={enabled} onCheckedChange={(checked) => void toggleServer(checked)} />
          </SettingRow>
          <div className="mt-3.5 border-t border-border-subtle pt-3.5 text-xs">
            {server.transport === "stdio" ? (
              <div className="grid gap-2.5">
                <div>
                  <div className="mb-1 text-[11px] text-text-subtle">{tr("Command")}</div>
                  <PathLine value={`${server.command} ${server.args.join(" ")}`} />
                </div>
                {Object.entries(server.env).length > 0 ? (
                  <div className="grid gap-1.5">
                    {Object.entries(server.env).map(([key, value]) => (
                      <div key={key} className="flex items-center justify-between gap-2 font-mono text-[11.5px]">
                        <span className="text-text-muted">{key}</span>
                        <span className="truncate text-text">{value}</span>
                      </div>
                    ))}
                  </div>
                ) : null}
              </div>
            ) : (
              <div className="grid gap-2.5">
                <div>
                  <div className="mb-1 text-[11px] text-text-subtle">URL</div>
                  <PathLine value={server.url} />
                </div>
                {Object.entries(server.headers).map(([key, value]) => (
                  <div key={key} className="flex items-center justify-between gap-2 font-mono text-[11.5px]">
                    <span className="text-text-muted">{key}</span>
                    <span className="truncate text-text">{value}</span>
                  </div>
                ))}
              </div>
            )}
          </div>
          {missingScript ? (
            <div className="mt-3 rounded-lg bg-warning-soft px-2.5 py-2 text-[11.5px] text-warning">
              {tr("Waiting for approval — review the pending secret binding in the menu bar, then refresh tools.")}
            </div>
          ) : null}
        </Panel>
      </DetailSection>

      <DetailSection title={tr("Tools · {count}", { count: related.length })}>
        {related.length === 0 ? (
          <div className="rounded-xl border border-dashed border-border py-4 text-center text-xs text-text-muted">
            {tr("No tools discovered yet.")}
          </div>
        ) : (
          <div className="list-panel">
            {related.map((tool) => (
              <ToolPolicyRow key={tool.name} tool={tool} policy={policy.data} onChanged={() => void policy.reload()} />
            ))}
          </div>
        )}
      </DetailSection>

      <DetailSection title={tr("Prompts · {count}", { count: prompts.data?.prompts?.length ?? 0 })}>
        {(prompts.data?.prompts ?? []).length === 0 ? (
          <div className="rounded-xl border border-dashed border-border py-4 text-center text-xs text-text-muted">
            {tr("This server exposes no prompts.")}
          </div>
        ) : (
          <div className="grid gap-2 sm:grid-cols-2">
            {(prompts.data?.prompts ?? []).map((prompt) => (
              <div key={prompt.name} className="panel flex items-center gap-2 px-3 py-2.5">
                <div className="min-w-0 flex-1">
                  <div className="truncate text-xs font-label">{prompt.name}</div>
                  <div className="truncate text-[11px] text-text-muted">{prompt.description ?? tr("Prompt")}</div>
                </div>
                <Button size="sm" variant="outline" onClick={() => void readPrompt(prompt)}>
                  <Play /> {tr("Get")}
                </Button>
              </div>
            ))}
          </div>
        )}
      </DetailSection>

      <DetailSection title={tr("Resources · {count}", { count: resources.data?.resources?.length ?? 0 })}>
        {(resources.data?.resources ?? []).length === 0 && (resources.data?.resource_templates ?? []).length === 0 ? (
          <div className="rounded-xl border border-dashed border-border py-4 text-center text-xs text-text-muted">
            {tr("This server exposes no resources.")}
          </div>
        ) : (
          <div className="grid gap-2 sm:grid-cols-2">
            {[...(resources.data?.resources ?? []), ...(resources.data?.resource_templates ?? [])].map((resource) => (
              <div key={resource.uri} className="panel flex items-center gap-2 px-3 py-2.5">
                <BookOpen className="size-3.5 shrink-0 text-text-subtle" />
                <div className="min-w-0 flex-1">
                  <div className="truncate text-xs font-label">{resource.name ?? resource.uri}</div>
                  <div className="mono-wrap truncate text-[11px] text-text-muted">{resource.uri}</div>
                </div>
                <Button size="sm" variant="outline" onClick={() => void readResource(resource)}>
                  <Play /> {tr("Read")}
                </Button>
              </div>
            ))}
          </div>
        )}
      </DetailSection>

      <DetailSection title={tr("Logs · recent MCP calls")}>
        <div className="list-panel text-xs">
          {(logs.data?.entries ?? []).length === 0 ? (
            <div className="px-3.5 py-3.5 text-text-muted">{tr("No recent calls.")}</div>
          ) : (
            (logs.data?.entries ?? []).slice(0, 30).map((entry, index) => (
              <div
                key={index}
                className="list-row flex items-center gap-3 border-b border-border-subtle px-3.5 py-1.5 font-mono text-[11px] last:border-0"
              >
                <span className="text-text-muted">{entry.created_at ? formatRelative(entry.created_at) : "—"}</span>
                <span className="truncate">{entry.tool}</span>
                {entry.latency_ms != null ? (
                  <span className="ml-auto tabular-nums text-text-subtle">{entry.latency_ms}ms</span>
                ) : null}
                <span className={entry.latency_ms == null ? "ml-auto" : ""}>{entry.outcome}</span>
              </div>
            ))
          )}
        </div>
      </DetailSection>

      <DangerZone
        description={tr(
          "Agents using this server through Axrel lose its tools. Skills that require them may need setup.",
        )}
        action={
          <Button size="sm" variant="danger" onClick={() => setDeleteOpen(true)}>
            <Trash2 /> {tr("Delete")}
          </Button>
        }
      />

      <McpServerDialog
        open={editOpen}
        onOpenChange={setEditOpen}
        initial={server}
        onSaved={() => void servers.reload()}
      />
      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={tr('Delete MCP server "{name}"?', { name })}
        description={tr(
          "Agents using this server through Axrel lose its tools. Skills that require them may need setup.",
        )}
        confirmLabel={tr("Delete server")}
        onConfirm={() => void removeServer()}
      />
      <Dialog
        open={!!resultOpen}
        onOpenChange={(open) => {
          if (!open) setResultOpen(null);
        }}
      >
        <DialogContent className="max-h-[82vh] max-w-[720px] overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{tr("Server response")}</DialogTitle>
          </DialogHeader>
          <pre className="mono-wrap whitespace-pre-wrap rounded-lg border border-border-subtle bg-surface-sunken p-3 text-xs">
            {resultOpen}
          </pre>
          <DialogFooter>
            <Button variant="outline" onClick={() => setResultOpen(null)}>
              {tr("Close")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function ToolPolicyRow({
  tool,
  policy,
  onChanged,
}: {
  tool: ToolSummary;
  policy: ToolPolicy | null;
  onChanged: () => void;
}) {
  const { toast } = useToast();
  const [open, setOpen] = useState(false);
  const disabled = policy?.disabled_tools?.includes(tool.name) ?? false;
  const override = policy?.overrides?.[tool.name];
  const risk = override ?? tool.risk;
  const reach = policy?.tool_reach?.[tool.name] ?? [];
  const [busy, setBusy] = useState(false);

  async function update(body: Record<string, unknown>) {
    setBusy(true);
    const res = await api<{ pending_approval?: boolean; approval_id?: string }>(
      `/v1/tools/${encodeURIComponent(tool.name)}/policy`,
      { method: "POST", body: JSON.stringify(body) },
    );
    setBusy(false);
    if (res.ok) {
      if (res.data?.pending_approval) {
        toast.info(tr("Risk downgrade waiting for approval"), {
          description: tr("Approval {id} is pending in the menu bar.", { id: res.data.approval_id ?? "" }),
        });
      } else {
        toast.success(tr("Tool policy updated"));
      }
      onChanged();
    } else {
      toast.error(res.error?.message ?? tr("Policy update failed"), { description: res.error?.next_action });
    }
  }

  return (
    <div className="flex flex-wrap items-center gap-2 border-b border-border-subtle px-3.5 py-2.5 last:border-0">
      <div className="min-w-[180px] flex-1">
        <div className="flex items-center gap-2">
          <span className="mono-wrap truncate text-xs font-label">{tool.name}</span>
          <RiskPill risk={risk} />
        </div>
        <div className="truncate text-[11px] text-text-muted">{tool.description}</div>
      </div>
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger asChild>
          <Button size="sm" variant="ghost" disabled={busy}>
            <Bot />{" "}
            {reach.length
              ? tr("Reach: {reach}", {
                  reach: reach
                    .map((id) =>
                      id === "claude"
                        ? "Claude Code"
                        : id === "codex"
                          ? "Codex"
                          : id === "antigravity"
                            ? "Antigravity"
                            : id === "opencode"
                              ? "OpenCode"
                              : id,
                    )
                    .join(", "),
                })
              : tr("All agents")}
          </Button>
        </PopoverTrigger>
        <PopoverContent className="w-[232px] p-2" align="end">
          <div className="mb-1.5 px-1 text-[11px] font-label text-text-subtle">{tr("Agent reach")}</div>
          <div className="grid gap-1">
            {AGENT_IDS.map((agent) => {
              const checked = reach.length === 0 || reach.includes(agent);
              const isLastChecked = checked && reach.length === 1;
              const label =
                agent === "claude"
                  ? "Claude Code"
                  : agent === "codex"
                    ? "Codex"
                    : agent === "antigravity"
                      ? "Antigravity"
                      : "OpenCode";
              return (
                <label
                  key={agent}
                  className="flex items-center justify-between rounded px-1.5 py-1 text-xs hover:bg-surface-hover"
                >
                  <span>{label}</span>
                  <input
                    type="checkbox"
                    checked={checked}
                    disabled={busy || isLastChecked}
                    title={isLastChecked ? tr("Use the enable switch to disable this tool") : undefined}
                    onChange={() => {
                      const base = reach.length === 0 ? [...AGENT_IDS] : [...reach];
                      const next = checked ? base.filter((value) => value !== agent) : [...base, agent];
                      if (next.length === 0) return;
                      if (next.length === AGENT_IDS.length) {
                        void update({ reach: [] });
                      } else {
                        void update({ reach: next });
                      }
                    }}
                  />
                </label>
              );
            })}
          </div>
          <button
            type="button"
            className="mt-2 w-full rounded px-2 py-1 text-left text-2xs text-text-muted hover:bg-surface-hover"
            onClick={() => {
              void update({ reach: [] });
              setOpen(false);
            }}
          >
            {tr("Reset to all enabled agents")}
          </button>
        </PopoverContent>
      </Popover>
      <Select value={risk} onValueChange={(value) => void update({ risk: value })} disabled={busy}>
        <SelectTrigger className="h-control-sm w-[112px] text-xs">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="read">{tr("read")}</SelectItem>
          <SelectItem value="write">{tr("write")}</SelectItem>
          <SelectItem value="destructive">{tr("destructive")}</SelectItem>
        </SelectContent>
      </Select>
      <Switch
        checked={!disabled}
        disabled={busy}
        aria-label={tr("Enable {name}", { name: tool.name })}
        onCheckedChange={(checked) => void update({ enabled: checked })}
      />
    </div>
  );
}

function HttpGroupDetailPage({ group }: { group: string }) {
  const { toast } = useToast();
  const tools = useApi<{ tools: ToolSummary[] }>("/v1/tools");
  const policy = useApi<ToolPolicy>("/v1/tools/policy");
  const groupToml = useApi<{ group: string; filename: string; toml_content: string }>(
    `/v1/tools/group/${encodeURIComponent(group)}`,
  );
  const status = useApi<{ home_dir: string }>("/v1/status");
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [pendingLiveEnv, setPendingLiveEnv] = useState<string | null>(null);
  const [testTool, setTestTool] = useState<ToolSummary | null>(null);
  const [showToml, setShowToml] = useState(false);

  const related = (tools.data?.tools ?? []).filter((tool) => tool.group === group);
  const first = related[0];
  const live = first?.active_env?.toLowerCase() === "live" || first?.active_env?.toLowerCase() === "prod";
  const destructiveCount = related.filter((tool) => tool.risk === "destructive").length;

  async function switchEnv(env: string) {
    const res = await api(`/v1/tools/${encodeURIComponent(group)}/env`, {
      method: "POST",
      body: JSON.stringify({ env }),
    });
    if (res.ok) {
      toast.success(tr("Environment: {env}", { env }));
      await tools.reload();
    } else {
      toast.error(res.error?.message ?? tr("Switch failed"), { description: res.error?.next_action });
    }
  }

  async function openToml() {
    if (!groupToml.data) return;
    const path = `${status.data?.home_dir ?? "~/.axrel"}/vault/http-tools/${groupToml.data.filename}`;
    const res = await api("/v1/os/open-file", { method: "POST", body: JSON.stringify({ path, reveal: false }) });
    if (!res.ok) {
      await copyText(path);
      toast.info(tr("Opened path copied"), { description: res.error?.message });
    }
  }

  async function removeGroup() {
    const res = await api(`/v1/tools/group/${encodeURIComponent(group)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success(tr("HTTP tool group removed"));
      navigate("/tools");
    } else {
      toast.error(res.error?.message ?? tr("Delete failed"));
    }
  }

  if (tools.loading && !tools.data) return <SkeletonCards count={2} />;
  if (!first && !tools.loading) {
    return (
      <div>
        <DetailHeader title={tr("HTTP tool group not found")} onBack={() => navigate("/tools")} />
        <ErrorCallout
          error={
            tools.error ??
            groupToml.error ?? {
              error_code: "tool_group_not_found",
              message: tr("Group not found: {group}", { group }),
            }
          }
        />
      </div>
    );
  }

  return (
    <div>
      <DetailHeader
        icon={<Wrench className="size-4" />}
        title={group}
        subtitle={groupToml.data ? `vault/http-tools/${groupToml.data.filename}` : `vault/http-tools/${group}.toml`}
        pill={
          <span className="flex items-center gap-1">
            {live ? <StatusPill tone="pending" label={tr("LIVE")} /> : null}
            <StatusPill tone="ok" label={tr("Ready")} />
          </span>
        }
        onBack={() => navigate("/tools")}
        actions={
          <>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => void groupToml.reload()}
              aria-label={tr("Reload")}
              title={tr("Reload")}
            >
              <RefreshCw />
            </Button>
            <Button size="sm" variant="outline" onClick={() => void openToml()}>
              {tr("Open in editor")}
            </Button>
            {first ? (
              <Segmented
                label={tr("Environment")}
                value={first.active_env}
                options={first.available_envs.map((env) => ({ value: env, label: env }))}
                onChange={(env) => {
                  if (env === first.active_env) return;
                  if (env.toLowerCase() === "live" || env.toLowerCase() === "prod") {
                    setPendingLiveEnv(env);
                  } else {
                    void switchEnv(env);
                  }
                }}
              />
            ) : null}
          </>
        }
      />
      <ErrorCallout error={tools.error ?? policy.error ?? groupToml.error} onRetry={() => void tools.reload()} />

      <DetailSection title={tr("Tools · {count}", { count: related.length })}>
        <div className="list-panel">
          {related.map((tool) => (
            <div key={tool.name} className="border-b border-border-subtle last:border-0">
              <ToolPolicyRow tool={tool} policy={policy.data} onChanged={() => void policy.reload()} />
              <div className="flex items-center justify-between gap-2 border-t border-border-subtle bg-surface-sunken/40 px-3.5 py-1.5 text-[11px] text-text-muted">
                <span className="font-mono">{tool.input_schema ? tr("schema available") : tr("no schema")}</span>
                <Button size="sm" variant="ghost" onClick={() => setTestTool(tool)}>
                  <Play /> {tr("Test")}
                </Button>
              </div>
            </div>
          ))}
          {related.length === 0 ? (
            <div className="px-3.5 py-4 text-center text-xs text-text-muted">
              {tr("No tools loaded from this group.")}
            </div>
          ) : null}
        </div>
      </DetailSection>

      <DetailSection
        title={tr("Definition")}
        action={
          <Button size="sm" variant="ghost" onClick={() => setShowToml((value) => !value)}>
            {showToml ? tr("Hide TOML") : tr("Show TOML (read-only)")}
          </Button>
        }
      >
        {showToml ? (
          <pre className="mono-wrap max-h-[420px] overflow-auto whitespace-pre rounded-xl border border-border-subtle bg-surface-sunken p-3.5 text-[11.5px] leading-[17px]">
            {groupToml.data?.toml_content ?? tr("Loading…")}
          </pre>
        ) : (
          <Panel className="px-3.5 py-2.5 text-xs text-text-muted">
            {tr("Source of truth: declarative TOML edited in your editor or by an agent.")}
          </Panel>
        )}
      </DetailSection>

      <DangerZone
        description={tr(
          "The group file is removed from vault/http-tools/. Skills that require its tools may need setup.",
        )}
        action={
          <Button size="sm" variant="danger" onClick={() => setDeleteOpen(true)}>
            <Trash2 /> {tr("Delete")}
          </Button>
        }
      />

      <TestToolDialog tool={testTool} activeEnv={testTool?.active_env ?? ""} onClose={() => setTestTool(null)} />

      <ConfirmDialog
        open={pendingLiveEnv !== null}
        onOpenChange={(open) => {
          if (!open) setPendingLiveEnv(null);
        }}
        title={tr('Switch "{group}" to {env}?', { group, env: pendingLiveEnv ?? "live" })}
        description={tr("Calls will target the live endpoint. This group contains {count} destructive tool(s).", {
          count: destructiveCount,
        })}
        confirmLabel={tr("Switch to LIVE")}
        onConfirm={async () => {
          if (!pendingLiveEnv) return;
          await switchEnv(pendingLiveEnv);
          setPendingLiveEnv(null);
        }}
      />

      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={tr('Delete HTTP tool group "{group}"?', { group })}
        description={tr(
          "The group file is removed from vault/http-tools/. Skills that require its tools may need setup.",
        )}
        confirmLabel={tr("Delete group")}
        onConfirm={() => void removeGroup()}
      />
    </div>
  );
}

function McpServerDialog({
  open,
  onOpenChange,
  initial,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initial?: McpServerConfig;
  onSaved: () => void;
}) {
  const { toast } = useToast();
  const [name, setName] = useState(initial?.name ?? "");
  const [transport, setTransport] = useState<"stdio" | "http">(initial?.transport ?? "stdio");
  const [command, setCommand] = useState(initial?.transport === "stdio" ? initial.command : "");
  const [argsText, setArgsText] = useState(initial?.transport === "stdio" ? initial.args.join("\n") : "");
  const [envText, setEnvText] = useState(initial?.transport === "stdio" ? keyValuesText(initial.env) : "");
  const [url, setUrl] = useState(initial?.transport === "http" ? initial.url : "");
  const [headersText, setHeadersText] = useState(initial?.transport === "http" ? keyValuesText(initial.headers) : "");
  const [paste, setPaste] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (!open) return;
    setName(initial?.name ?? "");
    setTransport(initial?.transport ?? "stdio");
    setCommand(initial?.transport === "stdio" ? initial.command : "");
    setArgsText(initial?.transport === "stdio" ? initial.args.join("\n") : "");
    setEnvText(initial?.transport === "stdio" ? keyValuesText(initial.env) : "");
    setUrl(initial?.transport === "http" ? initial.url : "");
    setHeadersText(initial?.transport === "http" ? keyValuesText(initial.headers) : "");
    setPaste("");
    setBusy(false);
  }, [open, initial]);

  function loadPaste() {
    try {
      const parsed = JSON.parse(paste);
      const root = parsed.mcpServers ?? parsed;
      const key = parsed.mcpServers ? Object.keys(parsed.mcpServers)[0] : parsed.name;
      const entry = parsed.mcpServers ? parsed.mcpServers[key] : parsed;
      if (!key || !entry) throw new Error(tr("No MCP server entry found"));
      setName(key);
      if (entry.url) {
        setTransport("http");
        setUrl(entry.url);
        setHeadersText(keyValuesText(entry.headers ?? {}));
      } else {
        setTransport("stdio");
        setCommand(entry.command ?? "");
        setArgsText((entry.args ?? []).join("\n"));
        setEnvText(keyValuesText(entry.env ?? {}));
      }
      toast.success(tr("Parsed MCP config"));
    } catch (err) {
      toast.error(tr("Could not parse JSON"), { description: errorMessage(err, tr("Could not parse JSON")) });
    }
  }

  async function save() {
    if (!name.trim()) {
      toast.error(tr("Name is required"));
      return;
    }
    const payload: McpServerConfig =
      transport === "stdio"
        ? {
            name: name.trim(),
            transport: "stdio",
            command: command.trim(),
            args: argsText
              .split(/\r?\n/)
              .map((v) => v.trim())
              .filter(Boolean),
            env: parseKeyValues(envText),
          }
        : { name: name.trim(), transport: "http", url: url.trim(), headers: parseKeyValues(headersText) };
    setBusy(true);
    const res = await api("/v1/mcp", { method: "POST", body: JSON.stringify(payload) });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("MCP server saved"));
      onOpenChange(false);
      onSaved();
    } else {
      toast.error(res.error?.message ?? tr("Save failed"), { description: res.error?.next_action });
    }
  }

  return (
    <DialogPrimitive
      open={open}
      onOpenChange={onOpenChange}
      title={initial ? tr("Edit {name}", { name: initial.name }) : tr("Add MCP server")}
      onSave={() => void save()}
      busy={busy}
    >
      <div className="grid gap-3">
        <FormRow label={tr("Paste MCP JSON config (optional)")}>
          <Textarea
            value={paste}
            onChange={(e) => setPaste(e.target.value)}
            placeholder='{"mcpServers":{"github":{"command":"npx","args":["-y","@modelcontextprotocol/server-github"]}}}'
            className="min-h-[72px] font-mono text-xs"
          />
          <Button size="sm" variant="outline" type="button" onClick={loadPaste}>
            {tr("Fill form")}
          </Button>
        </FormRow>
        <FormRow label={tr("Name")}>
          <Input
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="github"
            disabled={Boolean(initial)}
          />
        </FormRow>
        <FormRow label={tr("Transport")}>
          <Segmented
            label={tr("Transport")}
            value={transport}
            options={[
              { value: "stdio", label: "stdio" },
              { value: "http", label: "Streamable HTTP" },
            ]}
            onChange={(value) => setTransport(value as "stdio" | "http")}
          />
        </FormRow>
        {transport === "stdio" ? (
          <>
            <FormRow label={tr("Command")}>
              <Input value={command} onChange={(e) => setCommand(e.target.value)} placeholder="npx" />
            </FormRow>
            <FormRow label={tr("Args (one per line)")}>
              <Textarea
                value={argsText}
                onChange={(e) => setArgsText(e.target.value)}
                className="min-h-[70px] font-mono text-xs"
              />
            </FormRow>
            <FormRow label={tr("Environment (KEY=VALUE per line)")}>
              <Textarea
                value={envText}
                onChange={(e) => setEnvText(e.target.value)}
                placeholder="GITHUB_TOKEN=secret://GITHUB_TOKEN"
                className="min-h-[70px] font-mono text-xs"
              />
            </FormRow>
          </>
        ) : (
          <>
            <FormRow label={tr("URL")}>
              <Input value={url} onChange={(e) => setUrl(e.target.value)} placeholder="https://mcp.example.com/mcp" />
            </FormRow>
            <FormRow label={tr("Headers (KEY=VALUE per line)")}>
              <Textarea
                value={headersText}
                onChange={(e) => setHeadersText(e.target.value)}
                placeholder="Authorization=Bearer secret://TOKEN"
                className="min-h-[70px] font-mono text-xs"
              />
            </FormRow>
          </>
        )}
      </div>
    </DialogPrimitive>
  );
}

function DialogPrimitive({
  open,
  onOpenChange,
  title,
  onSave,
  busy,
  children,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  title: string;
  onSave: () => void;
  busy?: boolean;
  children: React.ReactNode;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[560px] max-h-[86vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
        </DialogHeader>
        {children}
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={onSave}>
            {tr("Save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
