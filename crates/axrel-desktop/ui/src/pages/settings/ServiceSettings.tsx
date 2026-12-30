import { useState } from "react";
import { Copy, FileText } from "lucide-react";
import { api } from "@/api";
import { ErrorCallout, SectionCard, SettingRow, StatusPill } from "@/components/AppUi";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";
import { copyText, navigate, useApi } from "@/lib/hooks";
import type { ServiceStatus, StatusSnapshot } from "@/types";

export function ServiceSettings() {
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
      <ErrorCallout
        error={status.error ?? service.error}
        onRetry={() => void Promise.all([status.reload(), service.reload()])}
      />
      <SectionCard title={tr("Daemon")}>
        <div className="flex items-center justify-between gap-3 text-xs">
          <div>
            <div className="font-label">
              {status.data?.daemon_running
                ? tr("Running · v{version}", { version: status.data?.version ?? "—" })
                : tr("Stopped · v{version}", { version: status.data?.version ?? "—" })}
            </div>
            <div className="mono-wrap text-text-muted">{`${status.data?.home_dir ?? "~/.axrel"}/run/agent.sock · admin.sock`}</div>
          </div>
          <StatusPill
            tone={status.data?.daemon_running ? "ok" : "error"}
            label={status.data?.daemon_running ? tr("Running") : tr("Stopped")}
          />
        </div>
      </SectionCard>
      <SectionCard title={tr("Start at login")}>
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
      </SectionCard>
      <SectionCard title={tr("Proxy")}>
        <SettingRow
          title={<span className="font-mono text-[12px]">{status.data?.proxy?.bound_addr ?? "127.0.0.1"}</span>}
          hint={tr("Managed proxy routes provider keys without exposing them to agents.")}
        >
          <Button size="sm" variant="outline" onClick={() => navigate("/providers")}>
            {tr("Providers")}
          </Button>
        </SettingRow>
      </SectionCard>
      <SectionCard title={tr("Logs")}>
        <div className="flex flex-wrap gap-2">
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              void copyText(service.data?.log_path ?? "~/.axrel/logs/daemon.log").then((ok) =>
                ok ? toast.success(tr("Log path copied")) : toast.error(tr("Copy failed")),
              )
            }
          >
            <FileText /> {tr("Copy daemon log path")}
          </Button>
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              void copyText("axrel log --daemon --since 1h --json").then((ok) =>
                ok ? toast.success(tr("Command copied")) : toast.error(tr("Copy failed")),
              )
            }
          >
            <Copy /> {tr("Copy log command")}
          </Button>
        </div>
      </SectionCard>
    </div>
  );
}
