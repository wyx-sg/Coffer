import { useState } from "react";
import { api } from "@/api";
import { FormRow } from "@/components/AppUi";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";

export function AddSecretDialog({
  open,
  onOpenChange,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSaved: () => Promise<void>;
}) {
  const { toast } = useToast();
  const [name, setName] = useState("");
  const [label, setLabel] = useState("");
  const [value, setValue] = useState("");
  const [busy, setBusy] = useState(false);

  async function addSecret() {
    const clean = name.trim().toUpperCase();
    if (!clean || !value) {
      toast.error(tr("Name and value are required"));
      return;
    }
    setBusy(true);
    const res = await api("/v1/secrets", {
      method: "POST",
      body: JSON.stringify({ name: clean, value: value.trim(), label: label.trim() || undefined }),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Stored secret://{name}", { name: clean }));
      onOpenChange(false);
      setName("");
      setLabel("");
      setValue("");
      await onSaved();
    } else {
      toast.error(res.error?.message ?? tr("Store failed"), { description: res.error?.next_action });
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[440px]">
        <DialogHeader>
          <DialogTitle>{tr("Add secret")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label={tr("Name")} hint={tr("Stored as secret://<NAME>")}>
            <div className="flex items-center gap-2">
              <span className="font-mono text-xs text-text-muted">secret://</span>
              <Input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="JIRA_TOKEN"
                className="flex-1 font-mono"
              />
            </div>
          </FormRow>
          <FormRow label={tr("Readable label (optional)")}>
            <Input value={label} onChange={(e) => setLabel(e.target.value)} placeholder={tr("Jira API token")} />
          </FormRow>
          <FormRow label={tr("Value")}>
            <PasswordInput
              value={value}
              onChange={(e) => setValue(e.target.value)}
              placeholder={tr("Paste secret value")}
            />
          </FormRow>
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={() => void addSecret()}>
            {tr("Save secret")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
