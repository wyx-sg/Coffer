import { useState } from "react";
import { ArrowDownToLine, ArrowUpFromLine, Copy, Database, GitBranch, HardDrive, Laptop, RefreshCw, Settings2 } from "lucide-react";
import { api } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  ConfirmDialog,
  DetailSection,
  EntityCard,
  EntityGrid,
  ErrorCallout,
  FormRow,
  PageHeader,
  PathLine,
  StatusPill,
} from "@/components/AppUi";
import { copyText, formatEpoch, formatNumber, useApi } from "@/lib/hooks";
import type { DbStatus, StatusSnapshot, VaultGitStatus } from "@/types";

interface SyncResponse {
  action: string;
  changed: boolean;
  detail: string;
}

export function SyncPage() {
  const { toast } = useToast();
  const git = useApi<VaultGitStatus>("/v1/vault/git");
  const db = useApi<DbStatus>("/v1/db/status");
  const status = useApi<StatusSnapshot>("/v1/status");
  const [remoteOpen, setRemoteOpen] = useState(false);
  const [remoteUrl, setRemoteUrl] = useState("");
  const [pullOpen, setPullOpen] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);

  const remote = git.data?.remote_url ?? "";
  const initialized = git.data?.initialized ?? false;
  const lastBackup = db.data?.backups?.[0];

  async function runVault(action: "push" | "pull") {
    setBusy(action);
    const res = await api<SyncResponse>(`/v1/vault/${action}`, { method: "POST", body: "{}" });
    setBusy(null);
    if (res.ok && res.data) {
      toast.success(`Vault ${action} complete`, { description: res.data.detail });
      await git.reload();
    } else {
      toast.error(res.error?.message ?? `Vault ${action} failed`, { description: res.error?.next_action });
    }
  }

  async function saveRemote() {
    setBusy("remote");
    const res = await api<VaultGitStatus>("/v1/vault/git/remote", {
      method: "POST",
      body: JSON.stringify({ remote_url: remoteUrl.trim() }),
    });
    setBusy(null);
    if (res.ok) {
      toast.success(remoteUrl.trim() ? "Vault remote saved" : "Vault remote cleared");
      setRemoteOpen(false);
      await git.reload();
    } else {
      toast.error(res.error?.message ?? "Remote update failed", { description: res.error?.next_action });
    }
  }

  async function backupNow() {
    setBusy("backup");
    const res = await api<{ path: string }>("/v1/db/backup", { method: "POST", body: "{}" });
    setBusy(null);
    if (res.ok) {
      toast.success("Backup created", { description: res.data?.path });
      await db.reload();
    } else toast.error(res.error?.message ?? "Backup failed", { description: res.error?.next_action });
  }

  const machineHome = status.data?.home_dir ?? "~/.coffer";
  const initCommand = remote ? `coffer vault init --from ${remote}` : "coffer vault init --from <git-url>";

  return (
    <div>
      <PageHeader
        title="Sync"
        subtitle="Multi-machine vault convergence through your own private Git repository."
        actions={
          <>
            <Button size="sm" variant="outline" onClick={() => { setRemoteUrl(remote); setRemoteOpen(true); }}>
              <Settings2 /> {remote ? "Change remote…" : "Set remote…"}
            </Button>
            <Button size="sm" variant="outline" loading={busy === "push"} disabled={!remote} onClick={() => void runVault("push")}>
              <ArrowUpFromLine /> Push
            </Button>
            <Button size="sm" loading={busy === "pull"} disabled={!remote} onClick={() => setPullOpen(true)}>
              <ArrowDownToLine /> Pull
            </Button>
          </>
        }
      />
      <ErrorCallout error={git.error ?? db.error} onRetry={() => void git.reload()} />

      <div className="mb-4 rounded-xl border border-border bg-surface-raised p-4 shadow-lifted">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex min-w-0 items-start gap-3">
            <span className="flex size-9 items-center justify-center rounded-xl border border-border-subtle bg-surface-sunken"><GitBranch className="size-4" /></span>
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-sm font-label">Vault Git backup</span>
                <StatusPill tone={remote ? "ok" : "warn"} label={remote ? "Remote configured" : "No remote"} />
                <StatusPill tone={initialized ? "ok" : "off"} label={initialized ? "Git initialized" : "Not initialized"} />
              </div>
              <div className="mt-1 break-all font-mono text-xs text-text-muted">
                {remote || "Set a private Git remote (SSH or HTTPS) to sync vault/ between machines."}
              </div>
              <div className="mt-1 text-2xs text-text-muted">
                Only the vault (knowledge, skills, instructions, providers, mcp.toml, http-tools, encrypted secrets) travels through Git.
                Machine-local settings (channels.toml, pairing, proxy tokens, runs.db, derived indexes) stay on each machine.
              </div>
            </div>
          </div>
        </div>
      </div>

      <DetailSection title="Machines & onboarding">
        <div className="grid gap-3 rounded-xl border border-border bg-surface-raised p-4 md:grid-cols-2">
          <div className="rounded-lg border border-border-subtle bg-surface-sunken/50 p-3">
            <div className="mb-1 flex items-center gap-2 text-xs font-label"><Laptop className="size-3.5" /> This machine</div>
            <PathLine value={machineHome} />
            <div className="mt-1 text-2xs text-text-muted">
              Daemon {status.data?.daemon_running ? "running" : "stopped"} · tier {status.data?.security_tier ?? "—"}
            </div>
          </div>
          <div className="rounded-lg border border-border-subtle bg-surface-sunken/50 p-3">
            <div className="mb-1 flex items-center gap-2 text-xs font-label"><HardDrive className="size-3.5" /> Join a new machine</div>
            <p className="text-2xs text-text-muted">
              Clone the vault with the CLI, then import your encrypted master-key backup separately — the key never enters Git.
            </p>
            <div className="mt-2 flex items-center gap-2">
              <code className="mono-wrap min-w-0 flex-1 truncate rounded bg-code px-2 py-1 text-2xs">{initCommand}</code>
              <Button size="sm" variant="outline" onClick={() => void copyText(initCommand).then((ok) => toast.success(ok ? "Command copied" : "Copy failed"))}><Copy /> Copy</Button>
            </div>
          </div>
        </div>
      </DetailSection>

      <DetailSection title="Conflict & safety model">
        <div className="grid gap-2 rounded-xl border border-border bg-surface-raised p-4 text-xs text-text-muted">
          <div>· Push commits the current vault snapshot, then pushes to the configured private remote; Pull only fast-forwards and stops on divergence.</div>
          <div>· Conflicts are never silently overwritten: resolve them in Git or with your editor/agent, then push.</div>
          <div>· Secrets are stored encrypted (`vault/secrets/*.enc`). The master key never leaves a machine; use `.cfk` backup + passphrase for another machine.</div>
          <div>· Machine-local config, channel pairing, proxy tokens, runs.db and derived indexes are excluded from sync by location.</div>
        </div>
      </DetailSection>

      <DetailSection title="Local database backups">
        <EntityGrid>
          <EntityCard
            icon={<Database className="size-4" />}
            title="runs.db"
            subtitle={db.data?.path ?? "~/.coffer/runs.db"}
            pill={<StatusPill tone={db.data?.exists ? "ok" : "off"} label={db.data?.exists ? `schema v${db.data.schema_version}` : "Missing"} />}
            rows={[
              { label: "Size", value: `${formatNumber((db.data?.size_bytes ?? 0) / 1024)} KB` },
              { label: "WAL", value: db.data?.wal_present ? "Present" : "No" },
              { label: "Backups", value: String(db.data?.backups?.length ?? 0) },
              { label: "Latest", value: lastBackup ? formatEpoch(lastBackup.created_at) : "None" },
            ]}
            footer={<Button size="sm" variant="outline" loading={busy === "backup"} onClick={() => void backupNow()}><RefreshCw /> Back up now</Button>}
          />
          <EntityCard
            icon={<Database className="size-4" />}
            title="Backup rotation"
            subtitle="Daily automatic backup (once per UTC day) · 7 kept"
            pill={<StatusPill tone="ok" label="Automatic" />}
            rows={[
              { label: "Directory", value: "~/.coffer/backups" },
              { label: "Retention", value: "7 snapshots" },
              { label: "Engine", value: "VACUUM INTO" },
              { label: "WAL safe", value: "Yes" },
            ]}
            disabled
          />
        </EntityGrid>
      </DetailSection>

      <Dialog open={remoteOpen} onOpenChange={setRemoteOpen}>
        <DialogContent className="max-w-[480px]">
          <DialogHeader><DialogTitle>Vault Git remote</DialogTitle></DialogHeader>
          <div className="grid gap-3">
            <FormRow label="Remote URL" hint="Leave empty to clear the remote. Example: git@github.com:me/coffer-vault.git">
              <Input value={remoteUrl} onChange={(e) => setRemoteUrl(e.target.value)} placeholder="git@github.com:me/coffer-vault.git" className="font-mono text-xs" />
            </FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setRemoteOpen(false)}>Cancel</Button>
            <Button loading={busy === "remote"} onClick={() => void saveRemote()}>Save remote</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={pullOpen}
        onOpenChange={setPullOpen}
        title="Pull vault updates?"
        description="Local changes will be fast-forward merged; divergence/conflicts stop the pull. Commit or push local work first if needed."
        confirmLabel="Pull"
        destructive={false}
        onConfirm={() => runVault("pull")}
      />
    </div>
  );
}
