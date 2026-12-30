import { useCallback, useEffect, useState } from "react";
import {
  AlertTriangle,
  Check,
  CloudDownload,
  CloudUpload,
  Copy,
  GitBranch,
  Info,
  Laptop,
  Pause,
  Play,
  RefreshCw,
  Settings2,
  Trash2,
} from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import {
  ConfirmDialog,
  DangerZone,
  DetailSection,
  EmptyState,
  EntityCard,
  EntityGrid,
  ErrorCallout,
  FormRow,
  PageHeader,
  Panel,
  SectionHeader,
  SearchField,
  SkeletonCards,
  StatusPill,
} from "@/components/AppUi";
import { copyText, formatBytes, formatEpoch, formatRelative, navigate, useApi, useDebounced } from "@/lib/hooks";
import {
  localizeNeedsYouItem,
  localizeSyncDetail,
  openVaultRel,
  runSyncNow,
  syncStateLabel,
  syncStateTone,
} from "@/lib/sync";
import type {
  SyncHistoryResponse,
  SyncHoldView,
  SyncMachinesResponse,
  SyncRemoteCheckResponse,
  SyncStatusResponse,
} from "@/types";

export function SyncPage() {
  const { toast } = useToast();
  const status = useApi<SyncStatusResponse>("/v1/sync/status");
  const machines = useApi<SyncMachinesResponse>("/v1/sync/machines");
  const [historyQuery, setHistoryQuery] = useState("");
  const debouncedHistoryQuery = useDebounced(historyQuery, 250);
  const historyUri = `/v1/sync/history?limit=12${debouncedHistoryQuery.trim() ? `&path=${encodeURIComponent(debouncedHistoryQuery.trim())}` : ""}`;
  const historyApi = useApi<SyncHistoryResponse>(historyUri);
  const [busy, setBusy] = useState<string | null>(null);
  const [pauseOpen, setPauseOpen] = useState(false);
  const [notSyncedOpen, setNotSyncedOpen] = useState(false);
  const [remoteOpen, setRemoteOpen] = useState(false);
  const [stopOpen, setStopOpen] = useState(false);
  const [renameOpen, setRenameOpen] = useState(false);
  const [renameValue, setRenameValue] = useState("");
  const [forgetName, setForgetName] = useState<string | null>(null);
  const [moveSecretHold, setMoveSecretHold] = useState<SyncHoldView | null>(null);
  const [secretName, setSecretName] = useState("");
  const [showAllNeeds, setShowAllNeeds] = useState(false);

  const statusData = status.data;
  const configured = !!statusData?.configured && statusData?.state !== "not_set_up";

  const reloadAll = useCallback(async () => {
    await Promise.all([status.reload(), machines.reload(), historyApi.reload()]);
  }, [status.reload, machines.reload, historyApi.reload]);

  useEffect(() => {
    if (!configured) return;
    const timer = setInterval(() => void status.reload(), 6000);
    return () => clearInterval(timer);
  }, [configured, status.reload]);

  async function syncNow() {
    setBusy("run");
    const res = await runSyncNow(false);
    setBusy(null);
    if (res.ok && res.data) {
      const round = res.data.round;
      if (round.status === "error") {
        toast.error(localizeSyncDetail(round.detail) || tr("Sync failed"), {
          description: round.error_code ?? undefined,
        });
      } else if (round.status === "held") {
        toast.info(tr("Sync held for review"), { description: localizeSyncDetail(round.detail) });
      } else {
        toast.success(localizeSyncDetail(round.detail) || tr("Sync complete"));
      }
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Sync failed"), { description: res.error?.next_action });
      await reloadAll();
    }
  }

  async function pauseSync(body: Record<string, unknown>) {
    setBusy("pause");
    const res = await api("/v1/sync/pause", { method: "POST", body: JSON.stringify(body) });
    setBusy(null);
    if (res.ok) {
      toast.success(tr("Auto sync paused"));
      setPauseOpen(false);
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Pause failed"), { description: res.error?.next_action });
    }
  }

  async function resumeSync() {
    setBusy("resume");
    const res = await api("/v1/sync/resume", { method: "POST", body: "{}" });
    setBusy(null);
    if (res.ok) {
      toast.success(tr("Auto sync resumed"));
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Resume failed"), { description: res.error?.next_action });
    }
  }

  async function holdAction(id: string, action: string) {
    setBusy(`hold:${id}:${action}`);
    const res = await api(`/v1/sync/holds/${encodeURIComponent(id)}/${action}`, {
      method: "POST",
      body: "{}",
    });
    setBusy(null);
    if (res.ok) {
      toast.success(
        action === "allow"
          ? tr("Marked as not a secret — it will sync on the next round")
          : action === "restore"
            ? tr("Files restored / kept locally")
            : tr("Hold confirmed"),
      );
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Hold action failed"), { description: res.error?.next_action });
    }
  }

  async function stopSyncing() {
    setBusy("stop");
    const res = await api("/v1/sync/remote", { method: "DELETE" });
    setBusy(null);
    if (res.ok) {
      toast.success(tr("Stopped syncing on this Mac"), {
        description: tr("Vault files and Git history are preserved."),
      });
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Stop syncing failed"), { description: res.error?.next_action });
    }
  }

  async function renameSelf() {
    const name = renameValue.trim();
    if (!name) {
      toast.error(tr("Machine name is required"));
      return;
    }
    setBusy("rename");
    const res = await api("/v1/sync/machines/self", {
      method: "PATCH",
      body: JSON.stringify({ name, expected_head: statusData?.head ?? null }),
    });
    setBusy(null);
    if (res.ok) {
      toast.success(tr("Machine renamed"));
      setRenameOpen(false);
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Rename failed"), { description: res.error?.next_action });
    }
  }

  async function forgetMachine() {
    if (!forgetName) return;
    const target = forgetName;
    setForgetName(null);
    setBusy(`forget:${target}`);
    const res = await api(`/v1/sync/machines/${encodeURIComponent(target)}/forget`, {
      method: "POST",
      body: JSON.stringify({ expected_head: statusData?.head ?? null }),
    });
    setBusy(null);
    if (res.ok) {
      toast.success(tr("Machine forgotten"), {
        description: tr("Its descriptor was removed; rotate secrets if the machine was lost."),
      });
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Forget failed"), { description: res.error?.next_action });
    }
  }

  async function excludedAction(path: string, action: "allow_large" | "keep_local") {
    setBusy(`excluded:${path}:${action}`);
    const endpoint = action === "allow_large" ? "allow-large" : "keep-local";
    const res = await api<{ ok: boolean; path: string; action: string; status: SyncStatusResponse }>(
      `/v1/sync/excluded/${endpoint}`,
      { method: "POST", body: JSON.stringify({ path }) },
    );
    setBusy(null);
    if (res.ok) {
      toast.success(action === "allow_large" ? tr("Added to the sync allow list") : tr("Kept on this Mac only"), {
        description:
          action === "allow_large"
            ? tr("Axrel will include this large file in sync rounds.")
            : tr("Excluded locally via .git/info/exclude; other Macs will not receive it."),
      });
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Could not update this file"), {
        description: res.error?.next_action,
      });
    }
  }

  async function moveSecret() {
    if (!moveSecretHold) return;
    const name = secretName.trim();
    if (!name) {
      toast.error(tr("Secret name is required"));
      return;
    }
    setBusy("move-secret");
    const res = await api(`/v1/sync/holds/${encodeURIComponent(moveSecretHold.id)}/move-to-secret`, {
      method: "POST",
      body: JSON.stringify({ name }),
    });
    setBusy(null);
    if (res.ok) {
      toast.success(tr("Moved literal into secret://{name}", { name }));
      setMoveSecretHold(null);
      setSecretName("");
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Move to secret failed"), { description: res.error?.next_action });
    }
  }

  if (!statusData && status.loading) {
    return (
      <div>
        <PageHeader
          title={tr("Sync")}
          subtitle={tr("Multi-machine vault convergence through your own private Git repository.")}
        />
        <SkeletonCards count={4} />
      </div>
    );
  }

  if (!configured) {
    return (
      <div>
        <PageHeader
          title={tr("Sync")}
          subtitle={tr("Keep this vault the same on all your Macs, through a private Git repository you own.")}
          actions={<StatusPill tone="off" label={tr("Not set up")} />}
        />
        <ErrorCallout error={status.error} onRetry={() => void status.reload()} />
        <div className="mb-4 grid gap-3 sm:grid-cols-2">
          <div className="panel group flex flex-col p-4 transition-[border-color,box-shadow,transform] duration-base ease-out hover:-translate-y-0.5 hover:border-border-strong hover:shadow-card-hover">
            <div className="mb-3 flex items-center gap-2.5">
              <span className="icon-tile size-9">
                <CloudUpload className="size-4 text-accent" />
              </span>
              <span className="text-[13px] font-label text-text">{tr("Start syncing from this Mac")}</span>
            </div>
            <p className="flex-1 text-[12px] leading-[17px] text-text-muted">
              {tr("Use an empty private repository. This Mac's vault becomes the first copy.")}
            </p>
            <Button size="sm" className="mt-4 w-fit" onClick={() => navigate("/sync/setup?mode=start")}>
              {tr("Start…")}
            </Button>
          </div>
          <div className="panel group flex flex-col p-4 transition-[border-color,box-shadow,transform] duration-base ease-out hover:-translate-y-0.5 hover:border-border-strong hover:shadow-card-hover">
            <div className="mb-3 flex items-center gap-2.5">
              <span className="icon-tile size-9">
                <CloudDownload className="size-4 text-accent" />
              </span>
              <span className="text-[13px] font-label text-text">{tr("Join a vault you already sync")}</span>
            </div>
            <p className="flex-1 text-[12px] leading-[17px] text-text-muted">
              {tr("Bring this Mac in sync with your other Macs. Nothing here is lost; a backup is saved first.")}
            </p>
            <Button
              size="sm"
              variant="outline"
              className="mt-4 w-fit"
              onClick={() => navigate("/sync/setup?mode=join")}
            >
              {tr("Join…")}
            </Button>
          </div>
        </div>
        <div className="flex items-start gap-2.5 rounded-xl border border-border-subtle bg-surface-sunken/50 p-3 text-[11.5px] leading-[16px] text-text-muted">
          <Info className="mt-0.5 size-3.5 shrink-0 text-text-subtle" />
          <div>
            {tr(
              "Your files are stored as plain text in that repository, except secrets (encrypted). Files larger than 10 MB are skipped by default. Machine-local settings (channels.toml, pairing, proxy tokens, runs.db) never sync.",
            )}
          </div>
        </div>
        <div className="mt-6 flex items-center gap-2">
          <Button
            size="sm"
            variant="ghost"
            onClick={() =>
              void copyText("axrel sync --help").then((ok) =>
                toast.success(ok ? tr("CLI hint copied") : tr("Copy failed")),
              )
            }
          >
            <Copy /> {tr("Copy CLI")}
          </Button>
        </div>
      </div>
    );
  }

  const needs = (statusData?.needs_you ?? []).map(localizeNeedsYouItem);
  const visibleNeeds = showAllNeeds ? needs : needs.slice(0, 5);
  const lastError = statusData?.last_round?.error_code
    ? {
        error_code: statusData.last_round.error_code,
        message: localizeSyncDetail(statusData.last_round.detail) || tr("Sync needs attention"),
        next_action: statusData.remote?.next_action ?? tr("Retry sync or inspect the remote settings"),
      }
    : null;
  const machineList = machines.data?.machines ?? [];

  return (
    <div>
      <PageHeader
        title={tr("Sync")}
        subtitle={tr("Git does transport and history; Axrel enforces safety policy.")}
        actions={
          <>
            <StatusPill tone={syncStateTone(statusData?.state ?? "")} label={syncStateLabel(statusData?.state ?? "")} />
            {statusData?.paused ? (
              <Button size="sm" variant="outline" loading={busy === "resume"} onClick={() => void resumeSync()}>
                <Play /> {tr("Resume")}
              </Button>
            ) : (
              <Button size="sm" variant="outline" onClick={() => setPauseOpen(true)}>
                <Pause /> {tr("Pause")}
              </Button>
            )}
            <Button size="sm" variant="outline" onClick={() => setRemoteOpen(true)}>
              <Settings2 /> {tr("Remote settings…")}
            </Button>
            <Button size="sm" loading={busy === "run"} onClick={() => void syncNow()}>
              <RefreshCw /> {tr("Sync now")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={status.error ?? machines.error} onRetry={() => void reloadAll()} />
      {lastError ? <ErrorCallout error={lastError} title={tr("Sync error")} onRetry={() => void syncNow()} /> : null}
      {statusData?.paused ? (
        <div className="mb-4 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-surface-raised px-3 py-2 text-xs text-text-muted">
          <span>
            {statusData.paused_until
              ? tr("Auto sync is paused until {time}.", { time: formatEpoch(statusData.paused_until) })
              : tr("Auto sync is paused.")}
          </span>
          <Button size="sm" variant="outline" loading={busy === "resume"} onClick={() => void resumeSync()}>
            <Play /> {tr("Resume")}
          </Button>
        </div>
      ) : null}

      <Panel className="mb-4 p-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex min-w-0 items-start gap-3">
            <span className="icon-tile size-9">
              <GitBranch className="size-4 text-accent" />
            </span>
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <span className="mono-wrap break-all text-sm font-label">
                  {statusData?.remote?.display_url || tr("No remote configured")}
                </span>
                <span className="rounded bg-surface-sunken px-1.5 py-0.5 font-mono text-2xs text-text-muted">
                  {statusData?.branch || "main"}
                </span>
                <StatusPill
                  tone={statusData?.auto_sync ? "ok" : "off"}
                  label={statusData?.auto_sync ? tr("Auto sync on") : tr("Manual")}
                />
              </div>
              <div className="mt-1 flex flex-wrap items-center gap-x-4 gap-y-1 text-2xs text-text-muted">
                <span>
                  {tr("Last synced {time}", {
                    time: statusData?.last_synced_at ? formatRelative(statusData.last_synced_at) : tr("not yet"),
                  })}
                </span>
                <span>{tr("{count} unsynced local change(s)", { count: statusData?.unsynced_changes ?? 0 })}</span>
                {statusData?.behind ? (
                  <span>{tr("{count} commit(s) behind remote", { count: statusData.behind })}</span>
                ) : null}
                {statusData?.not_synced.length ? (
                  <button
                    type="button"
                    className="text-accent-text hover:underline"
                    onClick={() => setNotSyncedOpen(true)}
                  >
                    {tr("Not synced: {count} large file(s) ›", { count: statusData.not_synced.length })}
                  </button>
                ) : null}
                {statusData?.key_state === "differs" ? (
                  <span className="text-warning">{tr("Key differs — secrets stay locked here")}</span>
                ) : null}
              </div>
            </div>
          </div>
        </div>
      </Panel>

      {needs.length > 0 ? (
        <DetailSection
          title={tr("Needs you · {count}", { count: needs.length })}
          action={
            needs.length > 5 ? (
              <Button size="sm" variant="ghost" onClick={() => setShowAllNeeds((v) => !v)}>
                {showAllNeeds ? tr("Show fewer") : tr("+{count} more", { count: needs.length - 5 })}
              </Button>
            ) : null
          }
        >
          <div className="grid gap-2">
            {visibleNeeds.map((item) => (
              <div key={item.id} className="panel p-3.5">
                <div className="flex flex-wrap items-start justify-between gap-2">
                  <div className="flex min-w-0 items-start gap-2.5">
                    <span
                      className={`mt-0.5 flex size-7 shrink-0 items-center justify-center rounded-full ${
                        item.severity === "error"
                          ? "bg-danger-soft text-danger"
                          : item.severity === "warn"
                            ? "bg-warning-soft text-warning"
                            : "bg-accent-soft text-accent-text"
                      }`}
                    >
                      {item.severity === "error" ? (
                        <AlertTriangle className="size-3.5" />
                      ) : (
                        <Info className="size-3.5" />
                      )}
                    </span>
                    <div className="min-w-0">
                      <div className="text-xs font-label text-text">{item.title}</div>
                      <div className="mt-0.5 text-2xs text-text-muted">{item.detail}</div>
                    </div>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    {item.kind === "conflict" ? (
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => navigate(`/sync/conflicts/${encodeURIComponent(item.id)}`)}
                      >
                        {tr("Review ›")}
                      </Button>
                    ) : null}
                    {item.kind === "plaintext_hold" && item.path ? (
                      <>
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() =>
                            void openVaultRel(`/${item.path}`, { line: item.line }).then((res) => {
                              if (!res.ok) toast.error(res.error?.message ?? tr("Could not open file"));
                            })
                          }
                        >
                          {tr("Open in editor")}
                        </Button>
                        {item.path.endsWith(".toml") ? (
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={() => {
                              setSecretName("");
                              setMoveSecretHold({
                                id: item.id,
                                kind: "plaintext",
                                paths: item.path ? [item.path] : [],
                                message: item.title,
                                detail: item.detail,
                                created_at: 0,
                                count: 1,
                              });
                            }}
                          >
                            {tr("Move to secret…")}
                          </Button>
                        ) : null}
                        <Button
                          size="sm"
                          variant="outline"
                          loading={busy === `hold:${item.id}:allow`}
                          onClick={() => void holdAction(item.id, "allow")}
                        >
                          {tr("Not a secret")}
                        </Button>
                      </>
                    ) : null}
                    {item.kind === "outbound_deletion_hold" ? (
                      <>
                        <Button
                          size="sm"
                          variant="outline"
                          loading={busy === `hold:${item.id}:restore`}
                          onClick={() => void holdAction(item.id, "restore")}
                        >
                          {tr("Restore files")}
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          loading={busy === `hold:${item.id}:apply`}
                          onClick={() => void holdAction(item.id, "apply")}
                        >
                          {tr("Sync deletions")}
                        </Button>
                      </>
                    ) : null}
                    {item.kind === "inbound_deletion_hold" ? (
                      <>
                        <Button
                          size="sm"
                          variant="outline"
                          loading={busy === `hold:${item.id}:apply`}
                          onClick={() => void holdAction(item.id, "apply")}
                        >
                          {tr("Apply deletions")}
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          loading={busy === `hold:${item.id}:restore`}
                          onClick={() => void holdAction(item.id, "restore")}
                        >
                          {tr("Keep files here")}
                        </Button>
                      </>
                    ) : null}
                    {item.kind === "key_differs" ? (
                      <Button size="sm" variant="outline" onClick={() => navigate("/settings/security?import=1")}>
                        {tr("Import key backup…")}
                      </Button>
                    ) : null}
                    {item.kind === "last_error" ? (
                      <Button size="sm" variant="outline" loading={busy === "run"} onClick={() => void syncNow()}>
                        {tr("Retry sync")}
                      </Button>
                    ) : null}
                    {item.kind === "remote_rewritten" ? (
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() =>
                          void copyText(JSON.stringify(statusData, null, 2)).then((ok) =>
                            toast.success(ok ? tr("Diagnostics copied") : tr("Copy failed")),
                          )
                        }
                      >
                        <Copy /> {tr("Copy diagnostics")}
                      </Button>
                    ) : null}
                  </div>
                </div>
              </div>
            ))}
          </div>
        </DetailSection>
      ) : null}

      <SectionHeader title={tr("Machines")} count={machineList.length} />
      {machines.loading && !machines.data ? (
        <SkeletonCards count={2} />
      ) : (
        <EntityGrid>
          {machineList.map((machine) => (
            <EntityCard
              key={machine.machine_id}
              icon={<Laptop className="size-4" />}
              title={machine.name || machine.machine_id}
              subtitle={`${machine.platform} · Axrel ${machine.axrel_version}`}
              pill={
                <span className="flex shrink-0 items-center gap-1.5">
                  <StatusPill
                    tone={machine.is_self ? "info" : !machine.key_matches ? "warn" : machine.stale ? "off" : "ok"}
                    label={
                      machine.is_self
                        ? tr("This Mac")
                        : !machine.key_matches
                          ? tr("Key differs")
                          : machine.stale
                            ? tr("Stale")
                            : tr("Up to date")
                    }
                  />
                  <Button
                    size="sm"
                    variant="ghost"
                    className="h-6 px-2 text-[11px]"
                    onClick={() => {
                      if (machine.is_self) {
                        setRenameValue(machine.name);
                        setRenameOpen(true);
                      } else setForgetName(machine.machine_id);
                    }}
                  >
                    {machine.is_self ? tr("Rename") : tr("Forget…")}
                  </Button>
                </span>
              }
              rows={[
                {
                  label: tr("Last sync"),
                  value: machine.last_sync_at ? formatRelative(machine.last_sync_at) : tr("Never"),
                },
                { label: tr("Machine ID"), value: machine.machine_id.slice(0, 14) },
              ]}
            />
          ))}
          {machineList.length === 0 ? (
            <EmptyState
              className="entity-grid-span"
              title={tr("No machine descriptors yet")}
              description={tr("Run Sync now once to register this Mac in the vault.")}
            />
          ) : null}
        </EntityGrid>
      )}

      <SectionHeader
        title={tr("History")}
        action={
          <div className="flex flex-wrap items-center gap-2">
            <SearchField value={historyQuery} onChange={setHistoryQuery} placeholder={tr("Search files…")} />
            <Button size="sm" variant="ghost" onClick={() => navigate("/sync/history")}>
              {tr("View all ›")}
            </Button>
          </div>
        }
      />
      <div className="list-panel">
        {(historyApi.data?.entries ?? []).map((entry) => (
          <button
            key={entry.sha}
            type="button"
            onClick={() => navigate(`/sync/history/${entry.sha}`)}
            className="list-row flex w-full items-center gap-3 border-b border-border-subtle px-3.5 py-2.5 text-left text-xs last:border-0"
          >
            <span className="w-[72px] shrink-0 font-mono text-2xs text-text-subtle">
              {formatRelative(entry.timestamp)}
            </span>
            <span className="w-[110px] shrink-0 truncate text-2xs text-text-muted">
              {entry.machine ? entry.machine.slice(0, 12) : entry.actor || entry.author}
            </span>
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-1.5">
                <span className="truncate font-label">{localizeSyncDetail(entry.subject)}</span>
                {entry.exec_surface ? <StatusPill tone="warn" label={tr("exec surface")} /> : null}
              </span>
              <span className="mono-wrap mt-0.5 block truncate text-2xs text-text-subtle">
                {tr("{count} file(s)", { count: entry.files_changed })}
                {entry.sample_paths.length ? ` · ${entry.sample_paths.join(" · ")}` : ""}
              </span>
            </span>
            <span className="shrink-0 text-2xs text-text-subtle">{entry.short_sha}</span>
          </button>
        ))}
        {!historyApi.loading && (historyApi.data?.entries.length ?? 0) === 0 ? (
          <div className="px-3 py-5 text-center text-xs text-text-muted">
            {historyQuery ? tr("No commits match that path.") : tr("No synced commits yet.")}
          </div>
        ) : null}
      </div>

      <div className="mt-8">
        <DangerZone
          description={tr(
            "Stop syncing on this Mac: files, history and the vault stay here; other machines are unaffected.",
          )}
          action={
            <Button size="sm" variant="danger" onClick={() => setStopOpen(true)}>
              <Trash2 /> {tr("Stop syncing on this Mac…")}
            </Button>
          }
        />
      </div>

      <Dialog open={pauseOpen} onOpenChange={setPauseOpen}>
        <DialogContent className="max-w-[440px]">
          <DialogHeader>
            <DialogTitle>{tr("Pause auto sync")}</DialogTitle>
            <DialogDescription>{tr("Manual Sync now still works while paused.")}</DialogDescription>
          </DialogHeader>
          <div className="grid gap-2">
            <Button variant="outline" loading={busy === "pause"} onClick={() => void pauseSync({ for_seconds: 3600 })}>
              {tr("Pause for 1 hour")}
            </Button>
            <Button
              variant="outline"
              loading={busy === "pause"}
              onClick={() => {
                const now = new Date();
                const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 9, 0, 0).getTime();
                void pauseSync({ until: Math.floor(next / 1000) });
              }}
            >
              {tr("Pause until tomorrow")}
            </Button>
            <Button variant="outline" loading={busy === "pause"} onClick={() => void pauseSync({})}>
              {tr("Pause until I resume")}
            </Button>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setPauseOpen(false)}>
              {tr("Cancel")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={notSyncedOpen} onOpenChange={setNotSyncedOpen}>
        <DialogContent className="max-h-[80vh] max-w-[640px] overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{tr("Not synced · large files")}</DialogTitle>
            <DialogDescription>
              {tr(
                "Files above the remote size limit are skipped to avoid bloating Git history forever. Sync anyway writes allow_large to vault/.axrel/sync.toml; Keep this Mac only excludes the file locally in .git/info/exclude.",
              )}
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-1.5">
            {(statusData?.not_synced ?? []).map((file) => (
              <div
                key={file.path}
                className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border px-2.5 py-1.5 text-xs"
              >
                <span className="mono-wrap min-w-0 flex-1 truncate" title={file.path}>
                  {file.path}
                </span>
                <span className="shrink-0 text-2xs text-text-muted">{formatBytes(file.size)}</span>
                <div className="flex shrink-0 items-center gap-1.5">
                  <Button
                    size="sm"
                    variant="outline"
                    loading={busy === `excluded:${file.path}:allow_large`}
                    onClick={() => void excludedAction(file.path, "allow_large")}
                  >
                    {tr("Sync anyway")}
                  </Button>
                  <Button
                    size="sm"
                    variant="ghost"
                    loading={busy === `excluded:${file.path}:keep_local`}
                    onClick={() => void excludedAction(file.path, "keep_local")}
                  >
                    {tr("Keep this Mac only")}
                  </Button>
                </div>
              </div>
            ))}
          </div>
          <DialogFooter>
            <Button
              variant="outline"
              onClick={() =>
                void copyText((statusData?.not_synced ?? []).map((f) => f.path).join("\n")).then((ok) =>
                  toast.success(ok ? tr("Paths copied") : tr("Copy failed")),
                )
              }
            >
              <Copy /> {tr("Copy paths")}
            </Button>
            <Button variant="ghost" onClick={() => setNotSyncedOpen(false)}>
              {tr("Close")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <RemoteSettingsDialog
        open={remoteOpen}
        onOpenChange={setRemoteOpen}
        currentUrl={statusData?.remote?.display_url ?? ""}
        onSaved={() => void reloadAll()}
      />

      <ConfirmDialog
        open={stopOpen}
        onOpenChange={setStopOpen}
        title={tr("Stop syncing on this Mac?")}
        description={tr(
          "Axrel removes the remote configuration from local sync state. Your vault files, .git history and machine descriptor remain; other machines keep syncing.",
        )}
        confirmLabel={tr("Stop syncing")}
        onConfirm={() => void stopSyncing()}
      />

      <Dialog open={renameOpen} onOpenChange={setRenameOpen}>
        <DialogContent className="max-w-[420px]">
          <DialogHeader>
            <DialogTitle>{tr("Rename this Mac")}</DialogTitle>
          </DialogHeader>
          <FormRow label={tr("Machine name")}>
            <Input
              value={renameValue}
              onChange={(event) => setRenameValue(event.target.value)}
              placeholder="MacBook Pro"
            />
          </FormRow>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setRenameOpen(false)}>
              {tr("Cancel")}
            </Button>
            <Button loading={busy === "rename"} onClick={() => void renameSelf()}>
              {tr("Save name")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={!!forgetName}
        onOpenChange={(open) => {
          if (!open) setForgetName(null);
        }}
        title={tr("Forget machine {name}?", { name: forgetName ?? "" })}
        description={tr(
          "Removes its descriptor from the vault. That machine still holds the vault key and encrypted secrets — rotate credentials if it was lost.",
        )}
        confirmLabel={tr("Forget machine")}
        onConfirm={() => void forgetMachine()}
      />

      <Dialog
        open={!!moveSecretHold}
        onOpenChange={(open) => {
          if (!open) setMoveSecretHold(null);
        }}
      >
        <DialogContent className="max-w-[440px]">
          <DialogHeader>
            <DialogTitle>{tr("Move literal to secret")}</DialogTitle>
            <DialogDescription>
              {tr("Stores the literal value encrypted in vault/secrets and replaces it with a secret:// reference.")}
            </DialogDescription>
          </DialogHeader>
          <FormRow label={tr("Secret name")}>
            <Input
              value={secretName}
              onChange={(event) => setSecretName(event.target.value)}
              placeholder="JIRA_TOKEN"
            />
          </FormRow>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setMoveSecretHold(null)}>
              {tr("Cancel")}
            </Button>
            <Button loading={busy === "move-secret"} onClick={() => void moveSecret()}>
              {tr("Create secret & replace")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function RemoteSettingsDialog({
  open,
  onOpenChange,
  currentUrl,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  currentUrl: string;
  onSaved: () => void;
}) {
  const { toast } = useToast();
  const [url, setUrl] = useState("");
  const [check, setCheck] = useState<SyncRemoteCheckResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    if (open) {
      setUrl("");
      setCheck(null);
      setError(null);
    }
  }, [open]);

  async function runCheck() {
    if (!url.trim()) {
      setError(tr("Remote URL is required"));
      return;
    }
    setBusy("check");
    setError(null);
    const res = await api<SyncRemoteCheckResponse>("/v1/sync/remote/check", {
      method: "POST",
      body: JSON.stringify({ url: url.trim() }),
    });
    setBusy(null);
    if (res.ok && res.data) {
      setCheck(res.data);
      if (!res.data.ok) setError(res.data.remote.detail ?? res.data.remote.error_code ?? tr("Remote check failed"));
    } else {
      setError(res.error?.message ?? tr("Remote check failed"));
    }
  }

  async function applyRemote() {
    setBusy("save");
    setError(null);
    const res = await api<{ ok: boolean; round?: { detail?: string } | null; status?: SyncStatusResponse }>(
      "/v1/sync/remote",
      {
        method: "PUT",
        body: JSON.stringify({ url: url.trim() }),
      },
    );
    setBusy(null);
    if (res.ok && res.data) {
      toast.success(tr("Remote updated"), { description: res.data.round?.detail });
      onOpenChange(false);
      onSaved();
    } else {
      setError(
        res.error
          ? `${res.error.message}${res.error.next_action ? ` — ${res.error.next_action}` : ""}`
          : tr("Remote update failed"),
      );
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>{tr("Remote settings")}</DialogTitle>
          <DialogDescription>
            {tr("Credentials are never stored in the URL; use SSH keys or git credential helper.")}
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label={tr("Current remote")}>
            <div className="mono-wrap break-all rounded-lg border border-border bg-surface-sunken px-2.5 py-2 text-xs">
              {currentUrl || tr("Not configured")}
            </div>
          </FormRow>
          <FormRow
            label={tr("New remote URL")}
            hint={tr("Use an empty private repo or the same vault's repo. Example: git@github.com:me/axrel-vault.git")}
          >
            <Input
              value={url}
              onChange={(event) => setUrl(event.target.value)}
              placeholder="git@github.com:me/axrel-vault.git"
              className="font-mono text-xs"
            />
          </FormRow>
          {check ? (
            <div className="rounded-lg border border-border bg-surface-sunken px-3 py-2 text-2xs text-text-muted">
              <div>{check.remote.display_url}</div>
              <div>
                {tr("reachable: {reachable} · auth: {auth} · repo: {repo}", {
                  reachable: String(check.remote.reachable),
                  auth: String(check.remote.auth_ok),
                  repo: check.remote.repo_kind ?? "?",
                })}{" "}
                {check.remote.branch ? tr("· branch {branch}", { branch: check.remote.branch }) : ""}
              </div>
            </div>
          ) : null}
          {error ? (
            <div className="rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger">
              {error}
            </div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Close")}
          </Button>
          <Button variant="outline" loading={busy === "check"} onClick={() => void runCheck()}>
            {tr("Check")}
          </Button>
          <Button loading={busy === "save"} disabled={!check?.ok} onClick={() => void applyRemote()}>
            <Check /> {tr("Use this remote")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
