import { useState } from "react";
import { Check, CloudDownload, CloudUpload, Copy, Info, RefreshCw, ShieldAlert } from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { DetailHeader, ErrorCallout, FormRow, StatusPill } from "@/components/AppUi";
import { copyText, useHashLocation, navigate } from "@/lib/hooks";
import { localizeSyncDetail } from "@/lib/sync";
import { localizeDaemonText } from "@/lib/api/errors";
import type {
  SyncJoinPreviewResponse,
  SyncJoinResponse,
  SyncRemoteCheckResponse,
  SyncRunResponse,
  SyncSetRemoteResponse,
} from "@/types";

type Intent = "start" | "join";
type Step = "choose" | "remote" | "preview" | "done";

function repoKindLabel(kind?: string | null): string {
  switch (kind) {
    case "empty":
      return tr("Empty repository");
    case "axrel_vault":
      return tr("Axrel vault");
    case "same_vault":
      return tr("Same vault");
    case "other_vault":
      return tr("Different Axrel vault");
    case "v1_repo":
      return tr("v1 Axrel sync repository");
    case "not_axrel":
      return tr("Not an Axrel vault");
    default:
      return kind ?? tr("Unknown");
  }
}

function plaintextNote() {
  return (
    <div className="flex items-start gap-2 rounded-xl border border-border bg-surface-raised/60 p-3 text-2xs text-text-muted">
      <Info className="mt-0.5 size-3.5 shrink-0 text-text-subtle" />
      <div>
        {tr(
          "Your files are stored as plain text in that repository, except secrets (encrypted). Files larger than 10 MB are skipped by default. Machine-local settings (channels.toml, pairing, proxy tokens, runs.db) never sync.",
        )}
      </div>
    </div>
  );
}

export function SyncSetupPage() {
  const { toast } = useToast();
  const { search } = useHashLocation();
  const mode = search.get("mode");
  const [intent, setIntent] = useState<Intent | null>(mode === "start" || mode === "join" ? mode : null);
  const [step, setStep] = useState<Step>(mode === "start" || mode === "join" ? "remote" : "choose");
  const [url, setUrl] = useState("");
  const [checkResult, setCheckResult] = useState<SyncRemoteCheckResponse | null>(null);
  const [error, setError] = useState<{ error_code: string; message: string; next_action?: string } | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [preview, setPreview] = useState<SyncJoinPreviewResponse | null>(null);
  const [defaultChoice, setDefaultChoice] = useState<"synced" | "local">("synced");
  const [startResult, setStartResult] = useState<SyncSetRemoteResponse | null>(null);
  const [joinResult, setJoinResult] = useState<SyncJoinResponse | null>(null);

  function chooseIntent(next: Intent) {
    setIntent(next);
    setCheckResult(null);
    setError(null);
    setPreview(null);
    setStartResult(null);
    setJoinResult(null);
    setStep("remote");
  }

  async function checkRemote() {
    if (!url.trim()) {
      setError({ error_code: "invalid_remote_url", message: tr("Remote URL is required") });
      return;
    }
    setBusy("check");
    setError(null);
    setCheckResult(null);
    const res = await api<SyncRemoteCheckResponse>("/v1/sync/remote/check", {
      method: "POST",
      body: JSON.stringify({ url: url.trim() }),
    });
    setBusy(null);
    if (res.ok && res.data) {
      setCheckResult(res.data);
      if (!res.data.ok) {
        setError({
          error_code: res.data.remote.error_code ?? "sync_remote_unreachable",
          message: localizeDaemonText(res.data.remote.detail) || tr("Remote check failed"),
          next_action: res.data.remote.next_action ?? undefined,
        });
      }
    } else {
      setError(res.error ?? { error_code: "check_failed", message: tr("Remote check failed") });
    }
  }

  const kind = checkResult?.remote.repo_kind ?? null;
  const startAllowed = checkResult?.ok && (kind === "empty" || kind === "same_vault");
  const joinAllowed = checkResult?.ok && (kind === "axrel_vault" || kind === "same_vault");

  async function startSync() {
    setBusy("start");
    setError(null);
    const res = await api<SyncSetRemoteResponse>("/v1/sync/remote", {
      method: "PUT",
      body: JSON.stringify({ url: url.trim() }),
    });
    setBusy(null);
    if (res.ok && res.data) {
      setStartResult(res.data);
      if (!res.data.ok) {
        const round = res.data.round;
        setError({
          error_code: round?.error_code ?? "sync_failed",
          message: round?.detail ? localizeSyncDetail(round.detail) : tr("Initial sync failed"),
          next_action: tr("Check the remote URL and credentials, then retry from Sync"),
        });
        return;
      }
      setStep("done");
    } else {
      setError(res.error ?? { error_code: "remote_failed", message: tr("Could not set remote") });
    }
  }

  async function previewJoin() {
    setBusy("preview");
    setError(null);
    const res = await api<SyncJoinPreviewResponse>("/v1/sync/join/preview", {
      method: "POST",
      body: JSON.stringify({ url: url.trim() }),
    });
    setBusy(null);
    if (res.ok && res.data) {
      setPreview(res.data);
      setStep("preview");
    } else {
      setError(res.error ?? { error_code: "join_preview_failed", message: tr("Join preview failed") });
    }
  }

  async function joinVault() {
    if (!preview) return;
    setBusy("join");
    setError(null);
    const res = await api<SyncJoinResponse>("/v1/sync/join", {
      method: "POST",
      body: JSON.stringify({
        url: url.trim(),
        plan_id: preview.plan_id,
        default_choice: defaultChoice,
        overrides: {},
      }),
    });
    setBusy(null);
    if (res.ok && res.data) {
      setJoinResult(res.data);
      setStep("done");
    } else {
      setError(res.error ?? { error_code: "join_failed", message: tr("Join failed") });
      if (res.error?.error_code === "remote_moved" || res.error?.error_code === "join_plan_expired") {
        setStep("remote");
      }
    }
  }

  const totalSteps = intent === "start" ? 2 : 3;
  const stepIndex = step === "choose" ? 0 : step === "remote" ? 1 : step === "preview" ? 2 : totalSteps;

  return (
    <div>
      <DetailHeader
        icon={<CloudUpload className="size-4" />}
        title={tr("Set up Sync")}
        subtitle={
          step === "choose"
            ? tr("Choose how this Mac joins your private Git repository.")
            : tr("{mode} · step {step} of {total}", {
                mode: intent === "start" ? tr("Start syncing from this Mac") : tr("Join a vault you already sync"),
                step: Math.min(stepIndex, totalSteps),
                total: totalSteps,
              })
        }
        onBack={() => navigate("/sync")}
        subtitleMono={false}
      />
      <ErrorCallout error={error} onRetry={step === "remote" ? () => void checkRemote() : undefined} />

      {step === "choose" ? (
        <>
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="panel flex flex-col p-4 transition-[border-color,box-shadow,transform] duration-base ease-out hover:-translate-y-0.5 hover:border-border-strong hover:shadow-card-hover">
              <div className="mb-3 flex items-center gap-2.5">
                <span className="icon-tile size-9">
                  <CloudUpload className="size-4 text-accent" />
                </span>
                <span className="text-[13px] font-label">{tr("Start syncing from this Mac")}</span>
              </div>
              <p className="flex-1 text-[12px] leading-[17px] text-text-muted">
                {tr("Use an empty private repository. This Mac's vault becomes the first copy.")}
              </p>
              <Button size="sm" className="mt-4 w-fit" onClick={() => chooseIntent("start")}>
                {tr("Start…")}
              </Button>
            </div>
            <div className="panel flex flex-col p-4 transition-[border-color,box-shadow,transform] duration-base ease-out hover:-translate-y-0.5 hover:border-border-strong hover:shadow-card-hover">
              <div className="mb-3 flex items-center gap-2.5">
                <span className="icon-tile size-9">
                  <CloudDownload className="size-4 text-accent" />
                </span>
                <span className="text-[13px] font-label">{tr("Join a vault you already sync")}</span>
              </div>
              <p className="flex-1 text-[12px] leading-[17px] text-text-muted">
                {tr("Bring this Mac in sync with your other Macs. Nothing here is lost; a backup is saved first.")}
              </p>
              <Button size="sm" variant="outline" className="mt-4 w-fit" onClick={() => chooseIntent("join")}>
                {tr("Join…")}
              </Button>
            </div>
          </div>
          <div className="mt-4">{plaintextNote()}</div>
        </>
      ) : null}

      {step === "remote" ? (
        <div className="grid gap-4">
          <div className="panel p-4">
            <div className="mb-3 flex flex-wrap items-center gap-2">
              <Button
                size="sm"
                variant="ghost"
                onClick={() => {
                  setIntent(intent === "start" ? "join" : "start");
                  setCheckResult(null);
                  setError(null);
                }}
              >
                {tr("Switch to {mode}", { mode: intent === "start" ? tr("Join") : tr("Start") })}
              </Button>
              <span className="text-2xs text-text-subtle">
                {intent === "start"
                  ? tr("Start requires an empty repository (or the same vault's repo).")
                  : tr("Join requires an existing Axrel vault repository.")}
              </span>
            </div>
            <div className="grid gap-3">
              <FormRow
                label={tr("Remote URL")}
                hint={tr("SSH or HTTPS without embedded credentials. Example: git@github.com:me/axrel-vault.git")}
              >
                <div className="flex gap-2">
                  <Input
                    value={url}
                    onChange={(event) => {
                      setUrl(event.target.value);
                      setCheckResult(null);
                      setError(null);
                    }}
                    placeholder="git@github.com:me/axrel-vault.git"
                    className="font-mono text-xs"
                    onKeyDown={(event) => {
                      if (event.key === "Enter") void checkRemote();
                    }}
                  />
                  <Button variant="outline" loading={busy === "check"} onClick={() => void checkRemote()}>
                    <RefreshCw /> {tr("Check")}
                  </Button>
                </div>
              </FormRow>
              {checkResult ? (
                <div className="rounded-xl border border-border bg-surface-sunken p-3 text-xs">
                  <div className="flex flex-wrap items-center gap-2">
                    <StatusPill
                      tone={checkResult.ok ? "ok" : "error"}
                      label={checkResult.ok ? tr("Reachable ✓") : tr("Check failed")}
                    />
                    <span className="mono-wrap break-all">{checkResult.remote.display_url}</span>
                  </div>
                  <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-2xs text-text-muted">
                    <span>
                      {checkResult.remote.auth_ok === true
                        ? tr("Auth: OK")
                        : checkResult.remote.auth_ok === false
                          ? tr("Auth: Failed")
                          : tr("Auth: Unknown")}
                    </span>
                    <span>{tr("Repo: {repo}", { repo: repoKindLabel(checkResult.remote.repo_kind) })}</span>
                    {checkResult.remote.branch ? (
                      <span>{tr("Branch: {branch}", { branch: checkResult.remote.branch })}</span>
                    ) : null}
                    {checkResult.remote.machines !== null && checkResult.remote.machines !== undefined ? (
                      <span>{tr("Machines: {count}", { count: checkResult.remote.machines })}</span>
                    ) : null}
                  </div>
                  {checkResult.remote.detail ? (
                    <div className="mt-1 text-2xs text-text-muted">{localizeDaemonText(checkResult.remote.detail)}</div>
                  ) : null}
                </div>
              ) : null}
              {intent === "start" && checkResult?.ok && (kind === "axrel_vault" || kind === "other_vault") ? (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-warning/40 bg-warning-soft p-3 text-xs text-warning">
                  <span>
                    {tr("This repository already contains an Axrel vault. Join it instead of starting a new one.")}
                  </span>
                  <Button size="sm" variant="outline" onClick={() => chooseIntent("join")}>
                    {tr("Join this vault instead")}
                  </Button>
                </div>
              ) : null}
              {intent === "join" && checkResult?.ok && kind === "empty" ? (
                <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-warning/40 bg-warning-soft p-3 text-xs text-warning">
                  <span>{tr("This repository is empty. Start syncing from this Mac to make it the first copy.")}</span>
                  <Button size="sm" variant="outline" onClick={() => chooseIntent("start")}>
                    {tr("Start syncing instead")}
                  </Button>
                </div>
              ) : null}
              <div className="flex flex-wrap items-center justify-end gap-2">
                {intent === "start" ? (
                  <Button loading={busy === "start"} disabled={!startAllowed} onClick={() => void startSync()}>
                    <Check /> {tr("Start syncing")}
                  </Button>
                ) : (
                  <Button loading={busy === "preview"} disabled={!joinAllowed} onClick={() => void previewJoin()}>
                    {tr("Preview join")}
                  </Button>
                )}
              </div>
            </div>
          </div>
          {plaintextNote()}
          <div className="flex items-center gap-2">
            <Button
              size="sm"
              variant="ghost"
              onClick={() =>
                void copyText("axrel sync remote set <url>").then((ok) =>
                  ok ? toast.success(tr("CLI hint copied")) : toast.error(tr("Copy failed")),
                )
              }
            >
              <Copy /> {tr("Copy CLI")}
            </Button>
          </div>
        </div>
      ) : null}

      {step === "preview" && preview ? (
        <div className="grid gap-4">
          <div className="rounded-xl border border-border bg-surface-raised p-4 shadow-lifted">
            <div className="mb-2 flex flex-wrap items-center gap-2">
              <span className="mono-wrap break-all text-sm font-label">{preview.display_url}</span>
              <span className="rounded bg-surface-sunken px-1.5 py-0.5 font-mono text-2xs text-text-muted">
                {preview.branch}
              </span>
              <StatusPill tone="info" label={tr("{count} machine(s)", { count: preview.machine_count })} />
            </div>
            <div className="grid grid-cols-2 gap-2 text-xs sm:grid-cols-4">
              <div className="rounded-lg bg-surface-sunken px-3 py-2">
                <div className="text-2xs text-text-subtle">{tr("Will download")}</div>
                <div className="font-mono font-label">{tr("{count} files", { count: preview.will_download })}</div>
              </div>
              <div className="rounded-lg bg-surface-sunken px-3 py-2">
                <div className="text-2xs text-text-subtle">{tr("Will upload")}</div>
                <div className="font-mono font-label">{tr("{count} files", { count: preview.will_upload })}</div>
              </div>
              <div className="rounded-lg bg-surface-sunken px-3 py-2">
                <div className="text-2xs text-text-subtle">{tr("Differ")}</div>
                <div className="font-mono font-label">{tr("{count} files", { count: preview.differ })}</div>
              </div>
              <div className="rounded-lg bg-surface-sunken px-3 py-2">
                <div className="text-2xs text-text-subtle">{tr("Not synced")}</div>
                <div className="font-mono font-label">{tr("{count} large", { count: preview.not_synced.length })}</div>
              </div>
            </div>
            <div className="mt-3 text-2xs text-text-muted">
              {tr("A backup of this Mac's vault is saved first (vault-pre-join-*.tar.gz in ~/.axrel/backups).")}
            </div>
            <div className="mt-3 grid gap-2 text-xs">
              <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
                {tr("For files that differ")}
              </div>
              <label className="flex items-center gap-2">
                <input
                  type="radio"
                  name="join-default"
                  checked={defaultChoice === "synced"}
                  onChange={() => setDefaultChoice("synced")}
                />
                {tr("Use the synced version (recommended)")}
              </label>
              <label className="flex items-center gap-2">
                <input
                  type="radio"
                  name="join-default"
                  checked={defaultChoice === "local"}
                  onChange={() => setDefaultChoice("local")}
                />
                {tr("Keep this Mac's version")}
              </label>
            </div>
          </div>
          {preview.key_state === "differs" ? (
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-warning/40 bg-warning-soft p-3 text-xs text-warning">
              <span className="flex items-center gap-2">
                <ShieldAlert className="size-3.5" />{" "}
                {tr("Key differs: secrets stay locked on this Mac until you import your key backup (.cfk).")}
              </span>
              <Button size="sm" variant="outline" onClick={() => navigate("/settings/security?import=1")}>
                {tr("Import key backup…")}
              </Button>
            </div>
          ) : null}
          <div className="flex items-center justify-between gap-2">
            <Button variant="ghost" onClick={() => setStep("remote")}>
              {tr("Back")}
            </Button>
            <Button loading={busy === "join"} onClick={() => void joinVault()}>
              {tr("Join vault")}
            </Button>
          </div>
        </div>
      ) : null}

      {step === "done" ? (
        <div className="grid gap-4">
          <div className="rounded-xl border border-border bg-surface-raised p-4 shadow-lifted">
            <div className="mb-2 flex items-center gap-2">
              <StatusPill tone="ok" label={tr("Synced")} />
              <span className="text-sm font-label">{tr("Sync is set up on this Mac")}</span>
            </div>
            {startResult?.round ? (
              <div className="text-xs text-text-muted">{localizeSyncDetail(startResult.round.detail)}</div>
            ) : null}
            {joinResult ? (
              <div className="grid gap-1 text-xs text-text-muted">
                <div>
                  {tr("Downloaded {downloaded} · Uploaded {uploaded} · Kept local differences {kept}", {
                    downloaded: joinResult.downloaded,
                    uploaded: joinResult.uploaded,
                    kept: joinResult.differed_kept_local,
                  })}
                </div>
                <div className="mono-wrap break-all">{tr("Backup: {path}", { path: joinResult.backup_path })}</div>
              </div>
            ) : null}
            <div className="mt-3 rounded-lg bg-surface-sunken p-3 text-2xs text-text-muted">
              {tr(
                "Secrets and destination approvals are per-machine: review pending approvals on this Mac in the Menu Bar before tools can use secrets. Host projections can be re-applied from Agents.",
              )}
              {joinResult?.status.key_state === "differs" || preview?.key_state === "differs"
                ? ` ${tr("Import your key backup in Settings › Security to unlock secrets here.")}`
                : ""}
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <Button size="sm" onClick={() => navigate("/sync")}>
              {tr("Open Sync")}
            </Button>
            <Button size="sm" variant="outline" onClick={() => navigate("/agents")}>
              {tr("Open Agents")}
            </Button>
            {joinResult?.status.key_state === "differs" || preview?.key_state === "differs" ? (
              <Button size="sm" variant="outline" onClick={() => navigate("/settings/security?import=1")}>
                {tr("Import key backup…")}
              </Button>
            ) : null}
          </div>
        </div>
      ) : null}
    </div>
  );
}
