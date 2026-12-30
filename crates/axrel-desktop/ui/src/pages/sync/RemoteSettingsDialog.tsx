import { useEffect, useState } from "react";
import { Check } from "lucide-react";
import { api } from "@/api";
import { FormRow } from "@/components/AppUi";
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
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";
import type { SyncRemoteCheckResponse, SyncStatusResponse } from "@/types";

export function RemoteSettingsDialog({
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
              onChange={(event) => {
                setUrl(event.target.value);
                setCheck(null);
                setError(null);
              }}
              placeholder="git@github.com:me/axrel-vault.git"
              className="font-mono text-xs"
            />
          </FormRow>
          {check ? (
            <div className="rounded-lg border border-border bg-surface-sunken px-3 py-2 text-2xs text-text-muted">
              <div>{check.remote.display_url}</div>
              <div>
                {tr("reachable: {reachable} · auth: {auth} · repo: {repo}", {
                  reachable: check.remote.reachable ? tr("Yes") : tr("No"),
                  auth: check.remote.auth_ok ? tr("Yes") : tr("No"),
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
