import { useEffect, useState } from "react";
import { AlertTriangle, Copy, FileText, GitBranch, History, RotateCcw } from "lucide-react";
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
import { ConfirmDialog, DetailHeader, ErrorCallout, PageHeader, SearchField, StatusPill } from "@/components/AppUi";
import { copyText, formatBytes, formatEpoch, formatRelative, navigate, useApi, useQueryState } from "@/lib/hooks";
import { localizeSyncDetail } from "@/lib/sync";
import type { SyncDiffResponse, SyncHistoryDetailResponse, SyncHistoryResponse, SyncRestoreResponse } from "@/types";

export function SyncHistoryPage() {
  const [q, setQ] = useQueryState("q");
  const history = useApi<SyncHistoryResponse>(
    `/v1/sync/history?limit=100${q.trim() ? `&path=${encodeURIComponent(q.trim())}` : ""}`,
  );
  const entries = history.data?.entries ?? [];
  return (
    <div>
      <DetailHeader
        icon={<History className="size-4" />}
        title={tr("Sync history")}
        subtitle={tr("Synced commits from this vault (Git history is the source of truth).")}
        onBack={() => navigate("/sync")}
        actions={<SearchField value={q} onChange={setQ} placeholder={tr("Search files…")} />}
      />
      <ErrorCallout error={history.error} onRetry={() => void history.reload()} />
      <div className="list-panel">
        {entries.map((entry) => (
          <button
            key={entry.sha}
            type="button"
            onClick={() => navigate(`/sync/history/${entry.sha}`)}
            className="list-row flex w-full items-center gap-3 border-b border-border-subtle px-3.5 py-2.5 text-left text-xs last:border-0"
          >
            <span className="w-[86px] shrink-0 font-mono text-2xs text-text-subtle">
              {formatRelative(entry.timestamp)}
            </span>
            <span className="w-[130px] shrink-0 truncate text-2xs text-text-muted">
              {entry.machine ? entry.machine.slice(0, 14) : entry.actor || entry.author}
            </span>
            <span className="min-w-0 flex-1">
              <span className="flex flex-wrap items-center gap-1.5">
                <span className="truncate font-label">{localizeSyncDetail(entry.subject)}</span>
                {entry.exec_surface ? <StatusPill tone="warn" label={tr("exec surface")} /> : null}
                {entry.conflict_ids.length ? (
                  <StatusPill tone="info" label={tr("{count} conflict(s)", { count: entry.conflict_ids.length })} />
                ) : null}
              </span>
              <span className="mono-wrap mt-0.5 block truncate text-2xs text-text-subtle">
                {tr("{count} file(s)", { count: entry.files_changed })}
                {entry.sample_paths.length ? ` · ${entry.sample_paths.join(" · ")}` : ""}
              </span>
            </span>
            <span className="shrink-0 font-mono text-2xs text-text-subtle">{entry.short_sha}</span>
          </button>
        ))}
        {!history.loading && entries.length === 0 ? (
          <div className="px-3 py-8 text-center text-xs text-text-muted">
            {q ? tr('No commits match "{query}".', { query: q }) : tr("No synced commits yet.")}
          </div>
        ) : null}
      </div>
    </div>
  );
}

interface RestoreTarget {
  sha: string;
  paths?: string[];
  label: string;
}

export function SyncHistoryDetailPage({ sha }: { sha: string }) {
  const { toast } = useToast();
  const detail = useApi<SyncHistoryDetailResponse>(`/v1/sync/history/${encodeURIComponent(sha)}`);
  const [diffPath, setDiffPath] = useState<string | null>(null);
  const diff = useApi<SyncDiffResponse>(
    diffPath ? `/v1/sync/diff?sha=${encodeURIComponent(sha)}&path=${encodeURIComponent(diffPath)}` : null,
  );
  const [restoreTarget, setRestoreTarget] = useState<RestoreTarget | null>(null);
  const [preview, setPreview] = useState<SyncRestoreResponse | null>(null);
  const [previewError, setPreviewError] = useState<{
    error_code: string;
    message: string;
    next_action?: string;
  } | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [restoring, setRestoring] = useState(false);

  useEffect(() => {
    if (!restoreTarget) {
      setPreview(null);
      setPreviewError(null);
      return;
    }
    let cancelled = false;
    setPreviewLoading(true);
    setPreview(null);
    setPreviewError(null);
    api<SyncRestoreResponse>("/v1/sync/restore", {
      method: "POST",
      body: JSON.stringify({
        sha: restoreTarget.sha,
        paths: restoreTarget.paths ?? [],
        dry_run: true,
      }),
    })
      .then((res) => {
        if (cancelled) return;
        if (res.ok && res.data) setPreview(res.data);
        else setPreviewError(res.error ?? { error_code: "preview_failed", message: tr("Preview failed") });
      })
      .finally(() => {
        if (!cancelled) setPreviewLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [restoreTarget]);

  async function confirmRestore(): Promise<boolean> {
    if (!restoreTarget) return false;
    setRestoring(true);
    const res = await api<SyncRestoreResponse>("/v1/sync/restore", {
      method: "POST",
      body: JSON.stringify({
        sha: restoreTarget.sha,
        paths: restoreTarget.paths ?? [],
        dry_run: false,
      }),
    });
    setRestoring(false);
    if (res.ok && res.data) {
      toast.success(tr("Restore applied"), {
        description: res.data.round?.detail
          ? localizeSyncDetail(res.data.round.detail)
          : tr("{modified} modified · {added} added · {deleted} deleted", {
              modified: res.data.modified,
              added: res.data.added,
              deleted: res.data.deleted,
            }),
      });
      setRestoreTarget(null);
      navigate("/sync");
      return true;
    }
    toast.error(res.error?.message ?? tr("Restore failed"), { description: res.error?.next_action });
    return false;
  }

  const data = detail.data;
  const entry = data?.entry;
  const restorableBefore = data?.parent ?? null;

  return (
    <div>
      <DetailHeader
        icon={<GitBranch className="size-4" />}
        title={entry?.short_sha ?? sha}
        subtitle={localizeSyncDetail(entry?.subject) || tr("Commit details")}
        subtitleMono={false}
        pill={entry?.exec_surface ? <StatusPill tone="warn" label={tr("exec surface")} /> : null}
        onBack={() => navigate("/sync/history")}
        actions={
          <>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                void copyText(entry?.sha ?? sha).then((ok) =>
                  ok ? toast.success(tr("Commit copied")) : toast.error(tr("Copy failed")),
                )
              }
            >
              <Copy /> {tr("Copy SHA")}
            </Button>
            <Button
              size="sm"
              variant="outline"
              disabled={!restorableBefore}
              onClick={() =>
                restorableBefore
                  ? setRestoreTarget({
                      sha: restorableBefore,
                      label: tr("Restore vault to before this sync"),
                    })
                  : undefined
              }
            >
              <RotateCcw /> {tr("Restore vault to before this…")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={detail.error} onRetry={() => void detail.reload()} />

      {data && entry ? (
        <>
          <div className="panel mb-4 grid gap-x-6 gap-y-3 p-4 text-xs sm:grid-cols-2 lg:grid-cols-4">
            <div>
              <div className="text-[11px] text-text-subtle">{tr("Time")}</div>
              <div className="mt-0.5 font-medium">{formatEpoch(entry.timestamp)}</div>
            </div>
            <div>
              <div className="text-[11px] text-text-subtle">{tr("Author / Machine")}</div>
              <div className="mt-0.5 truncate font-medium">{entry.machine || entry.author}</div>
            </div>
            <div>
              <div className="text-[11px] text-text-subtle">{tr("Actor")}</div>
              <div className="mt-0.5 font-medium">{entry.actor ?? "—"}</div>
            </div>
            <div>
              <div className="text-[11px] text-text-subtle">{tr("Round")}</div>
              <div className="mt-0.5 truncate font-mono text-[11.5px]">{entry.round ?? "—"}</div>
            </div>
          </div>
          {entry.exec_surface ? (
            <div className="mb-4 flex items-start gap-2 rounded-xl border border-warning/40 bg-warning-soft p-3 text-xs text-warning">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <div>
                {tr(
                  "This commit changes executable surface (MCP config, HTTP tools or skill scripts). Review the file changes before trusting them.",
                )}
              </div>
            </div>
          ) : null}
          <div className="mb-2 text-[12px] font-label text-text-muted">
            {tr("Files · {count}", { count: data.files.length })}
          </div>
          <div className="list-panel">
            {data.files.map((file) => (
              <div
                key={file.path}
                className="list-row flex flex-wrap items-center gap-2 border-b border-border-subtle px-3.5 py-2.5 text-xs last:border-0"
              >
                <span className="w-5 shrink-0 font-mono font-bold text-text-muted">{file.status.slice(0, 1)}</span>
                <FileText className="size-3.5 shrink-0 text-text-subtle" />
                <span className="mono-wrap min-w-0 flex-1 truncate">{file.path}</span>
                {file.binary ? <StatusPill tone="off" label={tr("binary")} /> : null}
                {file.exec_flags.map((flag) => (
                  <StatusPill key={flag} tone="warn" label={flag} />
                ))}
                <Button size="sm" variant="ghost" onClick={() => setDiffPath(file.path)}>
                  {tr("View diff")}
                </Button>
                {file.status.slice(0, 1) !== "D" ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() =>
                      setRestoreTarget({
                        sha: entry.sha,
                        paths: [file.path],
                        label: tr("Restore {path} from this version", { path: file.path }),
                      })
                    }
                  >
                    {tr("Restore this version")}
                  </Button>
                ) : null}
              </div>
            ))}
            {data.files.length === 0 ? (
              <div className="px-3 py-5 text-center text-xs text-text-muted">
                {tr("No files changed in this commit.")}
              </div>
            ) : null}
          </div>
        </>
      ) : null}

      <Dialog
        open={!!diffPath}
        onOpenChange={(open) => {
          if (!open) setDiffPath(null);
        }}
      >
        <DialogContent className="max-h-[82vh] max-w-[760px] overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{diffPath ?? tr("Diff")}</DialogTitle>
            <DialogDescription>
              {tr("Read-only diff from commit {sha}.", { sha: entry?.short_sha ?? sha })}
            </DialogDescription>
          </DialogHeader>
          <ErrorCallout error={diff.error} onRetry={() => void diff.reload()} />
          {diff.data ? (
            diff.data.binary ? (
              <div className="rounded-lg border border-border bg-surface-sunken p-3 text-xs text-text-muted">
                {tr("Binary file ({size}); diff preview is hidden.", {
                  size: formatBytes(diff.data.size_bytes),
                })}
              </div>
            ) : diff.data.truncated ? (
              <div className="rounded-lg border border-border bg-surface-sunken p-3 text-xs text-text-muted">
                {tr("File is too large for inline diff ({size}). Inspect it in your editor.", {
                  size: formatBytes(diff.data.size_bytes),
                })}
              </div>
            ) : (
              <pre className="mono-wrap max-h-[55vh] overflow-auto whitespace-pre-wrap rounded-lg border border-border bg-surface-sunken p-3 text-2xs">
                {diff.data.diff || tr("(no textual diff)")}
              </pre>
            )
          ) : (
            <div className="text-xs text-text-muted">{tr("Loading diff…")}</div>
          )}
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDiffPath(null)}>
              {tr("Close")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={!!restoreTarget}
        onOpenChange={(open) => {
          if (!open) setRestoreTarget(null);
        }}
        title={restoreTarget?.label ?? tr("Restore")}
        description={tr("Creates a new forward commit (history is never rewritten) and syncs it like a normal change.")}
        confirmLabel={restoring ? tr("Restoring…") : tr("Restore and sync")}
        confirmDisabled={previewLoading || Boolean(previewError) || restoring}
        onConfirm={confirmRestore}
      >
        <div className="grid gap-2 text-xs">
          <ErrorCallout error={previewError} />
          {previewLoading ? <div className="text-text-muted">{tr("Computing preview…")}</div> : null}
          {preview ? (
            <>
              <div className="grid grid-cols-3 gap-2">
                <div className="rounded-lg bg-surface-sunken px-2 py-1.5">
                  <div className="text-2xs text-text-subtle">{tr("Modified")}</div>
                  <div className="font-mono">{preview.modified}</div>
                </div>
                <div className="rounded-lg bg-surface-sunken px-2 py-1.5">
                  <div className="text-2xs text-text-subtle">{tr("Added")}</div>
                  <div className="font-mono">{preview.added}</div>
                </div>
                <div className="rounded-lg bg-surface-sunken px-2 py-1.5">
                  <div className="text-2xs text-text-subtle">{tr("Deleted")}</div>
                  <div className="font-mono">{preview.deleted}</div>
                </div>
              </div>
              {preview.paths.length ? (
                <div className="mono-wrap max-h-[160px] overflow-auto rounded-lg border border-border bg-surface-sunken p-2 text-2xs text-text-muted">
                  {preview.paths.slice(0, 20).map((path) => (
                    <div key={path}>{path}</div>
                  ))}
                  {preview.paths.length > 20 ? (
                    <div>{tr("+{count} more…", { count: preview.paths.length - 20 })}</div>
                  ) : null}
                </div>
              ) : (
                <div className="text-text-muted">{tr("No file changes for this selection.")}</div>
              )}
            </>
          ) : null}
        </div>
      </ConfirmDialog>
    </div>
  );
}
