import { useEffect, useState } from "react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { FormRow } from "@/components/AppUi";
import type { ProviderEntry } from "@/types";

export function ProviderDialog({
  open,
  onOpenChange,
  initial,
  onSaved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initial: ProviderEntry | null;
  onSaved: () => void;
}) {
  const { toast } = useToast();
  const [name, setName] = useState(initial?.name ?? "");
  const [kind, setKind] = useState(initial?.kind ?? "anthropic");
  const [baseUrl, setBaseUrl] = useState(initial?.base_url ?? "");
  const [secret, setSecret] = useState(initial?.secret ?? "");
  const [secretValue, setSecretValue] = useState("");
  const [models, setModels] = useState((initial?.models ?? []).join(", "));
  const [busy, setBusy] = useState(false);
  const [confirmBaseUrl, setConfirmBaseUrl] = useState(false);

  useEffect(() => {
    if (!open) return;
    setName(initial?.name ?? "");
    setKind(initial?.kind ?? "anthropic");
    setBaseUrl(initial?.base_url ?? "");
    setSecret(initial?.secret ?? "");
    setSecretValue("");
    setModels((initial?.models ?? []).join(", "));
    setBusy(false);
    setConfirmBaseUrl(false);
  }, [open, initial]);

  async function save() {
    const payload = {
      name: name.trim(),
      kind,
      base_url: baseUrl.trim(),
      secret: secret.trim().startsWith("secret://") ? secret.trim() : `secret://${secret.trim()}`,
      models: models
        .split(",")
        .map((v) => v.trim())
        .filter(Boolean),
      secret_value: secretValue.trim() || undefined,
    };
    if (!payload.name || !payload.base_url || !secret.trim()) {
      toast.error(tr("Name, base URL and secret name are required"));
      return;
    }
    if (initial && initial.base_url !== payload.base_url && !confirmBaseUrl) {
      setConfirmBaseUrl(true);
      return;
    }
    setBusy(true);
    const res = await api("/v1/providers", {
      method: "POST",
      body: JSON.stringify(payload),
    });
    setBusy(false);
    if (res.ok) {
      toast.success(tr("Provider saved"), {
        description: tr("If this uses a new secret destination, approve it in the menu bar."),
      });
      setConfirmBaseUrl(false);
      onOpenChange(false);
      onSaved();
    } else
      toast.error(res.error?.message ?? tr("Save failed"), {
        description: res.error?.next_action,
      });
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[540px]">
        <DialogHeader>
          <DialogTitle>{initial ? tr("Edit {name}", { name: initial.name }) : tr("Add provider")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <div className="grid grid-cols-2 gap-3">
            <FormRow label={tr("Name")}>
              <Input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="anthropic"
                disabled={Boolean(initial)}
              />
            </FormRow>
            <FormRow label={tr("Kind")}>
              <Select value={kind} onValueChange={(value) => setKind(value as ProviderEntry["kind"])}>
                <SelectTrigger>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="anthropic">Anthropic</SelectItem>
                  <SelectItem value="openai">OpenAI</SelectItem>
                  <SelectItem value="gemini">Gemini</SelectItem>
                </SelectContent>
              </Select>
            </FormRow>
          </div>
          <FormRow label={tr("Base URL")}>
            <Input
              value={baseUrl}
              onChange={(e) => setBaseUrl(e.target.value)}
              placeholder="https://api.anthropic.com"
            />
          </FormRow>
          <div className="grid grid-cols-2 gap-3">
            <FormRow label={tr("Key secret name")}>
              <Input
                value={secret}
                onChange={(e) => setSecret(e.target.value)}
                placeholder="ANTHROPIC_KEY"
                className="font-mono"
              />
            </FormRow>
            <FormRow label={initial ? tr("New key value (optional)") : tr("Key value")}>
              <PasswordInput
                value={secretValue}
                onChange={(e) => setSecretValue(e.target.value)}
                placeholder={initial ? tr("Leave blank to keep") : "sk-…"}
              />
            </FormRow>
          </div>
          <FormRow label={tr("Models")} hint={tr("Comma separated model IDs (optional)")}>
            <Input
              value={models}
              onChange={(e) => setModels(e.target.value)}
              placeholder="claude-sonnet-4-5, claude-haiku-4-5"
            />
          </FormRow>
          {confirmBaseUrl ? (
            <div className="rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">
              {tr("Your key {secret} will be sent to", {
                secret: secret.trim().startsWith("secret://") ? secret.trim() : `secret://${secret.trim()}`,
              })}{" "}
              <b>{baseUrl}</b>{" "}
              {tr("instead of {previous}. Saving requires a new destination approval in the menu bar.", {
                previous: initial?.base_url ?? "",
              })}
            </div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={() => void save()}>
            {confirmBaseUrl ? tr("Save with new endpoint") : tr("Save provider")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
