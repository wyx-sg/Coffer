import { useState } from "react";
import { api } from "@/api";
import { FormRow } from "@/components/AppUi";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";

export function ImportSkillDialog({
  open,
  onOpenChange,
  onImported,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onImported: () => Promise<void>;
}) {
  const { toast } = useToast();
  const [source, setSource] = useState("");
  const [refName, setRefName] = useState("");
  const [subpath, setSubpath] = useState("");
  const [name, setName] = useState("");
  const [replace, setReplace] = useState(false);
  const [stage, setStage] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);

  function reset() {
    setStage(null);
    setSource("");
    setRefName("");
    setSubpath("");
    setName("");
    setReplace(false);
  }

  async function stageImport() {
    setBusy(true);
    const res = await api("/v1/skills/import/stage", {
      method: "POST",
      body: JSON.stringify({
        source,
        ref_name: refName || null,
        subpath: subpath || null,
        name: name || null,
        replace,
      }),
    });
    setBusy(false);
    if (res.ok) {
      setStage(res.data);
      toast.success(tr("Source staged — review candidates below"));
    } else {
      toast.error(res.error?.message ?? tr("Stage failed"), { description: res.error?.next_action });
    }
  }

  async function confirmImport() {
    setBusy(true);
    const res = await api("/v1/skills/import/confirm", {
      method: "POST",
      body: JSON.stringify({
        source,
        ref_name: refName || null,
        subpath: subpath || null,
        name: name || null,
        replace,
      }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Skills imported"));
      reset();
      onOpenChange(false);
      await onImported();
    } else {
      toast.error(res.error?.message ?? tr("Import failed"), { description: res.error?.next_action });
    }
  }

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        onOpenChange(next);
        if (!next) reset();
      }}
    >
      <DialogContent className="max-w-[560px]">
        <DialogHeader>
          <DialogTitle>{tr("Import skill")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label={tr("Source (folder, .zip/.tar.gz archive, or Git URL)")}>
            <Input
              value={source}
              onChange={(e) => setSource(e.target.value)}
              placeholder="https://github.com/me/skills/tree/main/my-skill"
            />
          </FormRow>
          <div className="grid grid-cols-2 gap-3">
            <FormRow label={tr("Git ref (optional)")}>
              <Input value={refName} onChange={(e) => setRefName(e.target.value)} placeholder="main" />
            </FormRow>
            <FormRow label={tr("Subpath (optional)")}>
              <Input value={subpath} onChange={(e) => setSubpath(e.target.value)} placeholder="skills/my-skill" />
            </FormRow>
          </div>
          <div className="grid grid-cols-2 gap-3">
            <FormRow label={tr("Rename (optional)")}>
              <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="my-skill" />
            </FormRow>
            <label className="mt-5 flex items-center gap-2 text-xs">
              <input type="checkbox" checked={replace} onChange={(e) => setReplace(e.target.checked)} />{" "}
              {tr("Replace existing skill")}
            </label>
          </div>
          {stage ? (
            <pre className="mono-wrap max-h-[160px] overflow-auto whitespace-pre-wrap rounded-lg bg-surface-sunken p-2 text-2xs">
              {JSON.stringify(stage, null, 2)}
            </pre>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button variant="outline" loading={busy} disabled={!source.trim()} onClick={() => void stageImport()}>
            {tr("Preview")}
          </Button>
          <Button loading={busy} disabled={!source.trim()} onClick={() => void confirmImport()}>
            {tr("Import")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
