import { useState } from "react";
import { api } from "@/api";
import { FormRow } from "@/components/AppUi";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import { Segmented } from "@/components/ui/segmented";
import { useToast } from "@/components/ui/toast";
import { tr } from "@/i18n";
import { errorMessage } from "@/lib/api/errors";
import { navigate } from "@/lib/hooks";
import type { ChannelConfig, ChannelSummary } from "@/types";

export function AddChannelDialog({
  open,
  onOpenChange,
  onCreated,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCreated: () => Promise<void>;
}) {
  const { toast } = useToast();
  const [name, setName] = useState("");
  const [type, setType] = useState("telegram");
  const [tokenSecret, setTokenSecret] = useState("");
  const [tokenValue, setTokenValue] = useState("");
  const [appId, setAppId] = useState("");
  const [appSecret, setAppSecret] = useState("");
  const [appSecretValue, setAppSecretValue] = useState("");
  const [bridgeCommand, setBridgeCommand] = useState("");
  const [bridgeArgs, setBridgeArgs] = useState("");
  const [busy, setBusy] = useState(false);

  async function createChannel() {
    if (!name.trim()) {
      toast.error(tr("Channel name is required"));
      return;
    }
    setBusy(true);
    const ensureSecret = async (secretName: string, value: string) => {
      const normalized = secretName.replace(/^secret:\/\//, "").trim();
      if (!normalized || !value.trim()) return;
      const res = await api("/v1/secrets", {
        method: "POST",
        body: JSON.stringify({ name: normalized, value: value.trim() }),
      });
      if (!res.ok) throw new Error(res.error?.message ?? tr("Secret store failed"));
    };
    try {
      if (type === "telegram") await ensureSecret(tokenSecret, tokenValue);
      if (type === "seatalk") await ensureSecret(appSecret, appSecretValue);
      const config: Partial<ChannelConfig> = {
        uid: "",
        name: name.trim(),
        channel_type: type,
        enabled: true,
        default_agent: "claude",
        require_mention: true,
        others_can_ask: false,
        wait_after_text_seconds: 1.5,
        wait_after_forward_seconds: 5,
        new_conversation_after_idle_hours: 24,
        directories: [],
        direct_reply_style: "",
        group_reply_style: "",
        bot_token_secret:
          type === "telegram" && tokenSecret.trim()
            ? `secret://${tokenSecret.replace(/^secret:\/\//, "").trim()}`
            : null,
        app_id: type === "seatalk" ? appId.trim() : null,
        app_secret_ref:
          type === "seatalk" && appSecret.trim() ? `secret://${appSecret.replace(/^secret:\/\//, "").trim()}` : null,
        bridge_command: type === "external_bridge" ? bridgeCommand.trim() : null,
        bridge_args: type === "external_bridge" ? bridgeArgs.split(/\s+/).filter(Boolean) : [],
      };
      const res = await api<ChannelSummary>("/v1/channels", { method: "POST", body: JSON.stringify(config) });
      if (res.ok && res.data) {
        toast.success(tr("Channel {name} created", { name: res.data.name }));
        onOpenChange(false);
        setName("");
        setTokenSecret("");
        setTokenValue("");
        setAppId("");
        setAppSecret("");
        setAppSecretValue("");
        setBridgeCommand("");
        setBridgeArgs("");
        await onCreated();
        navigate(`/channels/${res.data.uid}`);
      } else {
        toast.error(res.error?.message ?? tr("Create failed"), { description: res.error?.next_action });
      }
    } catch (err) {
      toast.error(errorMessage(err, tr("Create failed")));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[520px] max-h-[85vh] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{tr("Add channel")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label={tr("Name")}>
            <Input value={name} onChange={(e) => setName(e.target.value)} placeholder="ops-bot" />
          </FormRow>
          <FormRow label={tr("Type")}>
            <Segmented
              label={tr("Channel type")}
              value={type}
              options={[
                { value: "telegram", label: "Telegram" },
                { value: "seatalk", label: "SeaTalk" },
                { value: "external_bridge", label: tr("External bridge") },
              ]}
              onChange={setType}
            />
          </FormRow>
          {type === "telegram" ? (
            <>
              <FormRow label={tr("Bot token secret name")}>
                <Input
                  value={tokenSecret}
                  onChange={(e) => setTokenSecret(e.target.value)}
                  placeholder="TG_OPS_BOT"
                  className="font-mono"
                />
              </FormRow>
              <FormRow label={tr("Bot token value")}>
                <PasswordInput
                  value={tokenValue}
                  onChange={(e) => setTokenValue(e.target.value)}
                  placeholder="123456:ABC…"
                />
              </FormRow>
            </>
          ) : null}
          {type === "seatalk" ? (
            <>
              <FormRow label={tr("App ID")}>
                <Input value={appId} onChange={(e) => setAppId(e.target.value)} />
              </FormRow>
              <div className="grid grid-cols-2 gap-3">
                <FormRow label={tr("App secret name")}>
                  <Input
                    value={appSecret}
                    onChange={(e) => setAppSecret(e.target.value)}
                    placeholder="SEATALK_SECRET"
                    className="font-mono"
                  />
                </FormRow>
                <FormRow label={tr("App secret value")}>
                  <PasswordInput value={appSecretValue} onChange={(e) => setAppSecretValue(e.target.value)} />
                </FormRow>
              </div>
            </>
          ) : null}
          {type === "external_bridge" ? (
            <>
              <FormRow label={tr("Bridge command")}>
                <Input
                  value={bridgeCommand}
                  onChange={(e) => setBridgeCommand(e.target.value)}
                  placeholder="/usr/local/bin/my-bridge"
                />
              </FormRow>
              <FormRow label={tr("Bridge args")} hint={tr("Space separated")}>
                <Input value={bridgeArgs} onChange={(e) => setBridgeArgs(e.target.value)} />
              </FormRow>
              <div className="rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">
                {tr("Runs a local program with Axrel's environment allowlist and zero Keychain access.")}
              </div>
            </>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={() => void createChannel()}>
            {tr("Add channel")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
