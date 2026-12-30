import { useEffect, useState } from "react";
import { Copy, MessageSquare, Plus, RefreshCw, Send, Trash2, UserPlus } from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { PasswordInput } from "@/components/ui/password-input";
import { Segmented } from "@/components/ui/segmented";
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Textarea } from "@/components/ui/textarea";
import {
  ConfirmDialog,
  DangerZone,
  DetailHeader,
  DetailSection,
  EmptyState,
  EntityCard,
  EntityGrid,
  ErrorCallout,
  FormRow,
  PageHeader,
  PathLine,
  SearchField,
  SectionCard,
  SettingRow,
  SkeletonCards,
  StatusPill,
  localizeStatusLabel,
  toneForStatus,
} from "@/components/AppUi";
import { ChannelBrandIcon } from "@/components/BrandIcons";
import { PairOwnerDialog } from "@/pages/channels/PairOwnerDialog";
import { copyText, formatRelative, navigate, useApi, useFilter, useQueryState } from "@/lib/hooks";
import { buildResumeCommand } from "@/lib/resume";
import { errorMessage } from "@/lib/api/errors";
import type { ChannelConfig, ChannelStatus, ChannelSummary, ProviderEntry, RemoteSessionItem } from "@/types";

export function ChannelsPage({ channelUid }: { channelUid?: string }) {
  if (channelUid) return <ChannelDetailPage uid={channelUid} />;
  return <ChannelsListPage />;
}

function ChannelsListPage() {
  const { toast } = useToast();
  const [q, setQ] = useQueryState("q");
  const channels = useApi<{ channels: ChannelSummary[] }>("/v1/channels");
  const [addOpen, setAddOpen] = useState(false);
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

  const list = useFilter(channels.data?.channels ?? [], q, (c) => [c.name, c.uid, c.channel_type, c.health_state]);

  async function createChannel() {
    if (!name.trim()) {
      toast.error(tr("Channel name is required"));
      return;
    }
    setBusy(true);
    const ensureSecret = async (secretName: string, value: string) => {
      if (!secretName.trim() || !value.trim()) return;
      const res = await api("/v1/secrets", {
        method: "POST",
        body: JSON.stringify({ name: secretName.trim(), value: value.trim() }),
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
        setAddOpen(false);
        setName("");
        setTokenSecret("");
        setTokenValue("");
        setAppId("");
        setAppSecret("");
        setAppSecretValue("");
        setBridgeCommand("");
        setBridgeArgs("");
        await channels.reload();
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
    <div>
      <PageHeader
        title={tr("Channels")}
        subtitle={tr("Chat channels bridging conversations to your local coding agents.")}
        actions={
          <Button size="sm" onClick={() => setAddOpen(true)}>
            <Plus /> {tr("Add channel")}
          </Button>
        }
        toolbar={<SearchField value={q} onChange={setQ} placeholder={tr("Search channels…")} />}
      />
      <ErrorCallout error={channels.error} onRetry={() => void channels.reload()} />
      {channels.loading && !channels.data ? <SkeletonCards count={4} /> : null}
      {channels.data ? (
        <EntityGrid>
          {list.map((channel) => (
            <EntityCard
              key={channel.uid}
              icon={<ChannelBrandIcon channelType={channel.channel_type} size={18} />}
              title={channel.name}
              subtitle={`${channel.channel_type} · ${channel.uid}`}
              pill={
                <StatusPill
                  tone={toneForStatus(channel.health_state)}
                  label={localizeStatusLabel(channel.health_state)}
                  title={channel.health_detail}
                />
              }
              rows={[
                { label: tr("Owners"), value: String(channel.paired_owners) },
                { label: tr("Enabled"), value: channel.enabled ? tr("On") : tr("Off") },
              ]}
              onClick={() => navigate(`/channels/${channel.uid}`)}
            />
          ))}
          {list.length === 0 && q ? (
            <EmptyState
              className="entity-grid-span"
              title={tr('No channels match "{q}"', { q })}
              action={
                <Button size="sm" onClick={() => setQ("")}>
                  {tr("Clear search")}
                </Button>
              }
            />
          ) : null}
          {list.length === 0 && !q ? (
            <EmptyState
              className="entity-grid-span"
              icon={<MessageSquare className="size-5" />}
              title={tr("No channels yet")}
              description={tr(
                "Connect Telegram, SeaTalk or a local external bridge plugin to chat with your agents from any device.",
              )}
              action={
                <Button size="sm" onClick={() => setAddOpen(true)}>
                  <Plus /> {tr("Add channel")}
                </Button>
              }
            />
          ) : null}
        </EntityGrid>
      ) : null}

      <Dialog open={addOpen} onOpenChange={setAddOpen}>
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
            <Button variant="ghost" onClick={() => setAddOpen(false)}>
              {tr("Cancel")}
            </Button>
            <Button loading={busy} onClick={() => void createChannel()}>
              {tr("Add channel")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function ChannelDetailPage({ uid }: { uid: string }) {
  const { toast } = useToast();
  const channels = useApi<{ channels: ChannelSummary[] }>("/v1/channels");
  const status = useApi<ChannelStatus>(`/v1/channels/${encodeURIComponent(uid)}/status`);
  const config = useApi<{ config: ChannelConfig; revision: string }>(`/v1/channels/${encodeURIComponent(uid)}/config`);
  const sessions = useApi<{ sessions: RemoteSessionItem[] }>(
    `/v1/sessions?limit=200&channel_uid=${encodeURIComponent(uid)}`,
  );
  const providers = useApi<{ providers: ProviderEntry[] }>("/v1/providers");
  const [pairOpen, setPairOpen] = useState(false);
  const [pairCode, setPairCode] = useState<string | null>(null);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [saveBusy, setSaveBusy] = useState(false);
  const [draft, setDraft] = useState<ChannelConfig | null>(null);
  const [revision, setRevision] = useState("");
  const [conflict, setConflict] = useState<string | null>(null);
  const [sessionQuery, setSessionQuery] = useState("");

  useEffect(() => {
    if (config.data?.config) {
      setDraft(config.data.config);
      setRevision(config.data.revision);
    }
  }, [config.data]);

  useEffect(() => {
    if (!pairOpen || !pairCode) return;
    const timer = setInterval(async () => {
      const res = await api<ChannelStatus>(`/v1/channels/${encodeURIComponent(uid)}/status`);
      if (res.ok && res.data) {
        const current = res.data.people.length;
        const previous = status.data?.people.length ?? 0;
        if (current > previous) {
          toast.success(tr("Owner paired"));
          setPairOpen(false);
          setPairCode(null);
          await status.reload();
        }
      }
    }, 2000);
    return () => clearInterval(timer);
  }, [pairOpen, pairCode, status.data]);

  const summary = channels.data?.channels.find((channel) => channel.uid === uid);
  const channel = status.data;
  const visibleSessions = useFilter(sessions.data?.sessions ?? [], sessionQuery, (session) => [
    session.title,
    session.agent,
    session.id,
    session.place?.chat_kind ?? "",
  ]);

  async function issuePairing() {
    const res = await api<{ code: string }>(`/v1/channels/${encodeURIComponent(uid)}/pair`, {
      method: "POST",
      body: "{}",
    });
    if (res.ok && res.data) {
      setPairCode(res.data.code);
      setPairOpen(true);
    } else toast.error(res.error?.message ?? tr("Pairing failed"));
  }

  async function unpair(senderId: string) {
    const res = await api(`/v1/channels/${encodeURIComponent(uid)}/unpair`, {
      method: "POST",
      body: JSON.stringify({ sender_id: senderId }),
    });
    if (res.ok) {
      toast.success(tr("Owner removed"));
      await status.reload();
    } else toast.error(res.error?.message ?? tr("Unpair failed"));
  }

  async function sendTest() {
    const res = await api("/v1/channels/notify", {
      method: "POST",
      body: JSON.stringify({ text: tr("Axrel test message"), channel: uid }),
    });
    if (res.ok) toast.success(tr("Test message sent"));
    else toast.error(res.error?.message ?? tr("Send failed"), { description: res.error?.next_action });
  }

  async function restart() {
    const res = await api(`/v1/channels/${encodeURIComponent(uid)}/restart`, { method: "POST", body: "{}" });
    if (res.ok) {
      toast.success(tr("Channel restarted"));
      await status.reload();
    } else toast.error(res.error?.message ?? tr("Restart failed"));
  }

  async function saveConfig(restartAfter = false) {
    if (!draft) return;
    setSaveBusy(true);
    setConflict(null);
    const res = await api(`/v1/channels/${encodeURIComponent(uid)}/config`, {
      method: "POST",
      body: JSON.stringify({ config: draft, revision }),
    });
    setSaveBusy(false);
    if (res.ok) {
      toast.success(restartAfter ? tr("Channel saved") : tr("Settings saved"));
      const parsed = res.data as unknown as { revision?: string } | undefined;
      if (parsed?.revision) setRevision(parsed.revision);
      await config.reload();
      await channels.reload();
      await status.reload();
    } else if (res.status === 409) {
      setConflict(res.error?.message ?? tr("channels.toml changed outside Axrel"));
    } else {
      toast.error(res.error?.message ?? tr("Save failed"), { description: res.error?.next_action });
    }
  }

  async function removeChannel() {
    const res = await api(`/v1/channels/${encodeURIComponent(uid)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success(tr("Channel removed"));
      navigate("/channels");
    } else toast.error(res.error?.message ?? tr("Delete failed"));
  }

  const [unpairTarget, setUnpairTarget] = useState<string | null>(null);

  if ((channels.loading && !summary) || (config.loading && !draft)) return <SkeletonCards count={2} />;
  if (!summary || !draft) {
    return (
      <div>
        <DetailHeader title={tr("Channel not found")} onBack={() => navigate("/channels")} />
        <ErrorCallout
          error={
            channels.error ??
            config.error ?? { error_code: "channel_not_found", message: tr("Channel not found: {uid}", { uid }) }
          }
        />
      </div>
    );
  }

  const update = <K extends keyof ChannelConfig>(key: K, value: ChannelConfig[K]) =>
    setDraft({ ...draft, [key]: value });
  const healthState = channel?.health_state ?? summary.health_state;

  return (
    <div>
      <DetailHeader
        icon={<ChannelBrandIcon channelType={summary.channel_type} size={18} />}
        title={summary.name}
        subtitle={`${summary.channel_type} · ${summary.uid}`}
        pill={
          <StatusPill
            tone={toneForStatus(healthState)}
            label={localizeStatusLabel(healthState)}
            title={channel?.health_detail}
          />
        }
        onBack={() => navigate("/channels")}
        actions={
          <>
            <Button size="sm" variant="ghost" onClick={() => void restart()}>
              <RefreshCw /> {tr("Restart")}
            </Button>
            <Button size="sm" variant="outline" onClick={() => void issuePairing()}>
              <UserPlus /> {tr("Pair owner")}
            </Button>
            <Button size="sm" onClick={() => void sendTest()}>
              <Send /> {tr("Send test")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={status.error ?? config.error} onRetry={() => void status.reload()} />
      {channel && toneForStatus(channel.health_state) !== "ok" ? (
        <div className="mb-4 flex items-start gap-2 rounded-xl border border-warning/25 bg-warning-soft px-3.5 py-2.5 text-xs text-warning">
          <span className="mt-1 size-1.5 shrink-0 rounded-full bg-current" />
          <div>
            {channel.health_detail || localizeStatusLabel(channel.health_state)}
            {channel.diagnostics.length ? ` · ${channel.diagnostics.join(" · ")}` : ""}
          </div>
        </div>
      ) : null}

      <Tabs defaultValue="overview">
        <TabsList>
          <TabsTrigger value="overview">{tr("Overview")}</TabsTrigger>
          <TabsTrigger value="settings">{tr("Settings")}</TabsTrigger>
        </TabsList>
        <TabsContent value="overview">
          <DetailSection title={tr("Owners")}>
            {(channel?.people ?? []).length === 0 ? (
              <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">
                {tr("No paired owners yet.")}
              </div>
            ) : (
              <div className="list-panel">
                {(channel?.people ?? []).map((person) => (
                  <div
                    key={`${person.chat_id}:${person.sender_id}`}
                    className="list-row flex items-center gap-3 border-b border-border-subtle px-3 py-2.5 text-xs last:border-0"
                  >
                    <span className="font-label">{person.display_name}</span>
                    <span className="mono-wrap truncate text-text-muted">
                      {tr("chat {chatId} · sender {senderId}", { chatId: person.chat_id, senderId: person.sender_id })}
                    </span>
                    <span className="ml-auto shrink-0 text-text-subtle">{formatRelative(person.paired_at)}</span>
                    <Button
                      size="sm"
                      variant="ghost"
                      className="text-danger hover:bg-danger-soft/60"
                      onClick={() => setUnpairTarget(person.sender_id)}
                    >
                      {tr("Remove")}
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </DetailSection>

          <DetailSection
            title={tr("Conversations · {count}", { count: visibleSessions.length })}
            action={
              <SearchField value={sessionQuery} onChange={setSessionQuery} placeholder={tr("Search sessions…")} />
            }
          >
            {visibleSessions.length === 0 ? (
              <EmptyState
                icon={<MessageSquare className="size-5" />}
                title={sessionQuery ? tr("No conversations match") : tr("No conversations yet")}
                description={tr("Conversations started through this channel appear here with their agent session.")}
              />
            ) : (
              <div className="list-panel">
                {visibleSessions.map((session) => (
                  <div
                    key={session.id}
                    className="list-row flex items-center gap-3 border-b border-border-subtle px-3 py-2.5 last:border-0"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="truncate text-xs font-label">{session.title || session.native_session_id}</div>
                      <div className="truncate text-2xs text-text-muted">
                        {session.agent} · {session.place?.chat_kind} · {session.place?.chat_id} ·{" "}
                        {formatRelative(session.updated_at)}
                      </div>
                    </div>
                    <Button
                      size="sm"
                      variant="ghost"
                      title={tr("Copy resume command")}
                      onClick={() =>
                        void copyText(buildResumeCommand(session)).then((ok) =>
                          toast.success(ok ? tr("Resume command copied") : tr("Copy failed")),
                        )
                      }
                    >
                      <Copy /> {tr("Resume")}
                    </Button>
                  </div>
                ))}
              </div>
            )}
          </DetailSection>
        </TabsContent>

        <TabsContent value="settings">
          {conflict ? (
            <ErrorCallout
              error={{
                error_code: "config_file_stale",
                message: conflict,
                next_action: tr("Reload the channel configuration and re-apply changes"),
              }}
              title={tr("channels.toml changed outside Axrel")}
              extra={
                <Button size="sm" variant="outline" onClick={() => void config.reload()}>
                  {tr("Reload")}
                </Button>
              }
            />
          ) : null}
          <div className="grid gap-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="text-[11.5px] text-text-muted">
                {tr("Stored on this Mac only (local/channels.toml · not synced)")}
              </div>
              <Button size="sm" loading={saveBusy} onClick={() => void saveConfig(true)}>
                {tr("Save")}
              </Button>
            </div>
            <SectionCard title={tr("Connection")}>
              <FormRow label={tr("Name")}>
                <Input value={draft.name} onChange={(e) => update("name", e.target.value)} />
              </FormRow>
              {draft.channel_type === "telegram" ? (
                <>
                  <FormRow label={tr("Bot token (secret:// reference)")}>
                    <Input
                      value={draft.bot_token_secret ?? ""}
                      onChange={(e) => update("bot_token_secret", e.target.value || null)}
                      className="font-mono"
                    />
                  </FormRow>
                  <FormRow label={tr("API base URL")}>
                    <Input
                      value={draft.api_base_url ?? ""}
                      onChange={(e) => update("api_base_url", e.target.value || null)}
                      placeholder="https://api.telegram.org"
                    />
                  </FormRow>
                </>
              ) : null}
              {draft.channel_type === "seatalk" ? (
                <>
                  <FormRow label={tr("App ID")}>
                    <Input value={draft.app_id ?? ""} onChange={(e) => update("app_id", e.target.value || null)} />
                  </FormRow>
                  <FormRow label={tr("App secret (secret:// reference)")}>
                    <Input
                      value={draft.app_secret_ref ?? ""}
                      onChange={(e) => update("app_secret_ref", e.target.value || null)}
                      className="font-mono"
                    />
                  </FormRow>
                  <FormRow label={tr("SDK folder")}>
                    <Input value={draft.sdk_dir ?? ""} onChange={(e) => update("sdk_dir", e.target.value || null)} />
                  </FormRow>
                </>
              ) : null}
              {draft.channel_type === "external_bridge" ? (
                <>
                  <FormRow label={tr("Bridge command")}>
                    <Input
                      value={draft.bridge_command ?? ""}
                      onChange={(e) => update("bridge_command", e.target.value || null)}
                    />
                  </FormRow>
                  <FormRow label={tr("Bridge args")}>
                    <Input
                      value={draft.bridge_args.join(" ")}
                      onChange={(e) => update("bridge_args", e.target.value.split(/\s+/).filter(Boolean))}
                    />
                  </FormRow>
                </>
              ) : null}
              <SettingRow title={tr("Enabled")}>
                <Switch checked={draft.enabled} onCheckedChange={(checked) => update("enabled", checked)} />
              </SettingRow>
            </SectionCard>

            <SectionCard title={tr("Receiving messages")}>
              <div className="grid gap-x-6 sm:grid-cols-2">
                <SettingRow title={tr("Require @mention in groups")}>
                  <Switch
                    checked={draft.require_mention}
                    onCheckedChange={(checked) => update("require_mention", checked)}
                  />
                </SettingRow>
                <SettingRow title={tr("Let non-owners ask in groups")}>
                  <Switch
                    checked={draft.others_can_ask}
                    onCheckedChange={(checked) => update("others_can_ask", checked)}
                  />
                </SettingRow>
              </div>
            </SectionCard>

            <SectionCard title={tr("Replies & conversations")}>
              <FormRow label={tr("Direct reply style")}>
                <Textarea
                  value={draft.direct_reply_style}
                  maxLength={6000}
                  onChange={(e) => update("direct_reply_style", e.target.value)}
                  className="min-h-[90px]"
                />
              </FormRow>
              <FormRow label={tr("Group reply style")}>
                <Textarea
                  value={draft.group_reply_style}
                  maxLength={6000}
                  onChange={(e) => update("group_reply_style", e.target.value)}
                  className="min-h-[90px]"
                />
              </FormRow>
              <div className="grid grid-cols-2 gap-3">
                <FormRow label={tr("Start new conversation after idle (hours; 0 = never)")}>
                  <Input
                    type="number"
                    min={0}
                    max={8760}
                    step={0.5}
                    value={draft.new_conversation_after_idle_hours}
                    onChange={(e) => update("new_conversation_after_idle_hours", Number(e.target.value))}
                  />
                </FormRow>
                <FormRow label={tr("Default agent")}>
                  <Select value={draft.default_agent} onValueChange={(value) => update("default_agent", value)}>
                    <SelectTrigger>
                      <SelectValue />
                    </SelectTrigger>
                    <SelectContent>
                      <SelectItem value="claude">Claude Code</SelectItem>
                      <SelectItem value="codex">Codex</SelectItem>
                    </SelectContent>
                  </Select>
                </FormRow>
              </div>
            </SectionCard>

            <details className="rounded-xl border border-border bg-surface-raised/60 px-3.5 py-2.5">
              <summary className="cursor-pointer select-none text-xs font-label text-text-muted hover:text-text">
                {tr("Advanced settings")}
              </summary>
              <div className="mt-3 grid gap-4">
                <div className="grid grid-cols-2 gap-3">
                  <FormRow label={tr("Wait after text message (s)")}>
                    <Input
                      type="number"
                      min={0}
                      max={60}
                      step={0.1}
                      value={draft.wait_after_text_seconds}
                      onChange={(e) => update("wait_after_text_seconds", Number(e.target.value))}
                    />
                  </FormRow>
                  <FormRow label={tr("Wait after forwarded batch (s)")}>
                    <Input
                      type="number"
                      min={0}
                      max={60}
                      step={0.1}
                      value={draft.wait_after_forward_seconds}
                      onChange={(e) => update("wait_after_forward_seconds", Number(e.target.value))}
                    />
                  </FormRow>
                </div>

                <SectionCard title={tr("Working directories")}>
                  <div className="grid gap-2">
                    {draft.directories.map((dir, index) => (
                      <div key={`${dir}:${index}`} className="flex items-center gap-2">
                        <Input
                          value={dir}
                          onChange={(e) => {
                            const next = [...draft.directories];
                            next[index] = e.target.value;
                            update("directories", next);
                          }}
                          className="font-mono text-xs"
                        />
                        <Button
                          size="icon-sm"
                          variant="ghost"
                          aria-label={tr("Remove directory")}
                          onClick={() =>
                            update(
                              "directories",
                              draft.directories.filter((_, i) => i !== index),
                            )
                          }
                        >
                          <Trash2 />
                        </Button>
                      </div>
                    ))}
                    <Button
                      size="sm"
                      variant="outline"
                      className="w-fit"
                      onClick={() => update("directories", [...draft.directories, "/"])}
                      disabled={draft.directories.length >= 32}
                    >
                      <Plus /> {tr("Add folder")}
                    </Button>
                  </div>
                </SectionCard>

                <SectionCard title={tr("Voice transcription")}>
                  <div className="grid grid-cols-2 gap-3">
                    <FormRow label={tr("Provider")}>
                      <Select
                        value={draft.transcribe_provider ?? "off"}
                        onValueChange={(value) => update("transcribe_provider", value === "off" ? null : value)}
                      >
                        <SelectTrigger>
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="off">{tr("Off")}</SelectItem>
                          {(providers.data?.providers ?? [])
                            .filter((p) => p.enabled !== false)
                            .map((p) => (
                              <SelectItem key={p.name} value={p.name}>
                                {p.name}
                              </SelectItem>
                            ))}
                        </SelectContent>
                      </Select>
                    </FormRow>
                    <FormRow label={tr("Model")}>
                      <Input
                        value={draft.transcribe_model ?? ""}
                        onChange={(e) => update("transcribe_model", e.target.value || null)}
                        placeholder="gpt-4o-mini-transcribe"
                      />
                    </FormRow>
                  </div>
                </SectionCard>

                <div className="panel flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 text-xs">
                  <span className="text-text-muted">{tr("Advanced escape hatch (not the primary editor)")}</span>
                  <PathLine value="~/.axrel/local/channels.toml" className="max-w-[260px]" />
                </div>
              </div>
            </details>

            <DangerZone
              description={tr(
                "Stops channel tasks and removes this machine's config and pairing. Channel history stays in runs.db.",
              )}
              action={
                <Button size="sm" variant="danger" onClick={() => setDeleteOpen(true)}>
                  <Trash2 /> {tr("Delete channel…")}
                </Button>
              }
            />
          </div>
        </TabsContent>
      </Tabs>

      <PairOwnerDialog
        open={pairOpen}
        onOpenChange={setPairOpen}
        pairCode={pairCode}
        onRegenerate={() => void issuePairing()}
      />

      <ConfirmDialog
        open={unpairTarget !== null}
        onOpenChange={(open) => {
          if (!open) setUnpairTarget(null);
        }}
        title={tr("Remove paired owner?")}
        description={tr("This sender will lose owner permissions on this channel until paired again.")}
        confirmLabel={tr("Remove owner")}
        onConfirm={async () => {
          if (unpairTarget) await unpair(unpairTarget);
          setUnpairTarget(null);
        }}
      />
      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={tr('Delete channel "{name}"?', { name: summary.name })}
        description={tr(
          "Stops its runtime, removes local config and pairing. Historical conversations stay resumable from runs.db.",
        )}
        confirmLabel={tr("Delete channel")}
        onConfirm={() => void removeChannel()}
      />
    </div>
  );
}
