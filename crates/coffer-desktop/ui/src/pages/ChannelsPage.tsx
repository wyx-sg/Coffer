import { useEffect, useState, type ReactNode } from "react";
import { Copy, MessageSquare, Plus, RefreshCw, Send, Trash2, UserPlus } from "lucide-react";
import { api } from "@/api";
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
  SkeletonCards,
  StatusPill,
  toneForStatus,
} from "@/components/AppUi";
import { copyText, formatRelative, navigate, useApi, useFilter, useQueryState } from "@/lib/hooks";
import type {
  ChannelConfig,
  ChannelStatus,
  ChannelSummary,
  ProviderEntry,
  RemoteSessionItem,
} from "@/types";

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
      toast.error("Channel name is required");
      return;
    }
    setBusy(true);
    const ensureSecret = async (secretName: string, value: string) => {
      if (!secretName.trim() || !value.trim()) return;
      const res = await api("/v1/secrets", {
        method: "POST",
        body: JSON.stringify({ name: secretName.trim(), value: value.trim() }),
      });
      if (!res.ok) throw new Error(res.error?.message ?? "Secret store failed");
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
        others_can_ask: true,
        wait_after_text_seconds: 1.5,
        wait_after_forward_seconds: 5,
        new_conversation_after_idle_hours: 24,
        directories: [],
        direct_reply_style: "",
        group_reply_style: "",
        bot_token_secret: type === "telegram" && tokenSecret.trim() ? `secret://${tokenSecret.replace(/^secret:\/\//, "").trim()}` : null,
        app_id: type === "seatalk" ? appId.trim() : null,
        app_secret_ref: type === "seatalk" && appSecret.trim() ? `secret://${appSecret.replace(/^secret:\/\//, "").trim()}` : null,
        bridge_command: type === "external_bridge" ? bridgeCommand.trim() : null,
        bridge_args: type === "external_bridge" ? bridgeArgs.split(/\s+/).filter(Boolean) : [],
      };
      const res = await api<ChannelSummary>("/v1/channels", { method: "POST", body: JSON.stringify(config) });
      if (res.ok && res.data) {
        toast.success(`Channel ${res.data.name} created`);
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
        toast.error(res.error?.message ?? "Create failed", { description: res.error?.next_action });
      }
    } catch (err) {
      toast.error(err instanceof Error ? err.message : "Create failed");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div>
      <PageHeader
        title="Channels"
        subtitle="Chat channels bridging conversations to your local coding agents."
        actions={
          <>
            <SearchField value={q} onChange={setQ} placeholder="Search channels…" />
            <Button size="sm" onClick={() => setAddOpen(true)}><Plus /> Add channel</Button>
          </>
        }
      />
      <ErrorCallout error={channels.error} onRetry={() => void channels.reload()} />
      {channels.loading && !channels.data ? <SkeletonCards count={4} /> : null}
      {channels.data ? (
        <EntityGrid>
          {list.map((channel) => (
            <EntityCard
              key={channel.uid}
              icon={<MessageSquare className="size-4" />}
              title={channel.name}
              subtitle={`${channel.channel_type} · ${channel.uid}`}
              pill={<StatusPill tone={toneForStatus(channel.health_state)} label={channel.health_state.replace(/_/g, " ")} title={channel.health_detail} />}
              rows={[
                { label: "Type", value: channel.channel_type },
                { label: "Owners", value: String(channel.paired_owners) },
                { label: "Health", value: channel.health_state.replace(/_/g, " ") },
                { label: "Enabled", value: channel.enabled ? "On" : "Off" },
              ]}
              onClick={() => navigate(`/channels/${channel.uid}`)}
            />
          ))}
          {list.length === 0 && q ? (
            <EmptyState className="entity-grid-span" title={`No channels match "${q}"`} action={<Button size="sm" onClick={() => setQ("")}>Clear search</Button>} />
          ) : null}
          {list.length === 0 && !q ? (
            <EmptyState
              className="entity-grid-span"
              icon={<MessageSquare className="size-5" />}
              title="No channels yet"
              description="Connect Telegram, SeaTalk or a local external bridge plugin to chat with your agents from any device."
              action={<Button size="sm" onClick={() => setAddOpen(true)}><Plus /> Add channel</Button>}
            />
          ) : null}
        </EntityGrid>
      ) : null}

      <Dialog open={addOpen} onOpenChange={setAddOpen}>
        <DialogContent className="max-w-[520px] max-h-[85vh] overflow-y-auto">
          <DialogHeader><DialogTitle>Add channel</DialogTitle></DialogHeader>
          <div className="grid gap-3">
            <FormRow label="Name"><Input value={name} onChange={(e) => setName(e.target.value)} placeholder="ops-bot" /></FormRow>
            <FormRow label="Type">
              <Segmented
                label="Channel type"
                value={type}
                options={[{ value: "telegram", label: "Telegram" }, { value: "seatalk", label: "SeaTalk" }, { value: "external_bridge", label: "External bridge" }]}
                onChange={setType}
              />
            </FormRow>
            {type === "telegram" ? (
              <>
                <FormRow label="Bot token secret name"><Input value={tokenSecret} onChange={(e) => setTokenSecret(e.target.value)} placeholder="TG_OPS_BOT" className="font-mono" /></FormRow>
                <FormRow label="Bot token value"><PasswordInput value={tokenValue} onChange={(e) => setTokenValue(e.target.value)} placeholder="123456:ABC…" /></FormRow>
              </>
            ) : null}
            {type === "seatalk" ? (
              <>
                <FormRow label="App ID"><Input value={appId} onChange={(e) => setAppId(e.target.value)} /></FormRow>
                <div className="grid grid-cols-2 gap-3">
                  <FormRow label="App secret name"><Input value={appSecret} onChange={(e) => setAppSecret(e.target.value)} placeholder="SEATALK_SECRET" className="font-mono" /></FormRow>
                  <FormRow label="App secret value"><PasswordInput value={appSecretValue} onChange={(e) => setAppSecretValue(e.target.value)} /></FormRow>
                </div>
              </>
            ) : null}
            {type === "external_bridge" ? (
              <>
                <FormRow label="Bridge command"><Input value={bridgeCommand} onChange={(e) => setBridgeCommand(e.target.value)} placeholder="/usr/local/bin/my-bridge" /></FormRow>
                <FormRow label="Bridge args" hint="Space separated"><Input value={bridgeArgs} onChange={(e) => setBridgeArgs(e.target.value)} /></FormRow>
                <div className="rounded-lg bg-warning-soft px-3 py-2 text-xs text-warning">Runs a local program with Coffer's environment allowlist and zero Keychain access.</div>
              </>
            ) : null}
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setAddOpen(false)}>Cancel</Button>
            <Button loading={busy} onClick={() => void createChannel()}>Add channel</Button>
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
  const sessions = useApi<{ sessions: RemoteSessionItem[] }>(`/v1/sessions?limit=200&channel_uid=${encodeURIComponent(uid)}`);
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
          toast.success("Owner paired");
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
    const res = await api<{ code: string }>(`/v1/channels/${encodeURIComponent(uid)}/pair`, { method: "POST", body: "{}" });
    if (res.ok && res.data) {
      setPairCode(res.data.code);
      setPairOpen(true);
    } else toast.error(res.error?.message ?? "Pairing failed");
  }

  async function unpair(senderId: string) {
    const res = await api(`/v1/channels/${encodeURIComponent(uid)}/unpair`, { method: "POST", body: JSON.stringify({ sender_id: senderId }) });
    if (res.ok) {
      toast.success("Owner removed");
      await status.reload();
    } else toast.error(res.error?.message ?? "Unpair failed");
  }

  async function sendTest() {
    const res = await api("/v1/channels/notify", { method: "POST", body: JSON.stringify({ text: "Coffer test message", channel: uid }) });
    if (res.ok) toast.success("Test message sent");
    else toast.error(res.error?.message ?? "Send failed", { description: res.error?.next_action });
  }

  async function restart() {
    const res = await api(`/v1/channels/${encodeURIComponent(uid)}/restart`, { method: "POST", body: "{}" });
    if (res.ok) {
      toast.success("Channel restarted");
      await status.reload();
    } else toast.error(res.error?.message ?? "Restart failed");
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
      toast.success(restartAfter ? "Channel saved" : "Settings saved");
      const parsed = res.data as unknown as { revision?: string } | undefined;
      if (parsed?.revision) setRevision(parsed.revision);
      await config.reload();
      await channels.reload();
      await status.reload();
    } else if (res.status === 409) {
      setConflict(res.error?.message ?? "channels.toml changed outside Coffer");
    } else {
      toast.error(res.error?.message ?? "Save failed", { description: res.error?.next_action });
    }
  }

  async function removeChannel() {
    const res = await api(`/v1/channels/${encodeURIComponent(uid)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success("Channel removed");
      navigate("/channels");
    } else toast.error(res.error?.message ?? "Delete failed");
  }

  if (channels.loading && !summary) return <SkeletonCards count={2} />;
  if (!summary || !draft) {
    return (
      <div>
        <DetailHeader title="Channel not found" onBack={() => navigate("/channels")} />
        <ErrorCallout error={channels.error ?? config.error ?? { error_code: "channel_not_found", message: `Channel not found: ${uid}` }} />
      </div>
    );
  }

  const update = <K extends keyof ChannelConfig>(key: K, value: ChannelConfig[K]) => setDraft({ ...draft, [key]: value });
  const healthState = channel?.health_state ?? summary.health_state;

  return (
    <div>
      <DetailHeader
        icon={<MessageSquare className="size-4" />}
        title={summary.name}
        subtitle={`${summary.channel_type} · ${summary.uid}`}
        pill={<StatusPill tone={toneForStatus(healthState)} label={healthState.replace(/_/g, " ")} title={channel?.health_detail} />}
        onBack={() => navigate("/channels")}
        actions={
          <>
            <Button size="sm" variant="outline" onClick={() => void issuePairing()}><UserPlus /> Pair owner</Button>
            <Button size="sm" variant="outline" onClick={() => void sendTest()}><Send /> Send test</Button>
            <Button size="sm" variant="outline" onClick={() => void restart()}><RefreshCw /> Restart</Button>
            <Button size="sm" variant="danger" onClick={() => setDeleteOpen(true)}><Trash2 /> Delete</Button>
          </>
        }
      />
      <ErrorCallout error={status.error ?? config.error} onRetry={() => void status.reload()} />
      {channel && toneForStatus(channel.health_state) !== "ok" ? (
        <div className="mb-3 rounded-xl border border-warning/30 bg-warning-soft px-3 py-2 text-xs text-warning">
          {channel.health_detail || channel.health_state}
          {channel.diagnostics.length ? ` · ${channel.diagnostics.join(" · ")}` : ""}
        </div>
      ) : null}

      <Tabs defaultValue="overview">
        <TabsList>
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="settings">Settings</TabsTrigger>
        </TabsList>
        <TabsContent value="overview">
          <DetailSection title="Owners">
            {(channel?.people ?? []).length === 0 ? (
              <div className="rounded-xl border border-dashed border-border px-3 py-4 text-center text-xs text-text-muted">No paired owners yet.</div>
            ) : (
              <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
                {(channel?.people ?? []).map((person) => (
                  <div key={`${person.chat_id}:${person.sender_id}`} className="flex items-center gap-3 border-b border-border-subtle px-3 py-2 last:border-0 text-xs">
                    <span className="font-label">{person.display_name}</span>
                    <span className="mono-wrap text-text-muted">chat {person.chat_id} · sender {person.sender_id}</span>
                    <span className="ml-auto text-text-subtle">{formatRelative(person.paired_at)}</span>
                    <Button size="sm" variant="danger" onClick={() => void unpair(person.sender_id)}>Remove</Button>
                  </div>
                ))}
              </div>
            )}
          </DetailSection>

          <DetailSection
            title={`Conversations · ${visibleSessions.length}`}
            action={<SearchField value={sessionQuery} onChange={setSessionQuery} placeholder="Search sessions…" />}
          >
            {visibleSessions.length === 0 ? (
              <EmptyState
                icon={<MessageSquare className="size-5" />}
                title={sessionQuery ? "No conversations match" : "No conversations yet"}
                description="Conversations started through this channel appear here with their agent session."
              />
            ) : (
              <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
                {visibleSessions.map((session) => {
                  const cmd =
                    session.agent === "claude"
                      ? `claude --resume ${session.native_session_id}`
                      : session.agent === "codex"
                        ? `codex resume ${session.native_session_id}`
                        : `gemini --resume ${session.native_session_id}`;
                  return (
                    <div key={session.id} className="flex items-center gap-3 border-b border-border-subtle px-3 py-2 last:border-0">
                      <div className="min-w-0 flex-1">
                        <div className="truncate text-xs font-label">{session.title || session.native_session_id}</div>
                        <div className="truncate text-2xs text-text-muted">
                          {session.agent} · {session.place?.chat_kind} · {session.place?.chat_id} · {formatRelative(session.updated_at)}
                        </div>
                      </div>
                      <Button
                        size="sm"
                        variant="ghost"
                        title="Copy resume command"
                        onClick={() => void copyText(`cd ${session.cwd} && ${cmd}`).then((ok) => toast.success(ok ? "Resume command copied" : "Copy failed"))}
                      >
                        <Copy /> Resume
                      </Button>
                    </div>
                  );
                })}
              </div>
            )}
          </DetailSection>
        </TabsContent>

        <TabsContent value="settings">
          {conflict ? (
            <ErrorCallout
              error={{ error_code: "config_file_stale", message: conflict, next_action: "Reload the channel configuration and re-apply changes" }}
              title="channels.toml changed outside Coffer"
              extra={<Button size="sm" variant="outline" onClick={() => void config.reload()}>Reload</Button>}
            />
          ) : null}
          <div className="grid gap-4">
            <SettingsGroup title="Connection" onSave={() => void saveConfig(true)} busy={saveBusy} note="Stored on this Mac only (local/channels.toml · not synced)">
              <FormRow label="Name"><Input value={draft.name} onChange={(e) => update("name", e.target.value)} /></FormRow>
              {draft.channel_type === "telegram" ? (
                <>
                  <FormRow label="Bot token (secret:// reference)"><Input value={draft.bot_token_secret ?? ""} onChange={(e) => update("bot_token_secret", e.target.value || null)} className="font-mono" /></FormRow>
                  <FormRow label="API base URL"><Input value={draft.api_base_url ?? ""} onChange={(e) => update("api_base_url", e.target.value || null)} placeholder="https://api.telegram.org" /></FormRow>
                </>
              ) : null}
              {draft.channel_type === "seatalk" ? (
                <>
                  <FormRow label="App ID"><Input value={draft.app_id ?? ""} onChange={(e) => update("app_id", e.target.value || null)} /></FormRow>
                  <FormRow label="App secret (secret:// reference)"><Input value={draft.app_secret_ref ?? ""} onChange={(e) => update("app_secret_ref", e.target.value || null)} className="font-mono" /></FormRow>
                  <FormRow label="SDK folder"><Input value={draft.sdk_dir ?? ""} onChange={(e) => update("sdk_dir", e.target.value || null)} /></FormRow>
                </>
              ) : null}
              {draft.channel_type === "external_bridge" ? (
                <>
                  <FormRow label="Bridge command"><Input value={draft.bridge_command ?? ""} onChange={(e) => update("bridge_command", e.target.value || null)} /></FormRow>
                  <FormRow label="Bridge args"><Input value={draft.bridge_args.join(" ")} onChange={(e) => update("bridge_args", e.target.value.split(/\s+/).filter(Boolean))} /></FormRow>
                </>
              ) : null}
              <div className="flex items-center justify-between rounded-lg border border-border-subtle px-3 py-2">
                <span className="text-xs">Enabled</span>
                <Switch checked={draft.enabled} onCheckedChange={(checked) => update("enabled", checked)} />
              </div>
            </SettingsGroup>

            <SettingsGroup title="Receiving messages" onSave={() => void saveConfig()} busy={saveBusy}>
              <div className="grid gap-2 sm:grid-cols-2">
                <div className="flex items-center justify-between rounded-lg border border-border-subtle px-3 py-2">
                  <span className="text-xs">Require @mention in groups</span>
                  <Switch checked={draft.require_mention} onCheckedChange={(checked) => update("require_mention", checked)} />
                </div>
                <div className="flex items-center justify-between rounded-lg border border-border-subtle px-3 py-2">
                  <span className="text-xs">Let non-owners ask in groups</span>
                  <Switch checked={draft.others_can_ask} onCheckedChange={(checked) => update("others_can_ask", checked)} />
                </div>
              </div>
              <div className="grid grid-cols-2 gap-3">
                <FormRow label="Wait after text message (s)"><Input type="number" min={0} max={60} step={0.1} value={draft.wait_after_text_seconds} onChange={(e) => update("wait_after_text_seconds", Number(e.target.value))} /></FormRow>
                <FormRow label="Wait after forwarded batch (s)"><Input type="number" min={0} max={60} step={0.1} value={draft.wait_after_forward_seconds} onChange={(e) => update("wait_after_forward_seconds", Number(e.target.value))} /></FormRow>
              </div>
            </SettingsGroup>

            <SettingsGroup title="Replies & conversations" onSave={() => void saveConfig()} busy={saveBusy}>
              <FormRow label="Direct reply style"><Textarea value={draft.direct_reply_style} maxLength={6000} onChange={(e) => update("direct_reply_style", e.target.value)} className="min-h-[90px]" /></FormRow>
              <FormRow label="Group reply style"><Textarea value={draft.group_reply_style} maxLength={6000} onChange={(e) => update("group_reply_style", e.target.value)} className="min-h-[90px]" /></FormRow>
              <div className="grid grid-cols-2 gap-3">
                <FormRow label="Start new conversation after idle (hours; 0 = never)"><Input type="number" min={0} max={8760} step={0.5} value={draft.new_conversation_after_idle_hours} onChange={(e) => update("new_conversation_after_idle_hours", Number(e.target.value))} /></FormRow>
                <FormRow label="Default agent">
                  <Select value={draft.default_agent} onValueChange={(value) => update("default_agent", value)}>
                    <SelectTrigger><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="claude">Claude Code</SelectItem>
                      <SelectItem value="codex">Codex</SelectItem>
                    </SelectContent>
                  </Select>
                </FormRow>
              </div>
            </SettingsGroup>

            <SettingsGroup title="Working directories" onSave={() => void saveConfig()} busy={saveBusy}>
              <div className="grid gap-2">
                {draft.directories.map((dir, index) => (
                  <div key={`${dir}:${index}`} className="flex items-center gap-2">
                    <Input value={dir} onChange={(e) => { const next = [...draft.directories]; next[index] = e.target.value; update("directories", next); }} className="font-mono text-xs" />
                    <Button size="icon-sm" variant="ghost" aria-label="Remove directory" onClick={() => update("directories", draft.directories.filter((_, i) => i !== index))}><Trash2 /></Button>
                  </div>
                ))}
                <Button size="sm" variant="outline" className="w-fit" onClick={() => update("directories", [...draft.directories, "/"])} disabled={draft.directories.length >= 32}><Plus /> Add folder</Button>
              </div>
            </SettingsGroup>

            <SettingsGroup title="Voice transcription" onSave={() => void saveConfig()} busy={saveBusy}>
              <div className="grid grid-cols-2 gap-3">
                <FormRow label="Provider">
                  <Select value={draft.transcribe_provider ?? "off"} onValueChange={(value) => update("transcribe_provider", value === "off" ? null : value)}>
                    <SelectTrigger><SelectValue /></SelectTrigger>
                    <SelectContent>
                      <SelectItem value="off">Off</SelectItem>
                      {(providers.data?.providers ?? []).filter((p) => p.enabled !== false).map((p) => <SelectItem key={p.name} value={p.name}>{p.name}</SelectItem>)}
                    </SelectContent>
                  </Select>
                </FormRow>
                <FormRow label="Model"><Input value={draft.transcribe_model ?? ""} onChange={(e) => update("transcribe_model", e.target.value || null)} placeholder="gpt-4o-mini-transcribe" /></FormRow>
              </div>
            </SettingsGroup>

            <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-border bg-surface-raised px-3 py-2 text-xs">
              <span className="text-text-muted">Advanced escape hatch (not the primary editor)</span>
              <PathLine value="~/.coffer/local/channels.toml" className="max-w-[260px]" />
            </div>

            <DetailSection title="Danger zone">
              <div className="flex items-center justify-between gap-3 rounded-xl border border-danger/30 bg-danger-soft/40 px-3 py-2.5">
                <div className="text-xs text-text-muted">Stops channel tasks and removes this machine's config and pairing. Channel history stays in runs.db.</div>
                <Button size="sm" variant="danger" onClick={() => setDeleteOpen(true)}><Trash2 /> Delete channel…</Button>
              </div>
            </DetailSection>
          </div>
        </TabsContent>
      </Tabs>

      <Dialog open={pairOpen} onOpenChange={setPairOpen}>
        <DialogContent className="max-w-[400px]">
          <DialogHeader><DialogTitle>Pair an owner</DialogTitle></DialogHeader>
          <div className="grid gap-3 text-center">
            <div className="rounded-xl border border-border bg-surface-sunken px-4 py-5 font-mono text-2xl font-bold tracking-[0.2em]">{pairCode}</div>
            <p className="text-xs text-text-muted">
              Send this code to the bot in a private chat (or <span className="font-mono">/start {pairCode}</span>). This dialog closes when a new owner pairs.
            </p>
            <Button variant="outline" onClick={() => void issuePairing()}>Generate new code</Button>
          </div>
          <DialogFooter><Button variant="ghost" onClick={() => setPairOpen(false)}>Close</Button></DialogFooter>
        </DialogContent>
      </Dialog>

      <ConfirmDialog
        open={deleteOpen}
        onOpenChange={setDeleteOpen}
        title={`Delete channel "${summary.name}"?`}
        description="Stops its runtime, removes local config and pairing. Historical conversations stay resumable from runs.db."
        confirmLabel="Delete channel"
        onConfirm={() => void removeChannel()}
      />
    </div>
  );
}

function SettingsGroup({
  title,
  note,
  onSave,
  busy,
  children,
}: {
  title: string;
  note?: string;
  onSave: () => void;
  busy: boolean;
  children: ReactNode;
}) {
  return (
    <section className="rounded-xl border border-border bg-surface-raised p-4">
      <div className="mb-3 flex items-center justify-between gap-2">
        <div>
          <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">{title}</div>
          {note ? <div className="mt-0.5 text-2xs text-text-muted">{note}</div> : null}
        </div>
        <Button size="sm" loading={busy} onClick={onSave}>Save</Button>
      </div>
      <div className="grid gap-3">{children}</div>
    </section>
  );
}
