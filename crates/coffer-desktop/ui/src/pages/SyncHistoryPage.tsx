import { useEffect, useState } from "react";
import { AlertTriangle, Copy, FileText, GitBranch, History, RotateCcw } from "lucide-react";
import { api } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import {
  ConfirmDialog,
  DetailHeader,
  ErrorCallout,
  PageHeader,
  SearchField,
  StatusPill,
} from "@/components/AppUi";
import { copyText, formatBytes, formatEpoch, formatRelative, navigate, useApi, useQueryState } from "@/lib/hooks";
import type {
  SyncDiffResponse,
  SyncHistoryDetailResponse,
  SyncHistoryResponse,
  SyncRestoreResponse,
} from "@/types";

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
        title="Sync history"
        subtitle="Synced commits from this vault (Git history is the source of truth)."
        onBack={() => navigate("/sync")}
        actions={<SearchField value={q} onChange={setQ} placeholder="Search files…" />}
      />
      <ErrorCallout error={history.error} onRetry={() => void history.reload()} />
      <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
        {entries.map((entry) => (
          <button
            key={entry.sha}
            type="button"
            onClick={() => navigate(`/sync/history/${entry.sha}`)}
            className="flex w-full items-center gap-3 border-b border-border-subtle px-3 py-2.5 text-left text-xs last:border-0 hover:bg-surface-hover"
          >
            <span className="w-[86px] shrink-0 font-mono text-2xs text-text-subtle">{formatRelative(entry.timestamp)}</span>
            <span className="w-[130px] shrink-0 truncate text-2xs text-text-muted">
              {entry.machine ? entry.machine.slice(0, 14) : entry.actor || entry.author}
            </span>
            <span className="min-w-0 flex-1">
              <span className="flex flex-wrap items-center gap-1.5">
                <span className="truncate font-label">{entry.subject}</span>
                {entry.exec_surface ? <StatusPill tone="warn" label="exec surface" /> : null}
                {entry.conflict_ids.length ? (
                  <StatusPill tone="info" label={`${entry.conflict_ids.length} conflict(s)`} />
                ) : null}
              </span>
              <span className="mono-wrap mt-0.5 block truncate text-2xs text-text-subtle">
                {entry.files_changed} file(s){entry.sample_paths.length ? ` · ${entry.sample_paths.join(" · ")}` : ""}
              </span>
            </span>
            <span className="shrink-0 font-mono text-2xs text-text-subtle">{entry.short_sha}</span>
          </button>
        ))}
        {!history.loading && entries.length === 0 ? (
          <div className="px-3 py-8 text-center text-xs text-text-muted">
            {q ? `No commits match "${q}".` : "No synced commits yet."}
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
  const [previewError, setPreviewError] = useState<{ error_code: string; message: string; next_action?: string } | null>(null);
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
        else setPreviewError(res.error ?? { error_code: "preview_failed", message: "Preview failed" });
      })
      .finally(() => {
        if (!cancelled) setPreviewLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [restoreTarget]);

  async function confirmRestore() {
    if (!restoreTarget) return;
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
      toast.success("Restore applied", {
        description: res.data.round?.detail ?? `${res.data.modified} modified · ${res.data.added} added · ${res.data.deleted} deleted`,
      });
      setRestoreTarget(null);
      navigate("/sync");
    } else {
      toast.error(res.error?.message ?? "Restore failed", { description: res.error?.next_action });
    }
  }

  const data = detail.data;
  const entry = data?.entry;
  const restorableBefore = data?.parent ?? null;

  return (
    <div>
      <DetailHeader
        icon={<GitBranch className="size-4" />}
        title={entry?.short_sha ?? sha}
        subtitle={entry?.subject ?? "Commit details"}
        pill={entry?.exec_surface ? <StatusPill tone="warn" label="exec surface" /> : null}
        onBack={() => navigate("/sync/history")}
        actions={
          <>
            <Button
              size="sm"
              variant="outline"
              onClick={() => void copyText(entry?.sha ?? sha).then((ok) => toast.success(ok ? "Commit copied" : "Copy failed"))}
            >
              <Copy /> Copy SHA
            </Button>
            <Button
              size="sm"
              variant="outline"
              disabled={!restorableBefore}
              onClick={() =>
                restorableBefore
                  ? setRestoreTarget({
                      sha: restorableBefore,
                      label: "Restore vault to before this sync",
                    })
                  : undefined
              }
            >
              <RotateCcw /> Restore vault to before this…
            </Button>
          </>
        }
      />
      <ErrorCallout error={detail.error} onRetry={() => void detail.reload()} />

      {data && entry ? (
        <>
          <div className="mb-4 grid gap-2 rounded-xl border border-border bg-surface-raised p-4 text-xs sm:grid-cols-2 lg:grid-cols-4">
            <div>
              <div className="text-2xs text-text-subtle">Time</div>
              <div>{formatEpoch(entry.timestamp)}</div>
            </div>
            <div>
              <div className="text-2xs text-text-subtle">Author / Machine</div>
              <div className="truncate">{entry.machine || entry.author}</div>
            </div>
            <div>
              <div className="text-2xs text-text-subtle">Actor</div>
              <div>{entry.actor ?? "—"}</div>
            </div>
            <div>
              <div className="text-2xs text-text-subtle">Round</div>
              <div className="truncate font-mono">{entry.round ?? "—"}</div>
            </div>
          </div>
          {entry.exec_surface ? (
            <div className="mb-4 flex items-start gap-2 rounded-xl border border-warning/40 bg-warning-soft p-3 text-xs text-warning">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0" />
              <div>
                This commit changes executable surface (MCP config, HTTP tools or skill scripts). Review the file
                changes before trusting them.
              </div>
            </div>
          ) : null}
          <div className="mb-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
            Files · {data.files.length}
          </div>
          <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
            {data.files.map((file) => (
              <div
                key={file.path}
                className="flex flex-wrap items-center gap-2 border-b border-border-subtle px-3 py-2 text-xs last:border-0"
              >
                <span className="w-5 shrink-0 font-mono font-bold text-text-muted">{file.status.slice(0, 1)}</span>
                <FileText className="size-3.5 shrink-0 text-text-subtle" />
                <span className="mono-wrap min-w-0 flex-1 truncate">{file.path}</span>
                {file.binary ? <StatusPill tone="off" label="binary" /> : null}
                {file.exec_flags.map((flag) => (
                  <StatusPill key={flag} tone="warn" label={flag} />
                ))}
                <Button size="sm" variant="ghost" onClick={() => setDiffPath(file.path)}>
                  View diff
                </Button>
                {file.status.slice(0, 1) !== "D" ? (
                  <Button
                    size="sm"
                    variant="ghost"
                    onClick={() =>
                      setRestoreTarget({
                        sha: entry.sha,
                        paths: [file.path],
                        label: `Restore ${file.path} from this version`,
                      })
                    }
                  >
                    Restore this version
                  </Button>
                ) : null}
              </div>
            ))}
            {data.files.length === 0 ? (
              <div className="px-3 py-5 text-center text-xs text-text-muted">No files changed in this commit.</div>
            ) : null}
          </div>
        </>
      ) : null}

      <Dialog open={!!diffPath} onOpenChange={(open) => { if (!open) setDiffPath(null); }}>
        <DialogContent className="max-h-[82vh] max-w-[760px] overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{diffPath ?? "Diff"}</DialogTitle>
            <DialogDescription>Read-only diff from commit {entry?.short_sha ?? sha}.</DialogDescription>
          </DialogHeader>
          <ErrorCallout error={diff.error} onRetry={() => void diff.reload()} />
          {diff.data ? (
            diff.data.binary ? (
              <div className="rounded-lg border border-border bg-surface-sunken p-3 text-xs text-text-muted">
                Binary file ({formatBytes(diff.data.size_bytes)}); diff preview is hidden.
              </div>
            ) : diff.data.truncated ? (
              <div className="rounded-lg border border-border bg-surface-sunken p-3 text-xs text-text-muted">
                File is too large for inline diff ({formatBytes(diff.data.size_bytes)}). Inspect it in your editor.
              </div>
            ) : (
              <pre className="mono-wrap max-h-[55vh] overflow-auto whitespace-pre-wrap rounded-lg border border-border bg-surface-sunken p-3 text-2xs">
                {diff.data.diff || "(no textual diff)"}
              </pre>
            )
          ) : (
            <div className="text-xs text-text-muted">Loading diff…</div>
          )}
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDiffPath(null)}>
              Close
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={!!restoreTarget}
        onOpenChange={(open) => {
          if (!open) setRestoreTarget(null);
        }}
        title={restoreTarget?.label ?? "Restore"}
        description="Creates a new forward commit (history is never rewritten) and syncs it like a normal change. L2 confirmation."
        confirmLabel={restoring ? "Restoring…" : "Restore and sync"}
        onConfirm={() => void confirmRestore()}
      >
        <div className="grid gap-2 text-xs">
          <ErrorCallout error={previewError} />
          {previewLoading ? <div className="text-text-muted">Computing preview…</div> : null}
          {preview ? (
            <>
              <div className="grid grid-cols-3 gap-2">
                <div className="rounded-lg bg-surface-sunken px-2 py-1.5">
                  <div className="text-2xs text-text-subtle">Modified</div>
                  <div className="font-mono">{preview.modified}</div>
                </div>
                <div className="rounded-lg bg-surface-sunken px-2 py-1.5">
                  <div className="text-2xs text-text-subtle">Added</div>
                  <div className="font-mono">{preview.added}</div>
                </div>
                <div className="rounded-lg bg-surface-sunken px-2 py-1.5">
                  <div className="text-2xs text-text-subtle">Deleted</div>
                  <div className="font-mono">{preview.deleted}</div>
                </div>
              </div>
              {preview.paths.length ? (
                <div className="mono-wrap max-h-[160px] overflow-auto rounded-lg border border-border bg-surface-sunken p-2 text-2xs text-text-muted">
                  {preview.paths.slice(0, 20).map((path) => (
                    <div key={path}>{path}</div>
                  ))}
                  {preview.paths.length > 20 ? <div>+{preview.paths.length - 20} more…</div> : null}
                </div>
              ) : (
                <div className="text-text-muted">No file changes for this selection.</div>
              )}
            </>
          ) : null}
        </div>
      </ConfirmDialog>
    </div>
  );
}
