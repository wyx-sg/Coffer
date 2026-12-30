import { useEffect, useState } from "react";
import { Play } from "lucide-react";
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
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { FormRow } from "@/components/AppUi";
import type { ToolSummary } from "@/types";

export function TestToolDialog({
  tool,
  activeEnv,
  onClose,
}: {
  tool: ToolSummary | null;
  activeEnv: string;
  onClose: () => void;
}) {
  const { toast } = useToast();
  const [args, setArgs] = useState("{}");
  const [dryRun, setDryRun] = useState(true);
  const [result, setResult] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  const toolName = tool?.name ?? "";
  useEffect(() => {
    if (!toolName) return;
    setArgs("{}");
    setDryRun(true);
    setResult(null);
    setBusy(false);
  }, [toolName]);

  async function run() {
    if (!tool) return;
    let parsed: unknown;
    try {
      parsed = JSON.parse(args || "{}");
    } catch {
      toast.error(tr("Arguments must be valid JSON"));
      return;
    }
    setBusy(true);
    const res = await api("/v1/tools/call", {
      method: "POST",
      body: JSON.stringify({
        name: tool.name,
        args: parsed,
        env: activeEnv,
        dry_run: dryRun,
      }),
    });
    setBusy(false);
    if (res.ok) setResult(res.data);
    else setResult(res.error);
  }

  if (!tool) return null;
  return (
    <Dialog open={!!tool} onOpenChange={(open) => (!open ? onClose() : undefined)}>
      <DialogContent className="max-w-[640px]">
        <DialogHeader>
          <DialogTitle>{tool.name}</DialogTitle>
          <DialogDescription>
            {tr("Env {env} · {description}", {
              env: activeEnv,
              description: tool.description,
            })}
          </DialogDescription>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label={tr("Arguments (JSON)")}>
            <Textarea
              value={args}
              onChange={(e) => setArgs(e.target.value)}
              className="min-h-[110px] font-mono text-xs"
            />
          </FormRow>
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2 text-xs">
              <Switch checked={dryRun} onCheckedChange={setDryRun} aria-label={tr("Dry run (no network request)")} />
              <span>{tr("Dry run (no network request)")}</span>
            </div>
            <Button size="sm" loading={busy} onClick={() => void run()}>
              <Play /> {tr("Run")}
            </Button>
          </div>
          {result ? (
            <pre className="mono-wrap max-h-[240px] overflow-auto whitespace-pre-wrap rounded-lg border border-border-subtle bg-surface-sunken p-3 text-[11.5px]">
              {JSON.stringify(result, null, 2)}
            </pre>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={onClose}>
            {tr("Close")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
