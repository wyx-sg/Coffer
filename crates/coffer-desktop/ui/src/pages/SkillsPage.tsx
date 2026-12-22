import { useMemo, useState } from "react";
import { Copy, Download, FolderOpen, History, Plus, RefreshCw, Sparkles, Trash2, UserPlus } from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Switch } from "@/components/ui/switch";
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
  PathLine,
  SearchField,
  SkeletonCards,
  StatusPill,
  toneForStatus,
} from "@/components/AppUi";
import { copyText, errorText, formatRelative, navigate, useApi, useFilter, useQueryState } from "@/lib/hooks";
import type {
  AgentHostStatus,
  SkillCheckResponse,
  SkillDriftItem,
  SkillHistoryResponse,
  SkillSummary,
  SkillUnmanagedEntry,
} from "@/types";

export function SkillsPage({ skillName }: { skillName?: string }) {
  if (skillName) return <SkillDetailPage name={skillName} />;
  return <SkillsListPage />;
}

function SkillsListPage() {
  const { toast } = useToast();
  const [q, setQ] = useQueryState("q");
  const skills = useApi<{ skills: SkillSummary[] }>("/v1/skills");
  const check = useApi<SkillCheckResponse>("/v1/skills/check");
  const drift = useApi<{ items: SkillDriftItem[]; repaired: number }>("/v1/skills/drift");
  const unmanaged = useApi<{ skills: SkillUnmanagedEntry[] }>("/v1/skills/unmanaged");
  const agents = useApi<{ agents: AgentHostStatus[] }>("/v1/agents");
  const [importOpen, setImportOpen] = useState(false);
  const [unmanagedOpen, setUnmanagedOpen] = useState(false);
  const [requirementsOpen, setRequirementsOpen] = useState(false);
  const [source, setSource] = useState("");
  const [refName, setRefName] = useState("");
  const [subpath, setSubpath] = useState("");
  const [name, setName] = useState("");
  const [replace, setReplace] = useState(false);
  const [stage, setStage] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  const list = useFilter(skills.data?.skills ?? [], q, (skill) => [
    skill.name,
    skill.description,
    skill.requires.commands.join(" "),
    skill.requires.secrets.join(" "),
    skill.requires.tools.join(" "),
  ]);
  const missingCount =
    (check.data?.missing_commands?.length ?? 0) +
    (check.data?.missing_secrets?.length ?? 0) +
    (check.data?.missing_tools?.length ?? 0);
  const driftItems = drift.data?.items ?? [];

  async function toggle(skill: SkillSummary, enabled: boolean) {
    const res = await api(`/v1/skills/${encodeURIComponent(skill.name)}/toggle`, {
      method: "POST",
      body: JSON.stringify({ enabled }),
    });
    if (res.ok) {
      toast.success(enabled ? tr("{name} enabled", { name: skill.name }) : tr("{name} disabled", { name: skill.name }));
      await skills.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("Toggle failed"));
    }
  }

  async function repairDrift() {
    const res = await api("/v1/skills/drift/repair", { method: "POST", body: "{}" });
    if (res.ok) {
      toast.success(tr("Skill links repaired"));
      await drift.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("Repair failed"));
    }
  }

  async function adopt(entry: SkillUnmanagedEntry) {
    const res = await api("/v1/skills/adopt", {
      method: "POST",
      body: JSON.stringify({ agent: entry.agent, dir_name: entry.dir_name, location: entry.path }),
    });
    if (res.ok) {
      toast.success(tr("Adopted {name}", { name: entry.name ?? entry.dir_name }));
      await unmanaged.reload();
      await skills.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("Adopt failed"), { description: res.error?.next_action });
    }
  }

  async function stageImport() {
    setBusy(true);
    const res = await api("/v1/skills/import/stage", {
      method: "POST",
      body: JSON.stringify({
        source,
        ref_name: refName || null,
        subpath: subpath || null,
        name: name || null,
        replace,
      }),
    });
    setBusy(false);
    if (res.ok) {
      setStage(res.data);
      toast.success(tr("Source staged — review candidates below"));
    } else {
      toast.error(res.error?.message ?? tr("Stage failed"), { description: res.error?.next_action });
    }
  }

  async function confirmImport() {
    setBusy(true);
    const res = await api("/v1/skills/import/confirm", {
      method: "POST",
      body: JSON.stringify({
        source,
        ref_name: refName || null,
        subpath: subpath || null,
        name: name || null,
        replace,
      }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Skills imported"));
      setImportOpen(false);
      setStage(null);
      setSource("");
      await skills.reload();
      await check.reload();
      await agents.reload();
    } else {
      toast.error(res.error?.message ?? tr("Import failed"), { description: res.error?.next_action });
    }
  }

  return (
    <div>
      <PageHeader
        title={tr("Skills")}
        subtitle={tr("Shared agent skills delivered by symlink to every enabled host.")}
        actions={
          <Button size="sm" onClick={() => setImportOpen(true)}>
            <Plus /> {tr("Import skill")}
          </Button>
        }
        toolbar={
          <>
            <SearchField value={q} onChange={setQ} placeholder={tr("Search skills…")} />
            <Button size="sm" variant="outline" onClick={() => setUnmanagedOpen(true)}>
              {tr("Find unmanaged…")}
              {(unmanaged.data?.skills.length ?? 0) > 0 ? (
                <span className="rounded-full bg-chip px-1.5 py-px font-mono text-[10.5px] font-normal text-text-muted">
                  {unmanaged.data?.skills.length}
                </span>
              ) : null}
            </Button>
            <div className="ml-auto flex flex-wrap items-center gap-1.5">
              {missingCount > 0 ? (
                <button
                  type="button"
                  onClick={() => setRequirementsOpen(true)}
                  className="inline-flex h-7 items-center gap-1.5 rounded-lg border border-warning/25 bg-warning-soft px-2.5 text-[11.5px] font-label text-warning transition-[filter,transform] hover:brightness-[0.98] active:scale-[0.985]"
                >
                  <span className="size-1.5 rounded-full bg-current" />
                  {tr("Requirements: {count} missing across skills", { count: missingCount })}
                  <span className="font-normal opacity-80">{tr("Review →")}</span>
                </button>
              ) : null}
              {driftItems.length > 0 ? (
                <button
                  type="button"
                  onClick={() => void repairDrift()}
                  className="inline-flex h-7 items-center gap-1.5 rounded-lg border border-warning/25 bg-warning-soft px-2.5 text-[11.5px] font-label text-warning transition-[filter,transform] hover:brightness-[0.98] active:scale-[0.985]"
                >
                  <span className="size-1.5 rounded-full bg-current" />
                  {tr("{count} skill link(s) drifted", { count: driftItems.length })}
                  <span className="font-normal opacity-80">{tr("Repair →")}</span>
                </button>
              ) : null}
            </div>
          </>
        }
      />

      <ErrorCallout error={skills.error ?? check.error} onRetry={() => void skills.reload()} />
      {skills.loading && !skills.data ? <SkeletonCards count={4} /> : null}
      {skills.data ? (
        <EntityGrid>
          {list.map((skill) => {
            const missing =
              skill.requires.commands.length + skill.requires.secrets.length + skill.requires.tools.length > 0 &&
              (check.data?.missing_commands.some((c) => skill.requires.commands.includes(c)) ||
                check.data?.missing_secrets.some((s) => skill.requires.secrets.includes(s)) ||
                check.data?.missing_tools.some((t) => skill.requires.tools.includes(t)));
            const requiresCount =
              skill.requires.commands.length + skill.requires.secrets.length + skill.requires.tools.length;
            return (
              <EntityCard
                key={skill.name}
                icon={<Sparkles className="size-4" />}
                title={skill.name}
                subtitle={skill.description || `vault/skills/${skill.name}/SKILL.md`}
                subtitleMono={!skill.description}
                pill={
                  <span className="flex shrink-0 items-center gap-2">
                    {!skill.valid ? (
                      <StatusPill tone="error" label={tr("Invalid")} />
                    ) : missing ? (
                      <StatusPill tone="warn" label={tr("Needs setup")} />
                    ) : null}
                    {skill.name === "coffer-guide" ? null : (
                      <Switch
                        checked={skill.enabled}
                        aria-label={tr("Enable {name}", { name: skill.name })}
                        onCheckedChange={(checked) => void toggle(skill, checked)}
                      />
                    )}
                  </span>
                }
                secondary={
                  <span className="flex min-w-0 items-center gap-1.5 text-[11px] text-text-subtle">
                    <span className="truncate">
                      {tr("Source")}: {skill.name === "coffer-guide" ? tr("Built-in") : (skill.layer ?? "vault")}
                    </span>
                    <span aria-hidden>·</span>
                    <span className="truncate">
                      {tr("Requires")}:{" "}
                      {requiresCount === 0
                        ? tr("None")
                        : missing
                          ? tr("{count} declared · missing", { count: requiresCount })
                          : tr("{count} declared", { count: requiresCount })}
                    </span>
                  </span>
                }
                onClick={() => navigate(`/skills/${encodeURIComponent(skill.name)}`)}
              />
            );
          })}
          {list.length === 0 && q ? (
            <EmptyState
              className="entity-grid-span"
              title={tr('No skills match "{query}"', { query: q })}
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
              icon={<Sparkles className="size-5" />}
              title={tr("No skills yet")}
              description={tr("Import a folder, archive or Git URL, or adopt skills already in your agent folders.")}
              action={
                <Button size="sm" onClick={() => setImportOpen(true)}>
                  <Plus /> {tr("Import skill")}
                </Button>
              }
            />
          ) : null}
        </EntityGrid>
      ) : null}

      <Dialog open={importOpen} onOpenChange={setImportOpen}>
        <DialogContent className="max-w-[560px]">
          <DialogHeader>
            <DialogTitle>{tr("Import skill")}</DialogTitle>
          </DialogHeader>
          <div className="grid gap-3">
            <FormRow label={tr("Source (folder, .zip/.tar.gz archive, or Git URL)")}>
              <Input
                value={source}
                onChange={(e) => setSource(e.target.value)}
                placeholder="https://github.com/me/skills/tree/main/my-skill"
              />
            </FormRow>
            <div className="grid grid-cols-2 gap-3">
              <FormRow label={tr("Git ref (optional)")}>
                <Input value={refName} onChange={(e) => setRefName(e.target.value)} placeholder="main" />
              </FormRow>
              <FormRow label={tr("Subpath (optional)")}>
                <Input value={subpath} onChange={(e) => setSubpath(e.target.value)} placeholder="skills/my-skill" />
              </FormRow>
            </div>
            <div className="grid grid-cols-2 gap-3">
              <FormRow label={tr("Rename (optional)")}>
                <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="my-skill" />
              </FormRow>
              <label className="mt-5 flex items-center gap-2 text-xs">
                <input type="checkbox" checked={replace} onChange={(e) => setReplace(e.target.checked)} />{" "}
                {tr("Replace existing skill")}
              </label>
            </div>
            {stage ? (
              <pre className="mono-wrap max-h-[160px] overflow-auto whitespace-pre-wrap rounded-lg bg-surface-sunken p-2 text-2xs">
                {JSON.stringify(stage, null, 2)}
              </pre>
            ) : null}
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setImportOpen(false)}>
              {tr("Cancel")}
            </Button>
            <Button variant="outline" loading={busy} disabled={!source.trim()} onClick={() => void stageImport()}>
              {tr("Preview")}
            </Button>
            <Button loading={busy} disabled={!source.trim()} onClick={() => void confirmImport()}>
              {tr("Import")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={unmanagedOpen} onOpenChange={setUnmanagedOpen}>
        <DialogContent className="max-w-[620px] max-h-[80vh] overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{tr("Unmanaged skills in agent folders")}</DialogTitle>
          </DialogHeader>
          <div className="grid gap-2">
            {(unmanaged.data?.skills ?? []).map((entry) => (
              <div
                key={`${entry.agent}:${entry.path}`}
                className="flex items-center gap-2 rounded-lg border border-border px-3 py-2"
              >
                <div className="min-w-0 flex-1">
                  <div className="truncate text-xs font-label">
                    {entry.name ?? entry.dir_name}{" "}
                    <span className="ml-1 text-2xs text-text-muted">· {entry.agent}</span>
                  </div>
                  <div className="mono-wrap truncate text-2xs text-text-muted">{entry.path}</div>
                  {entry.reason ? <div className="text-2xs text-danger">{entry.reason}</div> : null}
                </div>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={!entry.valid || entry.foreign_link}
                  onClick={() => void adopt(entry)}
                >
                  <UserPlus /> {tr("Adopt")}
                </Button>
              </div>
            ))}
            {(unmanaged.data?.skills ?? []).length === 0 ? (
              <div className="py-4 text-center text-xs text-text-muted">{tr("No unmanaged skills found.")}</div>
            ) : null}
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setUnmanagedOpen(false)}>
              {tr("Close")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={requirementsOpen} onOpenChange={setRequirementsOpen}>
        <DialogContent className="max-w-[620px] max-h-[80vh] overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{tr("Skill requirements")}</DialogTitle>
          </DialogHeader>
          <RequirementsList check={check.data} />
          <DialogFooter>
            <Button variant="outline" onClick={() => setRequirementsOpen(false)}>
              {tr("Close")}
            </Button>
            <Button onClick={() => void check.reload()}>
              <RefreshCw /> {tr("Check again")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
      <span className="hidden">{errorText(check.error)}</span>
    </div>
  );
}

export function RequirementsList({ check, skillName }: { check: SkillCheckResponse | null; skillName?: string }) {
  const items = (check?.skills ?? []).filter((item) => !skillName || item.name === skillName);
  const missing = (items ?? []).flatMap((item) => [
    ...item.commands
      .filter((c) => !c.found)
      .map((c) => ({ kind: "Command", key: c.key, detail: c.detail ?? tr("not found") })),
    ...item.secrets
      .filter((c) => !c.found)
      .map((c) => ({ kind: "Secret", key: c.key, detail: c.detail ?? tr("missing") })),
    ...item.tools.filter((c) => !c.found).map((c) => ({ kind: "Tool", key: c.key, detail: c.detail ?? tr("missing") })),
  ]);
  const satisfied = (items ?? []).flatMap((item) => [
    ...item.commands
      .filter((c) => c.found)
      .map((c) => ({ kind: "Command", key: c.key, detail: c.detail ?? tr("found") })),
    ...item.secrets
      .filter((c) => c.found)
      .map((c) => ({ kind: "Secret", key: c.key, detail: c.detail ?? tr("present") })),
    ...item.tools.filter((c) => c.found).map((c) => ({ kind: "Tool", key: c.key, detail: c.detail ?? tr("present") })),
  ]);
  const all = [...missing, ...satisfied];
  if (all.length === 0)
    return (
      <div className="rounded-xl border border-dashed border-border px-4 py-6 text-center text-xs text-text-muted">
        {tr("No declared requirements.")}
      </div>
    );
  return (
    <div className="list-panel">
      {all.map((entry, index) => {
        const ok = !missing.includes(entry);
        return (
          <div
            key={`${entry.kind}:${entry.key}:${index}`}
            className="list-row flex items-center gap-2 border-b border-border-subtle px-3.5 py-2.5 text-xs last:border-0"
          >
            <StatusPill tone={ok ? "ok" : "warn"} label={tr(entry.kind)} />
            <span className="mono-wrap font-mono text-[11.5px] font-label">{entry.key}</span>
            <span className="ml-auto truncate text-text-muted">{entry.detail}</span>
          </div>
        );
      })}
    </div>
  );
}

function SkillDetailPage({ name }: { name: string }) {
  const { toast } = useToast();
  const skills = useApi<{ skills: SkillSummary[] }>("/v1/skills");
  const check = useApi<SkillCheckResponse>(`/v1/skills/${encodeURIComponent(name)}/check`);
  const drift = useApi<{ items: SkillDriftItem[] }>("/v1/skills/drift");
  const history = useApi<SkillHistoryResponse>(`/v1/skills/${encodeURIComponent(name)}/history?limit=10`);
  const status = useApi<{ home_dir: string }>("/v1/status");
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [rollbackRev, setRollbackRev] = useState("");
  const [confirmRollback, setConfirmRollback] = useState(false);

  const skill = skills.data?.skills.find((item) => item.name === name);
  const skillDrift = (drift.data?.items ?? []).filter((item) => item.skill === name || item.path.includes(name));

  async function toggle(enabled: boolean) {
    const res = await api(`/v1/skills/${encodeURIComponent(name)}/toggle`, {
      method: "POST",
      body: JSON.stringify({ enabled }),
    });
    if (res.ok) {
      toast.success(enabled ? tr("Skill enabled") : tr("Skill disabled"));
      await skills.reload();
    } else toast.error(res.error?.message ?? tr("Toggle failed"));
  }

  async function openInEditor() {
    const path = `${status.data?.home_dir ?? "~/.coffer"}/vault/skills/${name}/SKILL.md`;
    const res = await api("/v1/os/open-file", { method: "POST", body: JSON.stringify({ path, reveal: false }) });
    if (!res.ok) {
      await copyText(path);
      toast.info(tr("Skill path copied"), { description: res.error?.message });
    }
  }

  async function deleteSkill() {
    const res = await api(`/v1/skills/${encodeURIComponent(name)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success(tr("Skill deleted"));
      navigate("/skills");
    } else toast.error(res.error?.message ?? tr("Delete failed"));
  }

  async function rollback() {
    if (!rollbackRev.trim()) return;
    setBusy(true);
    const res = await api(`/v1/skills/${encodeURIComponent(name)}/rollback`, {
      method: "POST",
      body: JSON.stringify({ rev: rollbackRev.trim(), force: false }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Skill rolled back"));
      setRollbackRev("");
      await history.reload();
      await skills.reload();
    } else toast.error(res.error?.message ?? tr("Rollback failed"), { description: res.error?.next_action });
  }

  async function repair() {
    const res = await api("/v1/skills/drift/repair", { method: "POST", body: "{}" });
    if (res.ok) {
      toast.success(tr("Skill links repaired"));
      await drift.reload();
    } else toast.error(res.error?.message ?? tr("Repair failed"));
  }

  if (skills.loading && !skill) return <SkeletonCards count={2} />;
  if (!skill) {
    return (
      <div>
        <DetailHeader title={tr("Skill not found")} onBack={() => navigate("/skills")} />
        <ErrorCallout
          error={skills.error ?? { error_code: "skill_not_found", message: tr("Skill not found: {name}", { name }) }}
        />
      </div>
    );
  }
  const requirementsCount =
    skill.requires.commands.length + skill.requires.secrets.length + skill.requires.tools.length;
  return (
    <div>
      <DetailHeader
        icon={<Sparkles className="size-4" />}
        title={skill.name}
        subtitle={skill.description || `vault/skills/${name}/SKILL.md`}
        subtitleMono={!skill.description}
        pill={
          <StatusPill
            tone={!skill.valid ? "error" : skill.enabled ? "ok" : "off"}
            label={!skill.valid ? tr("Invalid") : skill.enabled ? tr("Enabled") : tr("Disabled")}
          />
        }
        onBack={() => navigate("/skills")}
        actions={
          <>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                void copyText(`coffer skill check ${name} --json`).then((ok) =>
                  toast.success(ok ? tr("CLI command copied") : tr("Copy failed")),
                )
              }
            >
              <Copy /> {tr("Copy CLI")}
            </Button>
            <Button size="sm" onClick={() => void openInEditor()}>
              <FolderOpen /> {tr("Open in editor")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={skills.error ?? check.error ?? history.error} onRetry={() => void check.reload()} />
      <Tabs defaultValue="requirements">
        <TabsList>
          <TabsTrigger value="requirements">{tr("Requirements")}</TabsTrigger>
          <TabsTrigger value="delivery">{tr("Delivery")}</TabsTrigger>
          <TabsTrigger value="history">{tr("History")}</TabsTrigger>
        </TabsList>
        <TabsContent value="requirements">
          <DetailSection
            title={tr("Requirements · {count}", { count: requirementsCount })}
            action={
              <Button size="sm" variant="outline" onClick={() => void check.reload()}>
                <RefreshCw /> {tr("Check again")}
              </Button>
            }
          >
            <RequirementsList check={check.data} skillName={name} />
            {(check.data?.skills?.[0]?.warnings ?? []).length > 0 ? (
              <div className="mt-2 rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">
                {(check.data?.skills[0].warnings ?? []).join(" · ")}
              </div>
            ) : null}
          </DetailSection>
        </TabsContent>
        <TabsContent value="delivery">
          <DetailSection title={tr("Delivery")}>
            <div className="panel p-4">
              <div className="flex items-center justify-between gap-4 border-b border-border-subtle pb-3.5">
                <div className="min-w-0">
                  <div className="text-[12.5px] font-label text-text">{tr("Enabled for agents")}</div>
                  <div className="mt-0.5 text-[11.5px] leading-[16px] text-text-muted">
                    {tr("When enabled, Coffer links this skill into every installed enabled host.")}
                  </div>
                </div>
                <Switch
                  checked={skill.enabled}
                  disabled={name === "coffer-guide"}
                  onCheckedChange={(checked) => void toggle(checked)}
                />
              </div>
              <div className="pt-3.5">
                {skillDrift.length > 0 ? (
                  <div className="flex items-center justify-between gap-2 rounded-lg border border-warning/25 bg-warning-soft px-3 py-2 text-[11.5px] text-warning">
                    <span>{tr("{count} link(s) drifted or missing", { count: skillDrift.length })}</span>
                    <Button size="sm" variant="outline" onClick={() => void repair()}>
                      {tr("Repair")}
                    </Button>
                  </div>
                ) : (
                  <div className="flex items-center gap-1.5 text-[11.5px] text-success">
                    <span className="size-1.5 rounded-full bg-current" />
                    {tr("All enabled hosts are linked.")}
                  </div>
                )}
                <div className="mt-3">
                  <PathLine
                    value={skill.name === "coffer-guide" ? tr("Built-in generated skill") : `vault/skills/${name}`}
                  />
                </div>
              </div>
            </div>
          </DetailSection>
        </TabsContent>
        <TabsContent value="history">
          <DetailSection title={tr("Vault history")}>
            {history.data?.dirty ? (
              <div className="mb-2 rounded-lg border border-warning/25 bg-warning-soft px-3 py-2 text-[11.5px] text-warning">
                {tr("Uncommitted changes in this skill — commit or discard first in your editor.")}
              </div>
            ) : null}
            <div className="list-panel">
              {(history.data?.entries ?? []).length === 0 ? (
                <div className="px-3.5 py-4 text-center text-xs text-text-muted">{tr("No history yet.")}</div>
              ) : (
                (history.data?.entries ?? []).map((entry) => (
                  <div
                    key={entry.commit}
                    className="list-row flex items-center gap-3 border-b border-border-subtle px-3.5 py-2.5 text-xs last:border-0"
                  >
                    <span className="shrink-0 font-mono text-[11px] text-text-muted">{entry.short_commit}</span>
                    <span className="min-w-0 flex-1 truncate">{entry.subject}</span>
                    <span className="shrink-0 text-[11px] text-text-subtle">
                      {entry.author} · {entry.date}
                    </span>
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => {
                        setRollbackRev(entry.commit);
                        setConfirmRollback(true);
                      }}
                    >
                      {tr("Roll back")}
                    </Button>
                  </div>
                ))
              )}
            </div>
          </DetailSection>
        </TabsContent>
      </Tabs>
      <DangerZone
        title={tr("Danger zone")}
        description={tr(
          "Removes vault/skills/<name> and all host links. Recoverable from vault git history while committed.",
          { name },
        )}
        action={
          <Button size="sm" variant="danger" disabled={name === "coffer-guide"} onClick={() => setDeleteOpen(true)}>
            <Trash2 /> {tr("Delete")}
          </Button>
        }
      />
      <ConfirmDialog
        open={confirmRollback}
        onOpenChange={setConfirmRollback}
        title={tr("Roll back")}
        description={`${tr("commit to roll back to")}: ${rollbackRev}`}
        confirmLabel={tr("Roll back")}
        onConfirm={async () => {
          await rollback();
          setConfirmRollback(false);
        }}
      />
      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={tr('Delete skill "{name}"?', { name })}
        description={tr(
          "Removes vault/skills/<name> and all host links. Recoverable from vault git history while committed.",
        )}
        confirmLabel={tr("Delete skill")}
        onConfirm={() => void deleteSkill()}
      />
    </div>
  );
}
