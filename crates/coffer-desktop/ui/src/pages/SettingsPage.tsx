import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import {
  Copy,
  Database,
  Download,
  ExternalLink,
  FileText,
  Info,
  KeyRound,
  Lock,
  Monitor,
  RefreshCw,
  Server,
  ShieldCheck,
  Trash2,
  Upload,
} from "lucide-react";
import { api, invokeTauri } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import { Segmented } from "@/components/ui/segmented";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import {
  ConfirmDialog,
  DangerZone,
  ErrorCallout,
  FormRow,
  InfoGrid,
  PageHeader,
  Panel,
  PathLine,
  SectionCard,
  SettingRow,
  StatusPill,
} from "@/components/AppUi";
import { copyText, formatBytes, formatEpoch, formatRelative, navigate, useApi, useHashLocation } from "@/lib/hooks";
import { errorMessage } from "@/lib/api/errors";
import { syncStateLabel, syncStateTone } from "@/lib/sync";
import { setLanguage, tr, useTranslation, type Language } from "@/i18n";
import { useSetThemePreference, useThemePreference, type ThemePreference } from "@/theme";
import type {
  DbStatus,
  ProviderEntry,
  SecretSummaryItem,
  ServiceStatus,
  StatusSnapshot,
  SyncStatusResponse,
  UsageSummary,
} from "@/types";

const SECTIONS = [
  { id: "general", label: "General", icon: Monitor },
  { id: "security", label: "Security", icon: ShieldCheck },
  { id: "backup", label: "Backup & data", icon: Database },
  { id: "service", label: "Service", icon: Server },
  { id: "about", label: "About", icon: Info },
] as const;

export function SettingsPage({ section }: { section?: string }) {
  const active = SECTIONS.find((item) => item.id === section)?.id ?? "general";
  return (
    <div>
      <PageHeader
        title={tr("Settings")}
        subtitle={tr("Appearance, security, backup, local service and about Coffer.")}
      />
      <nav
        className="mb-4 inline-flex max-w-full flex-wrap items-center gap-1 rounded-xl border border-border-subtle bg-surface-sunken/80 p-1"
        aria-label={tr("Settings sections")}
      >
        {SECTIONS.map((item) => (
          <button
            key={item.id}
            type="button"
            onClick={() => navigate(`/settings/${item.id}`)}
            className={`flex h-8 items-center gap-1.5 rounded-lg px-3 text-left text-[12.5px] transition-[background-color,color,box-shadow,transform] duration-base ease-out active:scale-[0.98] ${
              active === item.id
                ? "bg-surface-raised font-label text-text shadow-lifted"
                : "font-book text-text-muted hover:bg-surface-hover/70 hover:text-text"
            }`}
          >
            <item.icon className={`size-3.5 ${active === item.id ? "text-accent" : ""}`} />
            {tr(item.label)}
          </button>
        ))}
      </nav>
      <div className="min-w-0">
        {active === "general" ? <GeneralSettings /> : null}
        {active === "security" ? <SecuritySettings /> : null}
        {active === "backup" ? <BackupSettings /> : null}
        {active === "service" ? <ServiceSettings /> : null}
        {active === "about" ? <AboutSettings /> : null}
      </div>
    </div>
  );
}

function Card({ title, children }: { title: string; children: ReactNode }) {
  return <SectionCard title={title}>{children}</SectionCard>;
}

function GeneralSettings() {
  const { language } = useTranslation();
  const { toast } = useToast();
  const theme = useThemePreference();
  const setTheme = useSetThemePreference();
  const prefsApi = useApi<{ editor: string; terminal: string }>("/v1/preferences");
  const [editor, setEditor] = useState("system");
  const [terminal, setTerminal] = useState("Terminal");
  useEffect(() => {
    if (prefsApi.data) {
      setEditor(prefsApi.data.editor);
      setTerminal(prefsApi.data.terminal);
    }
  }, [prefsApi.data]);
  async function savePreferences(next: { editor?: string; terminal?: string }) {
    const payload = { editor: next.editor ?? editor, terminal: next.terminal ?? terminal };
    if (next.editor !== undefined) setEditor(payload.editor);
    if (next.terminal !== undefined) setTerminal(payload.terminal);
    const res = await api<{ editor: string; terminal: string }>("/v1/preferences", {
      method: "PUT",
      body: JSON.stringify(payload),
    });
    if (res.ok && res.data) {
      setEditor(res.data.editor);
      setTerminal(res.data.terminal);
    } else {
      toast.error(res.error?.message ?? tr("Could not save preferences"), {
        description: res.error?.next_action,
      });
      await prefsApi.reload();
    }
  }
  return (
    <div>
      <Card title={tr("Appearance")}>
        <div className="grid gap-0 divide-y divide-border-subtle">
          <SettingRow title={tr("Theme")} hint={tr("System follows macOS appearance.")} className="pb-3">
            <Segmented
              label={tr("Theme")}
              value={theme}
              options={[
                { value: "system", label: tr("System") },
                { value: "light", label: tr("Light") },
                { value: "dark", label: tr("Dark") },
              ]}
              onChange={(value) => setTheme(value as ThemePreference)}
            />
          </SettingRow>
          <SettingRow title={tr("Language")} hint={tr("English and 简体中文.")} className="pt-3">
            <Segmented
              label={tr("Language")}
              value={language}
              options={[
                { value: "en", label: "English" },
                { value: "zh", label: "简体中文" },
              ]}
              onChange={(value) => setLanguage(value as Language)}
            />
          </SettingRow>
        </div>
      </Card>
      <Card title={tr("Open with")}>
        <div className="grid gap-3 sm:grid-cols-2">
          <FormRow label={tr("Editor")}>
            <Select value={editor} onValueChange={(value) => void savePreferences({ editor: value })}>
              <SelectTrigger>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {["system", "VS Code", "Zed", "Sublime Text"].map((item) => (
                  <SelectItem key={item} value={item}>
                    {item === "system" ? tr("System default") : item}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </FormRow>
          <FormRow label={tr("Terminal")} hint={tr("Used by Resume in terminal.")}>
            <Select value={terminal} onValueChange={(value) => void savePreferences({ terminal: value })}>
              <SelectTrigger>
                <SelectValue />
              </SelectTrigger>
              <SelectContent>
                {["Terminal", "iTerm2", "Ghostty", "Warp", "WezTerm", "kitty"].map((item) => (
                  <SelectItem key={item} value={item}>
                    {item}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </FormRow>
        </div>
      </Card>
      <Card title={tr("Notifications")}>
        <div className="grid gap-0 divide-y divide-border-subtle">
          <SettingRow
            title={tr("Approvals")}
            hint={tr("Always on — required for Touch ID approval prompts.")}
            className="pb-3"
          >
            <StatusPill tone="pending" label={tr("Always on")} />
          </SettingRow>
          {[tr("Channel disconnects"), tr("Daemon stopped"), tr("External alerts")].map((label) => (
            <SettingRow
              key={label}
              title={label}
              hint={tr("Native notifications follow macOS System Settings.")}
              className="py-3"
            >
              <StatusPill tone="off" label={tr("Managed by macOS")} />
            </SettingRow>
          ))}
        </div>
        <div className="text-[11.5px] leading-[16px] text-text-muted">
          {tr("Settings · macOS notification permissions are managed by the system.")}
        </div>
      </Card>
    </div>
  );
}

function SecuritySettings() {
  const { toast } = useToast();
  const { search } = useHashLocation();
  const status = useApi<StatusSnapshot>("/v1/status");
  const fingerprint = useApi<{ fingerprint: string; security_tier: string }>("/v1/secrets/key/fingerprint");
  const details = useApi<{ items: SecretSummaryItem[] }>("/v1/secrets/details");
  const [exportOpen, setExportOpen] = useState(false);
  const [importOpen, setImportOpen] = useState(search.get("import") === "1");
  const [passphrase, setPassphrase] = useState("");
  const [passphrase2, setPassphrase2] = useState("");
  const [outPath, setOutPath] = useState("");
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
    try {
      const res = await invokeTauri<{ ok?: boolean; backup?: string; fingerprint?: string; written_path?: string }>(
        "export_key_with_presence",
        {
          passphrase,
          out: outPath.trim() || null,
          force: false,
        },
      );
      if (res?.written_path) toast.success(tr("Backup written to {path}", { path: res.written_path }));
      else if (res?.backup) {
        await copyText(res.backup);
        toast.success(tr("Encrypted backup copied to clipboard — store it safely"));
      } else toast.success(tr("Backup exported"));
      setPassphrase("");
      setPassphrase2("");
      return true;
    } catch (err) {
      toast.error(tr("Export failed"), { description: errorMessage(err, tr("Export failed")) });
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function importBackup(): Promise<boolean> {
    if (!backupText.trim() || !importPass) {
      toast.error(tr("Paste the .cfk backup JSON and enter the passphrase"));
      return false;
    }
    setBusy(true);
    try {
      const res = await invokeTauri<{
        fingerprint?: string;
        replaced?: boolean;
        readable_count?: number;
        locked_refs?: string[];
      }>("import_key_with_presence", {
        passphrase: importPass,
        backup: backupText.trim(),
      });
      toast.success(tr("Master key imported"), {
        description:
          tr("fingerprint {fingerprint} · {count} secrets readable", {
            fingerprint: res?.fingerprint ?? "",
            count: res?.readable_count ?? 0,
          }) + (res?.locked_refs?.length ? tr(" · {count} locked", { count: res.locked_refs.length }) : ""),
      });
      setBackupText("");
      setImportPass("");
      return true;
    } catch (err) {
      toast.error(tr("Import failed"), { description: errorMessage(err, tr("Import failed")) });
      return false;
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <ErrorCallout error={status.error ?? fingerprint.error} onRetry={() => void fingerprint.reload()} />
      <Card title={tr("Security tier")}>
        <div className="flex items-center justify-between gap-3 text-xs">
          <div>
            <div className="font-label">{status.data?.security_tier ?? "—"}</div>
            <div className="text-2xs text-text-muted">
              {tr(
                "macos-hardened uses signed Coffer.app Keychain + Touch ID; headless tiers never fall back to plaintext keys.",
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
            onClick={() =>
              void copyText(fingerprint.data?.fingerprint ?? "").then((ok) =>
                toast.success(ok ? tr("Fingerprint copied") : tr("Copy failed")),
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
        </div>
        <div className="text-[11.5px] leading-[16px] text-text-muted">
          {tr(
            "Exports are bound to the 12-hex fingerprint and protected by an Argon2id-derived passphrase. Store the file and passphrase separately.",
          )}
        </div>
      </Card>
      <Card title={tr("Local process access")}>
        <SettingRow
          title={tr("{count} secret(s) readable by any local process via `coffer run`", { count: localProcess.length })}
          hint={tr(
            "Approving a local_process binding lets any process on this Mac resolve that secret with `coffer run`.",
          )}
        >
          <Button size="sm" variant="outline" onClick={() => navigate("/secrets")}>
            {tr("Open Secrets")}
          </Button>
        </SettingRow>
      </Card>

      <ConfirmDialog
        open={exportOpen}
        onOpenChange={setExportOpen}
        title={tr("Export encrypted master key backup")}
        description={tr("Creates a .cfk backup. The daemon asks for Touch ID before exporting.")}
        confirmLabel={tr("Export backup")}
        destructive={false}
        confirmDisabled={busy}
        onConfirm={exportBackup}
      >
        <div className="grid gap-3">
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
              placeholder="/Users/me/coffer-master-key.cfk"
              className="font-mono text-xs"
            />
          </FormRow>
        </div>
      </ConfirmDialog>
      <ConfirmDialog
        open={importOpen}
        onOpenChange={setImportOpen}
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
            <Input
              value={backupText}
              onChange={(e) => setBackupText(e.target.value)}
              placeholder={tr("Paste .cfk JSON or choose a file above")}
              className="font-mono text-xs"
            />
          </FormRow>
          <FormRow label={tr("Passphrase")} hint={tr("CLI alternative: coffer secret key import /path/to/backup.cfk")}>
            <PasswordInput value={importPass} onChange={(e) => setImportPass(e.target.value)} />
          </FormRow>
        </div>
      </ConfirmDialog>
    </div>
  );
}

function BackupSettings() {
  const { toast } = useToast();
  const sync = useApi<SyncStatusResponse>("/v1/sync/status");
  const db = useApi<DbStatus>("/v1/db/status");
  const status = useApi<StatusSnapshot>("/v1/status");
  const [busy, setBusy] = useState(false);
  return (
    <div>
      <ErrorCallout error={sync.error ?? db.error} onRetry={() => void sync.reload()} />
      <Card title={tr("Sync")}>
        <div className="flex items-center justify-between gap-3 text-xs">
          <div className="min-w-0">
            <div className="text-2xs text-text-subtle">{tr("Remote")}</div>
            <div className="mono-wrap break-all">{sync.data?.remote?.display_url || tr("Not configured")}</div>
            <div className="mt-0.5 flex flex-wrap items-center gap-2 text-2xs text-text-muted">
              <StatusPill
                tone={sync.data?.configured ? syncStateTone(sync.data?.state ?? "") : "off"}
                label={sync.data?.configured ? syncStateLabel(sync.data?.state ?? "") : tr("Not set up")}
              />
              {sync.data?.last_synced_at ? (
                <span>{tr("Last synced {when}", { when: formatRelative(sync.data.last_synced_at) })}</span>
              ) : null}
              {sync.data?.configured ? null : (
                <span>{tr("Set up sync to keep this vault the same on all your Macs.")}</span>
              )}
            </div>
          </div>
          <Button size="sm" variant="outline" onClick={() => navigate("/sync")}>
            {tr("Open Sync")}
          </Button>
        </div>
      </Card>
      <Card title={tr("Local database")}>
        <InfoGrid
          items={[
            { label: "runs.db", value: formatBytes(db.data?.size_bytes ?? 0) },
            {
              label: tr("Schema"),
              value: `v${db.data?.schema_version ?? "—"} / v${db.data?.supported_version ?? "—"}`,
            },
            {
              label: tr("Backups"),
              value: tr("{count} kept · latest {when}", {
                count: db.data?.backups?.length ?? 0,
                when: formatEpoch(db.data?.backups?.[0]?.created_at),
              }),
              wide: true,
            },
          ]}
        />
        <Button
          size="sm"
          variant="outline"
          className="w-fit"
          loading={busy}
          onClick={async () => {
            setBusy(true);
            const res = await api<{ path: string }>("/v1/db/backup", { method: "POST", body: "{}" });
            setBusy(false);
            if (res.ok) {
              toast.success(tr("Backup created"), { description: res.data?.path });
              await db.reload();
            } else toast.error(res.error?.message ?? tr("Backup failed"));
          }}
        >
          <Database /> {tr("Back up now")}
        </Button>
      </Card>
      <Card title={tr("Vault folder")}>
        <PathLine value={`${status.data?.home_dir ?? "~/.coffer"}/vault`} />
        <div className="text-2xs text-text-muted">
          {tr("Open the vault in Finder or your editor to inspect Markdown, TOML and encrypted secret files.")}
        </div>
      </Card>
    </div>
  );
}

function ServiceSettings() {
  const { toast } = useToast();
  const status = useApi<StatusSnapshot>("/v1/status");
  const service = useApi<ServiceStatus>("/v1/service/login");
  const [busy, setBusy] = useState(false);
  async function toggleLogin(enabled: boolean) {
    setBusy(true);
    const res = await api<ServiceStatus>("/v1/service/login", { method: "POST", body: JSON.stringify({ enabled }) });
    setBusy(false);
    if (res.ok) {
      toast.success(enabled ? tr("Start at login enabled") : tr("Start at login disabled"));
      await service.reload();
    } else toast.error(res.error?.message ?? tr("Service update failed"), { description: res.error?.next_action });
  }
  return (
    <div>
      <ErrorCallout error={status.error ?? service.error} onRetry={() => void service.reload()} />
      <Card title={tr("Daemon")}>
        <div className="flex items-center justify-between gap-3 text-xs">
          <div>
            <div className="font-label">{tr("Running · v{version}", { version: status.data?.version ?? "—" })}</div>
            <div className="mono-wrap text-text-muted">{`${status.data?.home_dir ?? "~/.coffer"}/run/agent.sock · admin.sock`}</div>
          </div>
          <StatusPill
            tone={status.data?.daemon_running ? "ok" : "error"}
            label={status.data?.daemon_running ? tr("Running") : tr("Stopped")}
          />
        </div>
      </Card>
      <Card title={tr("Start at login")}>
        <SettingRow
          title={service.data?.label ?? "LaunchAgent"}
          hint={
            <>
              {tr("Installed: {installed} · Loaded: {loaded}", {
                installed: service.data?.installed ? tr("Yes") : tr("No"),
                loaded: service.data?.loaded ? tr("Yes") : tr("No"),
              })}
              <span className="mono-wrap mt-1 block text-[11px] text-text-subtle">{service.data?.plist_path}</span>
            </>
          }
        >
          <Switch
            checked={service.data?.installed ?? false}
            disabled={busy}
            onCheckedChange={(checked) => void toggleLogin(checked)}
          />
        </SettingRow>
      </Card>
      <Card title={tr("Proxy")}>
        <SettingRow
          title={<span className="font-mono text-[12px]">{status.data?.proxy?.bound_addr ?? "127.0.0.1"}</span>}
          hint={tr("Managed proxy routes provider keys without exposing them to agents.")}
        >
          <Button size="sm" variant="outline" onClick={() => navigate("/providers")}>
            {tr("Providers")}
          </Button>
        </SettingRow>
      </Card>
      <Card title={tr("Logs")}>
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              void copyText(service.data?.log_path ?? "~/.coffer/logs/daemon.log").then((ok) =>
                toast.success(ok ? tr("Log path copied") : tr("Copy failed")),
              )
            }
          >
            <FileText /> {tr("Copy daemon log path")}
          </Button>
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              void copyText("coffer log --daemon --since 1h --json").then((ok) =>
                toast.success(ok ? tr("Command copied") : tr("Copy failed")),
              )
            }
          >
            <Copy /> {tr("Copy log command")}
          </Button>
        </div>
      </Card>
    </div>
  );
}

const PURGE_CONFIRM_PHRASE = "DELETE VAULT";

function AboutSettings() {
  const { toast } = useToast();
  const { search } = useHashLocation();
  const status = useApi<StatusSnapshot>("/v1/status");
  const fingerprint = useApi<{ fingerprint: string }>("/v1/secrets/key/fingerprint");
  const [update, setUpdate] = useState<{
    configured: boolean;
    current_version: string;
    latest_version?: string | null;
    available: boolean;
    status: string;
    install_source?: string;
  } | null>(null);
  const [busy, setBusy] = useState(false);
  const [uninstallOpen, setUninstallOpen] = useState(false);
  const [updateConfirmOpen, setUpdateConfirmOpen] = useState(false);
  const [purgeVault, setPurgeVault] = useState(false);
  const [confirmText, setConfirmText] = useState("");
  const [uninstallReport, setUninstallReport] = useState<unknown>(null);
  const autoCheckedRef = useRef(false);

  const checkUpdates = useCallback(async () => {
    setBusy(true);
    try {
      const res = await invokeTauri<typeof update>("update_check", {});
      setUpdate(res);
      if (res?.available) toast.success(tr("Update available: {version}", { version: res.latest_version ?? "" }));
      else if (res?.status === "no_update") toast.success(tr("Up to date"));
      else if (res?.status === "not_configured") toast.info(tr("Updater not configured"));
      else toast.error(tr("Update check failed"), { description: res?.status });
    } catch (err) {
      toast.error(tr("Update check failed"), {
        description: errorMessage(err, tr("Updater unavailable in browser mode")),
      });
    } finally {
      setBusy(false);
    }
  }, [toast]);

  useEffect(() => {
    if (search.get("check") === "1" && !autoCheckedRef.current) {
      autoCheckedRef.current = true;
      navigate("/settings/about", true);
      void checkUpdates();
    }
  }, [search, checkUpdates]);

  useEffect(() => {
    const onCheck = () => {
      void checkUpdates();
    };
    window.addEventListener("coffer:check-updates", onCheck);
    return () => window.removeEventListener("coffer:check-updates", onCheck);
  }, [checkUpdates]);

  async function installUpdate(): Promise<boolean> {
    setBusy(true);
    try {
      await invokeTauri<string>("update_install", {
        yes: true,
        targetVersion: update?.latest_version ?? null,
      });
      return true;
    } catch (err) {
      toast.error(tr("Update install failed"), {
        description: errorMessage(err, tr("Update install failed")),
      });
      return false;
    } finally {
      setBusy(false);
    }
  }

  async function runUninstall(dryRun: boolean): Promise<boolean> {
    if (purgeVault && !dryRun && confirmText.trim() !== PURGE_CONFIRM_PHRASE) {
      toast.error(tr("Type {phrase} to confirm deleting the vault", { phrase: PURGE_CONFIRM_PHRASE }));
      return false;
    }
    setBusy(true);
    try {
      const report = await invokeTauri("uninstall_coffer", { purgeVault, dryRun });
      setUninstallReport(report);
      if (dryRun) {
        toast.success(tr("Dry-run report ready"));
        return false;
      }
      toast.success(tr("Uninstall completed"));
      return true;
    } catch (err) {
      toast.error(tr("Uninstall failed"), {
        description: errorMessage(err, tr("Uninstall failed")),
      });
      return false;
    } finally {
      setBusy(false);
    }
  }

  function copyDiagnostics() {
    const payload = JSON.stringify(
      {
        version: status.data?.version,
        home_dir: status.data?.home_dir,
        security_tier: status.data?.security_tier,
        daemon_running: status.data?.daemon_running,
        proxy: status.data?.proxy,
        master_key_fingerprint: fingerprint.data?.fingerprint,
        ts: new Date().toISOString(),
      },
      null,
      2,
    );
    void copyText(payload).then((ok) => toast.success(ok ? tr("Diagnostics copied") : tr("Copy failed")));
  }

  return (
    <div>
      <Card title="Coffer">
        <div className="flex items-center justify-between gap-3 text-xs">
          <div>
            <div className="text-md font-bold">Coffer {status.data?.version ?? "1.0.0-alpha.1"}</div>
            <div className="text-text-muted">{tr("MIT-licensed local-first AI agent infrastructure.")}</div>
          </div>
          <StatusPill tone="ok" label="MIT" />
        </div>
        <div className="flex flex-wrap gap-2">
          <a
            className="inline-flex h-control-sm items-center gap-1.5 rounded-md border border-border bg-surface-raised px-2 text-xs font-label hover:bg-surface-hover"
            href="https://github.com/wyx-sg/Coffer"
            target="_blank"
            rel="noreferrer"
          >
            <ExternalLink className="size-3.5" /> {tr("Source code")}
          </a>
          <Button size="sm" variant="outline" onClick={copyDiagnostics}>
            <Copy /> {tr("Copy diagnostics")}
          </Button>
        </div>
      </Card>
      <Card title={tr("Updates")}>
        <div className="flex flex-wrap items-center justify-between gap-3 text-xs">
          <div>
            <div className="font-label">{update ? update.status : tr("Not checked")}</div>
            <div className="text-2xs text-text-muted">
              {update?.available
                ? tr("{version} is available", { version: update.latest_version ?? "" })
                : tr("Signed in-app updates verify archives with the compile-time public key.")}
            </div>
          </div>
          <div className="flex items-center gap-2">
            <Button size="sm" variant="outline" loading={busy} onClick={() => void checkUpdates()}>
              <RefreshCw /> {tr("Check now")}
            </Button>
            {update?.available && update.install_source !== "homebrew_cask" ? (
              <Button size="sm" loading={busy} onClick={() => setUpdateConfirmOpen(true)}>
                <Download /> {tr("Download & restart")}
              </Button>
            ) : null}
          </div>
        </div>
        {update?.install_source === "homebrew_cask" ? (
          <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg border border-border-subtle bg-surface-sunken px-3 py-2 text-xs">
            <span className="text-text-muted">{tr("Installed with Homebrew Cask. Update in Terminal with:")}</span>
            <code className="font-mono text-[11px] text-text">brew upgrade --cask coffer</code>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                void copyText("brew upgrade --cask coffer").then((ok) =>
                  toast.success(ok ? tr("Command copied") : tr("Copy failed")),
                )
              }
            >
              <Copy /> {tr("Copy command")}
            </Button>
          </div>
        ) : null}
      </Card>
      <DangerZone
        title={tr("Danger zone")}
        description={tr(
          "Remove LaunchAgent, host links/entries and machine residue; vault is preserved unless explicitly purged.",
        )}
        action={
          <Button
            size="sm"
            variant="danger"
            onClick={() => {
              setUninstallReport(null);
              setPurgeVault(false);
              setConfirmText("");
              setUninstallOpen(true);
            }}
          >
            <Trash2 /> {tr("Uninstall Coffer…")}
          </Button>
        }
      />

      <ConfirmDialog
        open={updateConfirmOpen}
        onOpenChange={setUpdateConfirmOpen}
        title={tr("Install update")}
        description={tr(
          "Download {version}, verify its signature, replace Coffer.app and restart. Vault and secrets stay on this Mac.",
          { version: update?.latest_version ?? "" },
        )}
        confirmLabel={tr("Download & restart")}
        destructive={false}
        confirmDisabled={busy}
        onConfirm={installUpdate}
      />
      <ConfirmDialog
        open={uninstallOpen}
        onOpenChange={(open) => {
          setUninstallOpen(open);
          if (!open) {
            setUninstallReport(null);
            setConfirmText("");
          }
        }}
        title={tr("Uninstall Coffer")}
        description={tr(
          "Dry-run first lists everything that will be removed and preserved, including unsyncing all agent hosts.",
        )}
        confirmLabel={uninstallReport ? tr("Run uninstall") : tr("Dry-run preview")}
        destructive={!!uninstallReport}
        confirmDisabled={busy || (!!uninstallReport && purgeVault && confirmText.trim() !== PURGE_CONFIRM_PHRASE)}
        onConfirm={async () => {
          if (uninstallReport) return runUninstall(false);
          return runUninstall(true);
        }}
      >
        <div className="grid gap-3">
          <label className="flex items-center gap-2 text-xs">
            <input
              type="checkbox"
              checked={purgeVault}
              onChange={(e) => {
                setPurgeVault(e.target.checked);
                setUninstallReport(null);
                setConfirmText("");
              }}
            />
            {tr("Also delete my vault (secrets, skills, knowledge) — requires type-to-confirm + Touch ID")}
          </label>
          {purgeVault ? (
            <FormRow label={tr("Type {phrase} to confirm", { phrase: PURGE_CONFIRM_PHRASE })}>
              <Input
                value={confirmText}
                onChange={(e) => setConfirmText(e.target.value)}
                placeholder={PURGE_CONFIRM_PHRASE}
                className="font-mono text-xs"
              />
            </FormRow>
          ) : null}
          {uninstallReport ? (
            <pre className="mono-wrap max-h-[220px] overflow-auto whitespace-pre-wrap rounded-lg bg-surface-sunken p-2 text-2xs">
              {JSON.stringify(uninstallReport, null, 2)}
            </pre>
          ) : null}
        </div>
      </ConfirmDialog>
    </div>
  );
}
