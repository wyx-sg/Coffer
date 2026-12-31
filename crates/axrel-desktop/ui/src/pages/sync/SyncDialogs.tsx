import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";
import { copyText, formatBytes } from "@/lib/hooks";
import type { SyncExcludedFile } from "@/types";
import { Copy } from "lucide-react";

export function PauseSyncDialog({
  open,
  onOpenChange,
  busy,
  onPause,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  busy: boolean;
  onPause: (body: Record<string, unknown>) => Promise<void> | void;
}) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[440px]">
        <DialogHeader>
          <DialogTitle>{tr("Pause auto sync")}</DialogTitle>
          <DialogDescription>{tr("Manual Sync now still works while paused.")}</DialogDescription>
        </DialogHeader>
        <div className="grid gap-2">
          <Button variant="outline" loading={busy} onClick={() => void onPause({ for_seconds: 3600 })}>
            {tr("Pause for 1 hour")}
          </Button>
          <Button
            variant="outline"
            loading={busy}
            onClick={() => {
              const now = new Date();
              const next = new Date(now.getFullYear(), now.getMonth(), now.getDate() + 1, 9, 0, 0).getTime();
              void onPause({ until: Math.floor(next / 1000) });
            }}
          >
            {tr("Pause until tomorrow")}
          </Button>
          <Button variant="outline" loading={busy} onClick={() => void onPause({})}>
            {tr("Pause until I resume")}
          </Button>
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function NotSyncedFilesDialog({
  open,
  onOpenChange,
  files,
  busy,
  onAction,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  files: SyncExcludedFile[];
  busy: string | null;
  onAction: (path: string, action: "allow_large" | "keep_local") => Promise<void> | void;
}) {
  const { toast } = useToast();
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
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
          {files.map((file) => (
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
                  onClick={() => void onAction(file.path, "allow_large")}
                >
                  {tr("Sync anyway")}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  loading={busy === `excluded:${file.path}:keep_local`}
                  onClick={() => void onAction(file.path, "keep_local")}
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
              void copyText(files.map((f) => f.path).join("\n")).then((ok) =>
                ok ? toast.success(tr("Paths copied")) : toast.error(tr("Copy failed")),
              )
            }
          >
            <Copy /> {tr("Copy paths")}
          </Button>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Close")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
