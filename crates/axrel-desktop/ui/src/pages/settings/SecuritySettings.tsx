import { useState } from "react";
import { Copy, Download, RefreshCw, Upload } from "lucide-react";
import {
  exportKeyWithPresence,
  importKeyWithPresence,
  recoverRotationWithPresence,
  rotateKeyWithPresence,
} from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import { Textarea } from "@/components/ui/textarea";
import { ConfirmDialog, ErrorCallout, FormRow, Panel, SectionCard, SettingRow, StatusPill } from "@/components/AppUi";
import { copyText, navigate, useApi, useHashLocation } from "@/lib/hooks";
import { tr } from "@/i18n";
import type { SecretSummaryItem, StatusSnapshot } from "@/types";

const Card = SectionCard;

export function SecuritySettings() {
  const { toast } = useToast();
  const { search } = useHashLocation();
  const status = useApi<StatusSnapshot>("/v1/status");
  const fingerprint = useApi<{ fingerprint: string; security_tier: string }>("/v1/secrets/key/fingerprint");
  const details = useApi<{ items: SecretSummaryItem[] }>("/v1/secrets/details");
  const [exportOpen, setExportOpen] = useState(false);
  const [importOpen, setImportOpen] = useState(search.get("import") === "1");
  const [rotateOpen, setRotateOpen] = useState(false);
  const [passphrase, setPassphrase] = useState("");
  const [passphrase2, setPassphrase2] = useState("");
  const [outPath, setOutPath] = useState("");
  const [exportedBackup, setExportedBackup] = useState<string | null>(null);
  const [backupText, setBackupText] = useState("");
  const [importPass, setImportPass] = useState("");
  const [busy, setBusy] = useState(false);
  const localProcess = (details.data?.items ?? []).filter((item) =>
    item.bound_targets.some((target) => target === "local_process" || target.startsWith("local_process:")),
  );

  async function exportBackup(): Promise<boolean> {
    if (passphrase.length < 8 || passphrase !== passphrase2) {
      toast.error(tr("Passphrase must be at least 8 characters and match"));
      return false;
    }
    setBusy(true);
    const res = await exportKeyWithPresence(passphrase, outPath.trim() || null, false);
    setBusy(false);
    if (!res.ok) {
      toast.error(res.error?.message ?? tr("Export failed"), {
        description: res.error?.next_action,
        details: res.error?.error_code,
      });
      return false;
    }
    if (res.data?.written_path) {
      toast.success(tr("Backup written to {path}", { path: res.data.written_path }));
    } else if (res.data?.backup) {
      const copied = await copyText(res.data.backup);
      if (copied) {
        toast.success(tr("Encrypted backup copied to clipboard — store it safely"));
      } else {
        setExportedBackup(res.data.backup);
        setPassphrase("");
        setPassphrase2("");
        toast.error(tr("Copy failed"));
        return false;
      }
    } else {
      toast.success(tr("Backup exported"));
    }
    setPassphrase("");
    setPassphrase2("");
    setExportedBackup(null);
    return true;
  }

  async function importBackup(): Promise<boolean> {
    if (!backupText.trim() || !importPass) {
      toast.error(tr("Paste the .cfk backup JSON and enter the passphrase"));
      return false;
    }
    setBusy(true);
    const res = await importKeyWithPresence(importPass, backupText.trim());
    setBusy(false);
    if (!res.ok) {
      toast.error(res.error?.message ?? tr("Import failed"), {
        description: res.error?.next_action,
        details: res.error?.error_code,
      });
      return false;
    }
    toast.success(tr("Master key imported"), {
      description:
        tr("fingerprint {fingerprint} · {count} secrets readable", {
          fingerprint: res.data?.fingerprint ?? "",
          count: res.data?.readable_count ?? 0,
        }) + (res.data?.locked_refs?.length ? tr(" · {count} locked", { count: res.data.locked_refs.length }) : ""),
    });
    setBackupText("");
    setImportPass("");
    await Promise.all([fingerprint.reload(), details.reload()]);
    return true;
  }

  return (
    <div>
      <ErrorCallout
        error={status.error ?? fingerprint.error}
        onRetry={() => void Promise.all([status.reload(), fingerprint.reload()])}
      />
      <Card title={tr("Security tier")}>
        <div className="flex items-center justify-between gap-3 text-xs">
          <div>
            <div className="font-label">{status.data?.security_tier ?? "—"}</div>
            <div className="text-2xs text-text-muted">
              {tr(
                "macos-hardened uses signed Axrel.app Keychain + Touch ID; headless tiers never fall back to plaintext keys.",
              )}
            </div>
          </div>
          <StatusPill
            tone={status.data?.security_tier === "macos-hardened" ? "ok" : "warn"}
            label={status.data?.security_tier === "macos-hardened" ? tr("Hardened") : tr("Limited")}
          />
        </div>
        <div className="rounded-lg bg-surface-sunken px-3 py-2 text-xs text-text-muted">
          {tr(
            "Approvals: Touch ID is required for destructive calls, new secret destinations, reveals and risk downgrades. This can't be turned off in signed builds.",
          )}
        </div>
      </Card>
      <Card title={tr("Master key")}>
        <Panel className="flex flex-wrap items-center justify-between gap-3 px-3.5 py-3">
          <div className="min-w-0">
            <div className="text-[11px] text-text-subtle">{tr("Fingerprint")}</div>
            <div className="mt-0.5 truncate font-mono text-[13px] font-label">
              {fingerprint.data?.fingerprint ?? "—"}
            </div>
          </div>
          <Button
            size="sm"
            variant="outline"
            disabled={!fingerprint.data?.fingerprint}
            onClick={() =>
              void copyText(fingerprint.data?.fingerprint ?? "").then((ok) =>
                ok ? toast.success(tr("Fingerprint copied")) : toast.error(tr("Copy failed")),
              )
            }
          >
            <Copy /> {tr("Copy")}
          </Button>
        </Panel>
        <div className="flex flex-wrap gap-2">
          <Button size="sm" variant="outline" onClick={() => setExportOpen(true)}>
            <Download /> {tr("Export backup… (.cfk)")}
          </Button>
          <Button size="sm" variant="outline" onClick={() => setImportOpen(true)}>
            <Upload /> {tr("Import backup…")}
          </Button>
          <Button size="sm" variant="outline" disabled={busy} onClick={() => setRotateOpen(true)}>
            <RefreshCw /> {tr("Rotate master key…")}
          </Button>
          <Button
            size="sm"
            variant="outline"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              const res = await recoverRotationWithPresence();
              setBusy(false);
              if (!res.ok) {
                toast.error(res.error?.message ?? tr("Rotation recovery failed"), {
                  description: res.error?.next_action,
                  details: res.error?.error_code,
                });
                return;
              }
              toast.success(res.data?.recovered ? tr("Rotation recovered") : tr("No interrupted rotation found"), {
                description: res.data?.detail,
              });
              await fingerprint.reload();
            }}
          >
            <RefreshCw /> {tr("Recover rotation")}
          </Button>
        </div>
        <div className="text-[11.5px] leading-[16px] text-text-muted">
          {tr(
            "Exports are bound to the 12-hex fingerprint and protected by an Argon2id-derived passphrase. Store the file and passphrase separately.",
          )}
        </div>
      </Card>
      <Card title={tr("Local process access")}>
        <SettingRow
          title={tr("{count} secret(s) readable by any local process via `axrel run`", { count: localProcess.length })}
          hint={tr(
            "Approving a local_process binding lets any process on this Mac resolve that secret with `axrel run`.",
          )}
        >
          <Button size="sm" variant="outline" onClick={() => navigate("/secrets")}>
            {tr("Open Secrets")}
          </Button>
        </SettingRow>
      </Card>

      <ConfirmDialog
        open={rotateOpen}
        onOpenChange={setRotateOpen}
        title={tr("Rotate master key")}
        description={tr(
          "Generates a new 32-byte master key after Touch ID confirmation, re-encrypts all vault secrets, reseals local policy and bindings, and pushes a signed sync update.",
        )}
        confirmLabel={tr("Rotate master key")}
        confirmDisabled={busy}
        onConfirm={async () => {
          setBusy(true);
          const res = await rotateKeyWithPresence(false);
          setBusy(false);
          if (!res.ok) {
            toast.error(res.error?.message ?? tr("Key rotation failed"), {
              description: res.error?.next_action,
              details: res.error?.error_code,
            });
            return false;
          }
          toast.success(tr("Master key rotated"), {
            description: res.data?.fingerprint
              ? tr("New fingerprint: {fingerprint}", {
                  fingerprint: res.data.fingerprint,
                })
              : undefined,
          });
          await fingerprint.reload();
          return true;
        }}
      />
      <ConfirmDialog
        open={exportOpen}
        onOpenChange={(open) => {
          setExportOpen(open);
          if (!open) {
            setPassphrase("");
            setPassphrase2("");
            setExportedBackup(null);
          }
        }}
        title={tr("Export encrypted master key backup")}
        description={tr("Creates a .cfk backup. The daemon asks for Touch ID before exporting.")}
        confirmLabel={tr("Export backup")}
        destructive={false}
        confirmDisabled={busy || Boolean(exportedBackup)}
        onConfirm={exportBackup}
      >
        <div className="grid gap-3">
          {exportedBackup ? (
            <div className="grid gap-2">
              <FormRow label={tr("Backup JSON (.cfk contents)")}>
                <Textarea readOnly value={exportedBackup} className="min-h-[96px] font-mono text-xs" />
              </FormRow>
              <Button
                size="sm"
                variant="outline"
                type="button"
                className="w-fit"
                onClick={() =>
                  void copyText(exportedBackup).then((ok) =>
                    ok
                      ? toast.success(tr("Encrypted backup copied to clipboard — store it safely"))
                      : toast.error(tr("Copy failed")),
                  )
                }
              >
                <Copy /> {tr("Copy")}
              </Button>
            </div>
          ) : (
            <>
              <FormRow label={tr("Passphrase (≥ 8 chars)")}>
                <PasswordInput value={passphrase} onChange={(e) => setPassphrase(e.target.value)} />
              </FormRow>
              <FormRow label={tr("Confirm passphrase")}>
                <PasswordInput value={passphrase2} onChange={(e) => setPassphrase2(e.target.value)} />
              </FormRow>
              <FormRow label={tr("Output file path (optional)")}>
                <Input
                  value={outPath}
                  onChange={(e) => setOutPath(e.target.value)}
                  placeholder="/Users/me/axrel-master-key.cfk"
                  className="font-mono text-xs"
                />
              </FormRow>
            </>
          )}
        </div>
      </ConfirmDialog>
      <ConfirmDialog
        open={importOpen}
        onOpenChange={(open) => {
          setImportOpen(open);
          if (!open) setImportPass("");
        }}
        title={tr("Import encrypted master key backup")}
        description={tr("Imports a .cfk backup after Touch ID confirmation. Previous keys are preserved for recovery.")}
        confirmLabel={tr("Import backup")}
        confirmDisabled={busy}
        onConfirm={importBackup}
      >
        <div className="grid gap-3">
          <FormRow
            label={tr("Choose a .cfk file (optional)")}
            hint={tr("The file is read into the form below; nothing is uploaded.")}
          >
            <input
              type="file"
              accept=".cfk,application/json"
              className="text-xs"
              onChange={(event) => {
                const file = event.target.files?.[0];
                if (!file) return;
                void file.text().then((text) => setBackupText(text));
              }}
            />
          </FormRow>
          <FormRow label={tr("Backup JSON (.cfk contents)")}>
            <Textarea
              value={backupText}
              onChange={(e) => setBackupText(e.target.value)}
              placeholder={tr("Paste .cfk JSON or choose a file above")}
              className="min-h-[84px] font-mono text-xs"
            />
          </FormRow>
          <FormRow label={tr("Passphrase")} hint={tr("CLI alternative: axrel secret key import /path/to/backup.cfk")}>
            <PasswordInput value={importPass} onChange={(e) => setImportPass(e.target.value)} />
          </FormRow>
        </div>
      </ConfirmDialog>
    </div>
  );
}
