import { useEffect, useState } from "react";
import { AlertTriangle, ArrowLeft, Copy, Edit3, FileText, RefreshCw, ShieldAlert } from "lucide-react";
import { api } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { ConfirmDialog, DetailHeader, ErrorCallout, PathLine, StatusPill } from "@/components/AppUi";
import { copyText, formatBytes, formatEpoch, navigate, useApi } from "@/lib/hooks";
import { openVaultRel } from "@/lib/sync";
import type { SyncConflictDetailResponse, SyncStatusResponse } from "@/types";

export function SyncConflictPage({ id }: { id: string }) {
  const { toast } = useToast();
  const detail = useApi<SyncConflictDetailResponse>(`/v1/sync/conflicts/${encodeURIComponent(id)}`);
  const status = useApi<SyncStatusResponse>("/v1/sync/status");
  const [busy, setBusy] = useState<string | null>(null);
  const [showBase, setShowBase] = useState(false);
  const [otherConfirm, setOtherConfirm] = useState(false);
  const [deleteConfirm, setDeleteConfirm] = useState(false);
  const [exported, setExported] = useState<{ path: string; target_path: string } | null>(null);

  const data = detail.data;
  const conflict = data?.conflict;

  useEffect(() => {
    if (detail.error?.error_code === "conflict_not_found") return;
  }, [detail.error]);

  async function undoOther() {
    const res = await api(`/v1/sync/conflicts/${encodeURIComponent(id)}/undo`, {
      method: "POST",
      body: "{}",
    });
    if (res.ok) {
      toast.success("Restored the current version", {
        description: "The conflict record is open again for review.",
      });
      navigate(`/sync/conflicts/${encodeURIComponent(id)}`);
    } else {
      toast.error(res.error?.message ?? "Undo failed", { description: res.error?.next_action });
    }
  }

  async function resolve(choice: string) {
    setBusy(choice);
    const res = await api(`/v1/sync/conflicts/${encodeURIComponent(id)}/resolve`, {
      method: "POST",
      body: JSON.stringify({ choice, expected_head: status.data?.head ?? null }),
    });
    setBusy(null);
    if (res.ok) {
      if (choice === "other") {
        toast.success("Used other version", { undo: () => void undoOther() });
      } else {
        toast.success(
          choice === "keep"
            ? "Kept current version"
            : choice === "delete"
              ? "File deleted"
              : "Marked resolved",
        );
      }
      navigate("/sync");
    } else {
      toast.error(res.error?.message ?? "Resolve failed", { description: res.error?.next_action });
    }
  }

  async function exportOther() {
    setBusy("export");
    const res = await api<{ path: string; target_path: string }>(
      `/v1/sync/conflicts/${encodeURIComponent(id)}/export`,
      { method: "POST", body: "{}" },
    );
    setBusy(null);
    if (res.ok && res.data) {
      setExported(res.data);
      toast.success("Other version exported", { description: "Path copied — open both files in your editor." });
      await copyText(res.data.path);
    } else {
      toast.error(res.error?.message ?? "Export failed", { description: res.error?.next_action });
    }
  }

  if (detail.error?.error_code === "conflict_not_found") {
    return (
      <div>
        <DetailHeader
          icon={<ShieldAlert className="size-4" />}
          title="Conflict resolved"
          subtitle={`Conflict ${id} was already resolved or removed`}
          onBack={() => navigate("/sync")}
        />
        <div className="rounded-xl border border-dashed border-border p-8 text-center text-xs text-text-muted">
          Resolved on another machine or by a previous action. The Sync page shows the latest state.
          <div className="mt-3">
            <Button size="sm" onClick={() => navigate("/sync")}>
              Back to Sync
            </Button>
          </div>
        </div>
      </div>
    );
  }

  const isEditDelete = conflict?.kind === "edit_vs_delete";
  const isSecret = conflict?.path.startsWith("secrets/") || conflict?.path.endsWith(".enc");
  const isBinary = data?.binary || isSecret || conflict?.kind === "binary";
  const promptText = conflict
    ? `Two machines changed \`${conflict.path}\` since they last synced. The current file keeps the temporarily-newer version; the other version is saved as Git blob \`${conflict.other.blob}\` (commit \`${conflict.other.commit}\`). Inspect both versions, merge any desired changes into the current file, do not run git commands or touch \`secrets/\`, then mark the conflict resolved in Coffer Sync.`
    : "";

  return (
    <div>
      <DetailHeader
        icon={<AlertTriangle className="size-4" />}
        title={conflict?.path ?? id}
        subtitle={`Conflict · ${conflict?.kind ?? "…"}`}
        pill={<StatusPill tone="warn" label="Conflict" />}
        onBack={() => navigate("/sync")}
        actions={
          conflict ? (
            <>
              {!isSecret ? (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() =>
                    void openVaultRel(`/${conflict.path}`).then((res) => {
                      if (!res.ok) toast.error(res.error?.message ?? "Could not open file");
                    })
                  }
                >
                  <FileText /> Open current
                </Button>
              ) : null}
              {!isBinary && !isSecret ? (
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() => void copyText(promptText).then((ok) => toast.success(ok ? "Prompt copied" : "Copy failed"))}
                >
                  <Copy /> Copy prompt for agent
                </Button>
              ) : null}
            </>
          ) : null
        }
      />
      <ErrorCallout error={detail.error ?? status.error} onRetry={() => void detail.reload()} />

      {data && conflict ? (
        <>
          <div className="mb-4 grid gap-3 rounded-xl border border-border bg-surface-raised p-4 text-xs shadow-lifted md:grid-cols-2">
            <div>
              <div className="flex items-center gap-1.5 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
                Kept for now
              </div>
              <div className="mt-1 text-text">
                {conflict.kept.machine || "this Mac"} · {formatEpoch(conflict.kept.at)}
                {conflict.kept.deleted ? " · deleted" : ""}
              </div>
              <div className="mt-1 text-2xs text-text-muted">
                Both machines changed this file since they last synced.
              </div>
            </div>
            <div>
              <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">Other version</div>
              <div className="mt-1 text-text">
                {conflict.other.machine || "this Mac"} · {formatEpoch(conflict.other.at)}
                {conflict.other.deleted ? " · deleted" : ""}
              </div>
              <div className="mt-1 text-2xs text-text-muted">
                {conflict.other.deleted
                  ? "That side deleted the file; the modified version was kept."
                  : `Saved blob ${conflict.other.blob.slice(0, 12)}… in commit ${conflict.other.commit.slice(0, 10)}…`}
              </div>
            </div>
          </div>

          {isBinary ? (
            <div className="mb-4 rounded-xl border border-border bg-surface-raised p-4 text-xs text-text-muted">
              <div className="mb-1 flex items-center gap-1.5 font-label text-text">
                <ShieldAlert className="size-3.5" /> Binary or encrypted content
              </div>
              <div>
                Diff previews are hidden for binary and encrypted files. Current: {formatBytes(data.size_current)}
                {conflict.other.deleted ? " · Other: deleted" : ` · Other: ${formatBytes(data.size_other)}`}.
              </div>
            </div>
          ) : (
            <>
              <div className="mb-2 flex items-center justify-between">
                <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">Comparison</div>
                <label className="flex items-center gap-1.5 text-2xs text-text-muted">
                  <input type="checkbox" checked={showBase} onChange={(event) => setShowBase(event.target.checked)} />
                  Show base
                </label>
              </div>
              <div className="mb-4 grid gap-3 lg:grid-cols-2">
                <div className="min-w-0 rounded-xl border border-border bg-surface-raised">
                  <div className="border-b border-border-subtle px-3 py-1.5 text-2xs font-label text-text-muted">
                    Current ({conflict.kept.machine || "this Mac"})
                  </div>
                  <pre className="mono-wrap max-h-[55vh] overflow-auto whitespace-pre-wrap p-3 text-2xs text-text">
                    {data.current_text ?? "(preview unavailable)"}
                  </pre>
                </div>
                <div className="min-w-0 rounded-xl border border-border bg-surface-raised">
                  <div className="border-b border-border-subtle px-3 py-1.5 text-2xs font-label text-text-muted">
                    Other ({conflict.other.machine || "this Mac"}){conflict.other.deleted ? " · deleted" : ""}
                  </div>
                  <pre className="mono-wrap max-h-[55vh] overflow-auto whitespace-pre-wrap p-3 text-2xs text-text">
                    {conflict.other.deleted ? "(this side deleted the file)" : data.other_text ?? "(preview unavailable)"}
                  </pre>
                </div>
              </div>
              {showBase ? (
                <div className="mb-4 min-w-0 rounded-xl border border-border bg-surface-raised">
                  <div className="border-b border-border-subtle px-3 py-1.5 text-2xs font-label text-text-muted">Base</div>
                  <pre className="mono-wrap max-h-[35vh] overflow-auto whitespace-pre-wrap p-3 text-2xs text-text-muted">
                    {data.base_text ?? "(no base version)"}
                  </pre>
                </div>
              ) : null}
            </>
          )}

          {exported ? (
            <div className="mb-4 grid gap-1.5 rounded-xl border border-border bg-surface-raised p-3 text-xs">
              <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">Exported other version</div>
              <PathLine value={exported.path} />
              <div className="text-2xs text-text-muted">
                Target file: <span className="mono-wrap">{exported.target_path}</span>. Edit the target, then choose Mark
                resolved below.
              </div>
            </div>
          ) : null}

          <div className="flex flex-wrap items-center gap-2 rounded-xl border border-border bg-surface-raised p-3">
            {isEditDelete ? (
              <>
                <Button variant="outline" loading={busy === "keep"} onClick={() => void resolve("keep")}>
                  Keep
                </Button>
                <Button variant="danger" onClick={() => setDeleteConfirm(true)}>
                  Delete everywhere
                </Button>
              </>
            ) : (
              <>
                <Button variant="outline" loading={busy === "keep"} onClick={() => void resolve("keep")}>
                  Keep current
                </Button>
                <Button variant="outline" loading={busy === "other"} onClick={() => setOtherConfirm(true)}>
                  Use other version
                </Button>
                {!isBinary ? (
                  <>
                    <Button variant="outline" loading={busy === "export"} onClick={() => void exportOther()}>
                      <Edit3 /> Merge in editor
                    </Button>
                    <Button variant="outline" loading={busy === "edited"} onClick={() => void resolve("edited")}>
                      <RefreshCw /> Mark resolved
                    </Button>
                  </>
                ) : null}
              </>
            )}
          </div>

          <ConfirmDialog
            open={otherConfirm}
            onOpenChange={setOtherConfirm}
            title="Use the other version?"
            description={
              isBinary
                ? "Replaces the current binary/encrypted file with the other side's version. This can be recovered from Git history."
                : "Replaces the current file with the other side's version. The current version remains in Git history."
            }
            confirmLabel="Use other version"
            destructive={false}
            onConfirm={() => void resolve("other")}
          />
          <ConfirmDialog
            open={deleteConfirm}
            onOpenChange={setDeleteConfirm}
            title={`Delete ${conflict.path} everywhere?`}
            description="Removes the file and closes the edit-vs-delete conflict. The deletion syncs on the next round."
            confirmLabel="Delete everywhere"
            onConfirm={() => void resolve("delete")}
          />
        </>
      ) : null}
    </div>
  );
}

export function SyncConflictBackLink() {
  return (
    <Button size="sm" variant="ghost" onClick={() => navigate("/sync")}>
      <ArrowLeft /> Sync
    </Button>
  );
}
