import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  BookOpen,
  ChevronDown,
  ChevronRight,
  Copy,
  ExternalLink,
  FileText,
  Folder,
  Home,
  Library,
  Plus,
  RefreshCw,
  ScrollText,
  Search,
  Trash2,
} from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import {
  ConfirmDialog,
  DetailHeader,
  EmptyState,
  EntityCard,
  EntityGrid,
  ErrorCallout,
  FormRow,
  InfoGrid,
  PageHeader,
  Panel,
  SearchField,
  SkeletonCards,
  StatusPill,
  type StatusTone,
} from "@/components/AppUi";
import { copyText, formatRelative, navigate, useApi, useKnowledgeChanged, useQueryState } from "@/lib/hooks";
import type {
  GlobalMdStatus,
  KbCollectionSummary,
  KbDocsResponse,
  KbLintFinding,
  KbLintGroup,
  KbLintResponse,
  KbSearchResponse,
  KnowledgeDocItem,
} from "@/types";

function preferredEditor(): string {
  return "preferred";
}

function useOpenVault() {
  const { toast } = useToast();
  return useCallback(
    async (vaultRel: string, options?: { line?: number | null; reveal?: boolean }) => {
      const res = await api("/v1/os/open-file", {
        method: "POST",
        body: JSON.stringify({
          vault_rel: vaultRel,
          reveal: options?.reveal ?? false,
          line: options?.line ?? null,
          editor: options?.reveal ? "system" : preferredEditor(),
        }),
      });
      if (!res.ok) {
        await copyText(`~/.coffer/vault/${vaultRel}`);
        toast.error(res.error?.message ?? tr("Could not open file"), {
          description: res.error?.next_action ?? tr("Vault-relative path copied instead"),
        });
      }
    },
    [toast],
  );
}

function hostTone(status: string): StatusTone {
  if (status === "synced") return "ok";
  if (status === "outdated" || status === "missing") return "warn";
  if (status === "malformed") return "error";
  return "off";
}

function hostStatusLabel(status: string): string {
  if (status === "synced") return tr("Synced");
  if (status === "outdated") return tr("Outdated");
  if (status === "missing") return tr("Missing");
  if (status === "malformed") return tr("Malformed");
  return status;
}

function roleLabel(role: string): string {
  if (role === "entry") return tr("Entry");
  if (role === "rules") return tr("Rules");
  if (role === "log") return tr("Log");
  return role;
}

function hostModeTitle(mode: string): string {
  if (mode === "reference") return tr("Linked by reference — edits apply immediately");
  if (mode === "inline_copy") return tr("Inline copy — re-sync after edits");
  return tr("This host does not support global instructions");
}

function collectionPill(col: KbCollectionSummary) {
  if (col.config_error) return <StatusPill tone="error" label={tr("README invalid")} />;
  if (col.broken_link_count > 0) {
    return <StatusPill tone="error" label={tr("{count} broken", { count: col.broken_link_count })} />;
  }
  if (col.stale_count > 0) {
    return <StatusPill tone="warn" label={tr("{count} stale", { count: col.stale_count })} />;
  }
  if (col.doc_count === 0) return <StatusPill tone="off" label={tr("Empty")} />;
  return <StatusPill tone="ok" label={tr("Healthy")} />;
}

function groupChatLabel(col: KbCollectionSummary): string {
  if (col.private_for_group) return tr("🔒 Off");
  if (col.allow_group_chat === true) return tr("On");
  if (col.allow_group_chat === false) return tr("Off");
  return tr("Default");
}

function verificationPill(doc: KnowledgeDocItem) {
  if (doc.is_source) return null;
  if (doc.malformed) return <StatusPill tone="error" label={tr("Malformed")} />;
  const age = doc.age_days;
  if (doc.verification === "fresh") {
    return (
      <StatusPill
        tone="ok"
        label={age !== null && age !== undefined ? tr("Verified {days}d", { days: age }) : tr("Verified")}
      />
    );
  }
  if (doc.verification === "stale") {
    return (
      <StatusPill
        tone="warn"
        label={age !== null && age !== undefined ? tr("Stale {days}d", { days: age }) : tr("Stale")}
        title={tr("Stale after {days}d", { days: doc.stale_after_days })}
      />
    );
  }
  if (doc.verification === "invalid") return <StatusPill tone="error" label={tr("Invalid date")} />;
  return <StatusPill tone="off" label={tr("Unverified")} />;
}

function docIcon(doc: KnowledgeDocItem) {
  if (doc.role === "entry") return <Home className="size-3.5 text-text-subtle" />;
  if (doc.role === "rules") return <BookOpen className="size-3.5 text-text-subtle" />;
  if (doc.role === "log") return <ScrollText className="size-3.5 text-text-subtle" />;
  return <FileText className="size-3.5 text-text-subtle" />;
}

export function KnowledgePage({ collection }: { collection?: string }) {
  if (collection) return <CollectionPage collection={collection} />;
  return <KnowledgeHome />;
}

function KnowledgeHome() {
  const { toast } = useToast();
  const openVault = useOpenVault();
  const [q, setQ] = useQueryState("q");
  const collections = useApi<{ collections: KbCollectionSummary[] }>("/v1/knowledge/collections");
  const docs = useApi<KbDocsResponse>("/v1/knowledge/docs?kind=docs");
  const global = useApi<GlobalMdStatus>("/v1/agents/global");
  const [newDocOpen, setNewDocOpen] = useState(false);
  const [newColOpen, setNewColOpen] = useState(false);
  const [testOpen, setTestOpen] = useState(false);
  const [testSeed, setTestSeed] = useState("");
  const [lintResult, setLintResult] = useState<KbLintResponse | null>(null);
  const [lintLoading, setLintLoading] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);

  const reloadAll = useCallback(async () => {
    await Promise.all([collections.reload(), docs.reload(), global.reload()]);
  }, [collections.reload, docs.reload, global.reload]);

  useEffect(() => {
    const onFocus = () => void reloadAll();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [reloadAll]);
  useKnowledgeChanged(() => {
    void reloadAll();
  });

  const allCollections = collections.data?.collections ?? [];
  const allDocs = docs.data?.docs ?? [];
  const globalData = global.data;
  const hosts = globalData?.hosts ?? [];
  const visibleHosts = hosts.filter((host) => host.installed || host.enabled);
  const needsSync = visibleHosts.some(
    (host) => host.enabled && (host.status === "outdated" || host.status === "missing"),
  );

  const terms = q.trim().toLowerCase().split(/\s+/).filter(Boolean);
  const matchingCollections = useMemo(
    () =>
      allCollections.filter((col) => {
        if (terms.length === 0) return true;
        const haystack = [col.name, col.title ?? "", col.description ?? "", col.rules ?? ""].join(" ").toLowerCase();
        return terms.every((term) => haystack.includes(term));
      }),
    [allCollections, terms],
  );
  const matchingDocs = useMemo(() => {
    if (terms.length === 0) return [];
    return allDocs.filter((doc) => {
      const haystack = [doc.title, doc.path, doc.description ?? "", doc.aliases.join(" "), doc.type ?? ""]
        .join(" ")
        .toLowerCase();
      return terms.every((term) => haystack.includes(term));
    });
  }, [allDocs, terms]);
  const groupedDocs = useMemo(() => {
    const map = new Map<string, KnowledgeDocItem[]>();
    for (const doc of matchingDocs) {
      const list = map.get(doc.collection) ?? [];
      list.push(doc);
      map.set(doc.collection, list);
    }
    return Array.from(map.entries());
  }, [matchingDocs]);

  async function syncToAgents() {
    setBusy("sync-agents");
    const res = await api("/v1/agents/sync", {
      method: "POST",
      body: JSON.stringify({ agent: null, dry_run: false }),
    });
    setBusy(null);
    if (res.ok) {
      toast.success(tr("Global instructions synced to agents"));
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? tr("Sync to agents failed"), { description: res.error?.next_action });
    }
  }

  async function createGlobal() {
    setBusy("create-global");
    const res = await api<{ ok: boolean; created: boolean; path: string }>("/v1/agents/global/init", {
      method: "POST",
      body: "{}",
    });
    setBusy(null);
    if (res.ok) {
      await global.reload();
      await openVault("instructions/global.md");
      if (res.data?.created) toast.success(tr("Created global.md"));
    } else {
      toast.error(res.error?.message ?? tr("Could not create global.md"), { description: res.error?.next_action });
    }
  }

  async function checkAll() {
    setLintLoading(true);
    const res = await api<KbLintResponse>("/v1/knowledge/lint", { method: "POST", body: "{}" });
    setLintLoading(false);
    if (res.ok && res.data) {
      setLintResult(res.data);
      toast.success(
        res.data.error_count === 0
          ? res.data.warning_count === 0
            ? tr("Knowledge looks healthy")
            : tr("No errors · {count} warning(s)", { count: res.data.warning_count })
          : tr("{count} error(s) found", { count: res.data.error_count }),
      );
    } else {
      toast.error(res.error?.message ?? tr("Knowledge check failed"), { description: res.error?.next_action });
    }
  }

  const tidyPrompt =
    "Tidy my Coffer knowledge collections under ~/.coffer/vault/knowledge: summarize stale docs, fix broken internal links, migrate frontmatter to verified_at (YYYY-MM-DD), and keep each collection README frontmatter accurate. Finish by running `coffer kb lint --json`.";

  return (
    <div>
      <PageHeader
        title={tr("Knowledge")}
        subtitle={tr("Pure Markdown collections indexed for agents; edit content in your editor or with an agent.")}
        actions={
          <Button size="sm" onClick={() => setNewDocOpen(true)}>
            <Plus /> {tr("New document")}
          </Button>
        }
        toolbar={
          <>
            <SearchField value={q} onChange={setQ} placeholder={tr("Search knowledge…")} />
            <Button size="sm" variant="outline" onClick={() => setNewColOpen(true)}>
              <Library /> {tr("New collection")}
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                setTestSeed(q);
                setTestOpen(true);
              }}
            >
              <Search /> {tr("Search as agent")}
            </Button>
            <Button size="sm" variant="outline" loading={lintLoading} onClick={() => void checkAll()}>
              <RefreshCw /> {tr("Check all")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={collections.error ?? docs.error ?? global.error} onRetry={() => void reloadAll()} />

      <Panel className="mb-4 p-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex min-w-0 items-start gap-3">
            <span className="icon-tile size-9">
              <Library className="size-4" />
            </span>
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-[12.5px] font-label text-text">{tr("Global instructions · Always loaded")}</span>
                {globalData?.too_long ? (
                  <StatusPill
                    tone="warn"
                    label={tr("{count} lines", { count: globalData.line_count })}
                    title={tr("Always-loaded instructions cost tokens every turn")}
                  />
                ) : null}
                {globalData && !globalData.exists ? <StatusPill tone="off" label={tr("Not created")} /> : null}
                {globalData?.exists && !globalData.too_long ? (
                  <StatusPill tone="ok" label={tr("{count} lines", { count: globalData.line_count })} />
                ) : null}
              </div>
              <div className="mono-wrap mt-1 text-xs text-text-muted">
                {globalData?.exists && globalData.mtime
                  ? tr("{path} · edited {time}", {
                      path: globalData.path || "~/.coffer/vault/instructions/global.md",
                      time: formatRelative(globalData.mtime),
                    })
                  : globalData?.path || "~/.coffer/vault/instructions/global.md"}
              </div>
              <div className="mt-2 flex flex-wrap gap-1.5">
                {visibleHosts.map((host) => (
                  <button
                    key={host.id}
                    type="button"
                    title={host.reason ? `${hostModeTitle(host.mode)} — ${host.reason}` : hostModeTitle(host.mode)}
                    onClick={() => {
                      if (host.status === "malformed" || host.status === "outdated" || host.status === "missing") {
                        navigate(`/agents/${encodeURIComponent(host.id)}`);
                      }
                    }}
                    className="inline-flex items-center gap-1.5 rounded bg-surface-sunken px-1.5 py-0.5 text-2xs text-text-muted hover:bg-surface-hover"
                  >
                    {host.display_name}
                    {host.enabled ? (
                      <StatusPill tone={hostTone(host.status)} label={hostStatusLabel(host.status)} />
                    ) : (
                      <StatusPill tone="off" label={tr("Off")} />
                    )}
                  </button>
                ))}
                {visibleHosts.length === 0 ? (
                  <span className="text-2xs text-text-muted">{tr("No agent hosts detected yet.")}</span>
                ) : null}
              </div>
              {globalData?.warning ? <div className="mt-1 text-xs text-warning">{globalData.warning}</div> : null}
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {needsSync ? (
              <Button size="sm" variant="outline" loading={busy === "sync-agents"} onClick={() => void syncToAgents()}>
                <RefreshCw /> {tr("Sync to agents")}
              </Button>
            ) : null}
            {globalData && !globalData.exists ? (
              <Button size="sm" loading={busy === "create-global"} onClick={() => void createGlobal()}>
                <Plus /> {tr("Create global.md")}
              </Button>
            ) : (
              <Button size="sm" variant="outline" onClick={() => void openVault("instructions/global.md")}>
                <ExternalLink /> {tr("Open in editor")}
              </Button>
            )}
          </div>
        </div>
      </Panel>

      {lintResult ? (
        <div
          className={`mb-4 rounded-xl border p-3 text-xs ${
            lintResult.error_count > 0
              ? "border-danger/30 bg-danger-soft text-danger"
              : "border-border bg-surface-raised text-text-muted"
          }`}
        >
          <div className="mb-1 flex flex-wrap items-center justify-between gap-2">
            <span className="font-label">
              {tr("Check result · {errors} error(s) · {warnings} warning(s) across {docs} docs", {
                errors: lintResult.error_count,
                warnings: lintResult.warning_count,
                docs: lintResult.docs_checked,
              })}
            </span>
            <div className="flex items-center gap-2">
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  void copyText(
                    lintResult.groups
                      .filter((group) => group.severity === "error")
                      .map((group) => group.agent_prompt)
                      .join("\n\n"),
                  ).then((ok) => toast.success(ok ? tr("Fix prompt copied") : tr("Copy failed")))
                }
              >
                <Copy /> {tr("Copy fix prompt")}
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setLintResult(null)}>
                {tr("Dismiss")}
              </Button>
            </div>
          </div>
          {lintResult.groups.slice(0, 5).map((group) => (
            <div key={`${group.kind}-${group.severity}`} className="truncate">
              · {group.severity} · {group.kind} × {group.count} — {group.message}
            </div>
          ))}
        </div>
      ) : null}

      {collections.loading && !collections.data ? <SkeletonCards count={4} /> : null}
      <div className="mb-2.5 mt-6 flex items-center justify-between gap-2">
        <div className="text-[12px] font-label text-text-muted">
          {tr("Collections · {count}", { count: matchingCollections.length })}
        </div>
        <Button
          size="sm"
          variant="ghost"
          onClick={() =>
            void copyText(tidyPrompt).then((ok) => toast.success(ok ? tr("Tidy prompt copied") : tr("Copy failed")))
          }
        >
          <Copy /> {tr("Copy tidy prompt")}
        </Button>
      </div>
      <EntityGrid>
        {matchingCollections.map((col) => {
          const title = col.title?.trim() || col.name;
          const footerText =
            col.entry || col.rules
              ? [
                  col.entry ? tr("Entry {entry}", { entry: col.entry }) : "",
                  col.rules ? tr("Rules {rules}", { rules: col.rules }) : "",
                ]
                  .filter(Boolean)
                  .join(" · ")
              : (col.description ?? "").split("\n")[0];
          return (
            <EntityCard
              key={col.name}
              icon={<BookOpen className="size-4" />}
              title={title}
              titleAttr={col.description ?? undefined}
              subtitle={`vault/knowledge/${col.name}`}
              pill={collectionPill(col)}
              rows={[
                {
                  label: tr("Docs"),
                  value: col.source_count
                    ? tr("{docs} · {sources} src", { docs: col.doc_count, sources: col.source_count })
                    : String(col.doc_count),
                },
                { label: tr("Updated"), value: col.updated_at ? formatRelative(col.updated_at) : "—" },
                { label: tr("Stale"), value: col.stale_count > 0 ? `${col.stale_count} / ${col.doc_count}` : "—" },
                { label: tr("Group chat"), value: groupChatLabel(col) },
              ]}
              secondary={footerText ? <span className="truncate">{footerText}</span> : undefined}
              onClick={() => navigate(`/knowledge/c/${encodeURIComponent(col.name)}`)}
            />
          );
        })}
        {matchingCollections.length === 0 && q ? (
          <EmptyState
            className="entity-grid-span"
            title={tr('No collections match "{query}"', { query: q })}
            action={
              <Button size="sm" onClick={() => setQ("")}>
                {tr("Clear search")}
              </Button>
            }
          />
        ) : null}
        {allCollections.length === 0 && !collections.loading ? (
          <EmptyState
            className="entity-grid-span"
            icon={<BookOpen className="size-5" />}
            title={tr("No knowledge collections yet")}
            description={tr(
              "Create a collection folder with a README under vault/knowledge/, or ask an agent to organize your notes.",
            )}
            action={
              <>
                <Button size="sm" onClick={() => setNewColOpen(true)}>
                  <Plus /> {tr("New collection")}
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() =>
                    void copyText(tidyPrompt).then((ok) =>
                      toast.success(ok ? tr("Prompt copied — paste it into your agent") : tr("Copy failed")),
                    )
                  }
                >
                  <Copy /> {tr("Copy prompt for agent")}
                </Button>
              </>
            }
          />
        ) : null}
      </EntityGrid>

      {q && matchingDocs.length > 0 ? (
        <div className="mt-6">
          <div className="mb-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
            {tr("Documents · {shown} of {total}", { shown: matchingDocs.length, total: allDocs.length })}
          </div>
          <div className="grid gap-3">
            {groupedDocs.map(([collectionName, list]) => (
              <div key={collectionName} className="overflow-hidden rounded-xl border border-border bg-surface-raised">
                <button
                  type="button"
                  className="flex w-full items-center justify-between border-b border-border-subtle px-3 py-1.5 text-left text-2xs font-label uppercase tracking-[0.06em] text-text-subtle hover:bg-surface-hover"
                  onClick={() => navigate(`/knowledge/c/${encodeURIComponent(collectionName)}`)}
                >
                  <span>{collectionName}</span>
                  <span>{list.length}</span>
                </button>
                {list.slice(0, 5).map((doc) => (
                  <button
                    type="button"
                    key={doc.path}
                    onClick={() => void openVault(`knowledge/${doc.path}`)}
                    className="flex w-full items-center gap-3 border-b border-border-subtle px-3 py-2 text-left text-xs last:border-0 hover:bg-surface-hover"
                  >
                    {docIcon(doc)}
                    <span className="min-w-0 flex-1 truncate font-label">{doc.title}</span>
                    {doc.type ? <span className="shrink-0 text-2xs text-text-subtle">{doc.type}</span> : null}
                    <span className="mono-wrap max-w-[360px] truncate text-2xs text-text-subtle">{doc.path}</span>
                    {verificationPill(doc)}
                  </button>
                ))}
                {list.length > 5 ? (
                  <button
                    type="button"
                    className="flex w-full items-center justify-between px-3 py-1.5 text-left text-2xs text-accent-text hover:bg-surface-hover"
                    onClick={() => navigate(`/knowledge/c/${encodeURIComponent(collectionName)}`)}
                  >
                    <span>
                      {tr("Show all {count} in {collection}", { count: list.length, collection: collectionName })}
                    </span>
                    <ChevronRight className="size-3" />
                  </button>
                ) : null}
              </div>
            ))}
          </div>
          <button
            type="button"
            className="mt-3 flex items-center gap-1.5 text-xs text-accent-text hover:underline"
            onClick={() => {
              setTestSeed(q);
              setTestOpen(true);
            }}
          >
            <Search className="size-3.5" /> {tr('Search contents for "{query}" as an agent would →', { query: q })}
          </button>
        </div>
      ) : null}
      {q && matchingDocs.length === 0 && matchingCollections.length === 0 ? (
        <div className="mt-6 rounded-xl border border-dashed border-border p-4 text-center text-xs text-text-muted">
          {tr('No collections or documents match "{query}".', { query: q })}{" "}
          <button
            type="button"
            className="text-accent-text hover:underline"
            onClick={() => {
              setTestSeed(q);
              setTestOpen(true);
            }}
          >
            {tr("Search contents as an agent →")}
          </button>
        </div>
      ) : null}

      <NewDocumentDialog
        open={newDocOpen}
        onOpenChange={setNewDocOpen}
        collections={allCollections}
        defaultCollection={allCollections[0]?.name ?? ""}
        knownFolders={[]}
        knownTypes={Array.from(new Set(allDocs.map((doc) => doc.type).filter((v): v is string => !!v)))}
        onCreated={async (path) => {
          await reloadAll();
          await openVault(`knowledge/${path}`);
        }}
      />
      <NewCollectionDialog
        open={newColOpen}
        onOpenChange={setNewColOpen}
        onCreated={async () => {
          await reloadAll();
        }}
      />
      <TestSearchDialog
        open={testOpen}
        onOpenChange={setTestOpen}
        initialQuery={testSeed}
        collections={allCollections}
        defaultCollection=""
        onOpen={(path) => void openVault(`knowledge/${path}`)}
      />
    </div>
  );
}

function NewDocumentDialog({
  open,
  onOpenChange,
  collections,
  defaultCollection,
  knownFolders,
  knownTypes,
  onCreated,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  collections: KbCollectionSummary[];
  defaultCollection: string;
  knownFolders: string[];
  knownTypes: string[];
  onCreated: (path: string) => Promise<void>;
}) {
  const { toast } = useToast();
  const [collection, setCollection] = useState(defaultCollection);
  const [folder, setFolder] = useState("");
  const [title, setTitle] = useState("");
  const [fileName, setFileName] = useState("");
  const [docType, setDocType] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [existingPath, setExistingPath] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setCollection(defaultCollection);
      setFolder("");
      setTitle("");
      setFileName("");
      setDocType("");
      setError(null);
      setExistingPath(null);
    }
  }, [open, defaultCollection]);

  async function create() {
    if (!collection) {
      setError(tr("Choose a collection"));
      return;
    }
    if (!fileName.trim()) {
      setError(tr("File name is required"));
      return;
    }
    setBusy(true);
    setError(null);
    setExistingPath(null);
    const res = await api<{ ok: boolean; path: string }>("/v1/knowledge/new", {
      method: "POST",
      body: JSON.stringify({
        collection,
        folder: folder.trim() || null,
        file_name: fileName.trim(),
        title: title.trim() || null,
        type: docType.trim() || null,
      }),
    });
    setBusy(false);
    if (res.ok && res.data) {
      onOpenChange(false);
      toast.success(tr("Document created"));
      await onCreated(res.data.path);
      return;
    }
    const message = res.error?.message ?? tr("Create failed");
    setError(message);
    if (res.status === 409) {
      const guessed = message.replace(/ already exists$/, "");
      if (guessed.includes("/")) setExistingPath(guessed);
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[480px]">
        <DialogHeader>
          <DialogTitle>{tr("New knowledge document")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label={tr("Collection")}>
            <select
              value={collection}
              onChange={(event) => setCollection(event.target.value)}
              className="h-control-md w-full rounded-md border border-border bg-surface-raised px-2.5 text-xs text-text"
            >
              {collections.length === 0 ? <option value="">{tr("No collections yet")}</option> : null}
              {collections.map((col) => (
                <option key={col.name} value={col.name}>
                  {col.title || col.name}
                </option>
              ))}
            </select>
          </FormRow>
          <FormRow
            label={tr("Folder")}
            hint={tr("Leave empty for collection root; defaults to pages/ when it exists.")}
          >
            <Input
              value={folder}
              onChange={(event) => setFolder(event.target.value)}
              placeholder="pages"
              list="kb-folder-list"
            />
            <datalist id="kb-folder-list">
              {knownFolders.map((item) => (
                <option key={item} value={item} />
              ))}
            </datalist>
          </FormRow>
          <FormRow label={tr("Title")}>
            <Input
              value={title}
              onChange={(event) => setTitle(event.target.value)}
              placeholder={tr("Deploy checklist")}
            />
          </FormRow>
          <FormRow label={tr("File name")}>
            <Input
              value={fileName}
              onChange={(event) => setFileName(event.target.value)}
              placeholder="deploy-checklist"
            />
          </FormRow>
          <FormRow label={tr("Type")} hint={tr("Optional; e.g. how-to, concept, runbook.")}>
            <Input value={docType} onChange={(event) => setDocType(event.target.value)} list="kb-type-list" />
            <datalist id="kb-type-list">
              {knownTypes.map((item) => (
                <option key={item} value={item} />
              ))}
            </datalist>
          </FormRow>
          {error ? (
            <div className="rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger">
              <div>{error}</div>
              {existingPath ? (
                <button
                  type="button"
                  className="mt-1 text-accent-text underline"
                  onClick={() => {
                    onOpenChange(false);
                    void api("/v1/os/open-file", {
                      method: "POST",
                      body: JSON.stringify({
                        vault_rel: `knowledge/${existingPath}`,
                        editor: preferredEditor(),
                      }),
                    });
                  }}
                >
                  {tr("Open existing")}
                </button>
              ) : null}
            </div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={() => void create()}>
            {tr("Create & open")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function NewCollectionDialog({
  open,
  onOpenChange,
  onCreated,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onCreated: (name: string) => Promise<void>;
}) {
  const { toast } = useToast();
  const [name, setName] = useState("");
  const [title, setTitle] = useState("");
  const [allowGroupChat, setAllowGroupChat] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setName("");
      setTitle("");
      setAllowGroupChat(false);
      setError(null);
    }
  }, [open]);

  async function create() {
    if (!name.trim()) {
      setError(tr("Name is required"));
      return;
    }
    setBusy(true);
    setError(null);
    const res = await api<{ ok: boolean; name: string }>("/v1/knowledge/collections", {
      method: "POST",
      body: JSON.stringify({
        name: name.trim(),
        title: title.trim() || null,
        allow_group_chat: allowGroupChat,
      }),
    });
    setBusy(false);
    if (res.ok && res.data) {
      onOpenChange(false);
      toast.success(tr("Collection created"));
      await onCreated(res.data.name);
    } else {
      setError(res.error?.message ?? tr("Create failed"));
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[440px]">
        <DialogHeader>
          <DialogTitle>{tr("New collection")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label={tr("Name")} hint={tr("Directory name under vault/knowledge/ (letters, digits, - or _).")}>
            <Input value={name} onChange={(event) => setName(event.target.value)} placeholder="runbooks" />
          </FormRow>
          <FormRow label={tr("Title")}>
            <Input value={title} onChange={(event) => setTitle(event.target.value)} placeholder={tr("Runbooks")} />
          </FormRow>
          <div className="flex items-center justify-between gap-3 text-xs">
            <div>
              <div className="font-label">{tr("Allow group chat retrieval")}</div>
              <div className="text-2xs text-text-muted">
                {tr("Off by default (fail-closed): group chat turns cannot retrieve this collection.")}
              </div>
            </div>
            <Switch
              checked={allowGroupChat}
              onCheckedChange={setAllowGroupChat}
              aria-label={tr("Allow group chat retrieval")}
            />
          </div>
          {error ? (
            <div className="rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger">
              {error}
            </div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Cancel")}
          </Button>
          <Button loading={busy} onClick={() => void create()}>
            {tr("Create collection")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function TestSearchDialog({
  open,
  onOpenChange,
  initialQuery,
  collections,
  defaultCollection,
  onOpen,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  initialQuery: string;
  collections: KbCollectionSummary[];
  defaultCollection: string;
  onOpen: (path: string) => void;
}) {
  const { toast } = useToast();
  const [query, setQuery] = useState(initialQuery);
  const [collection, setCollection] = useState(defaultCollection);
  const [includeSources, setIncludeSources] = useState(false);
  const [simulateGroup, setSimulateGroup] = useState(false);
  const [result, setResult] = useState<KbSearchResponse | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    if (open) {
      setQuery(initialQuery);
      setResult(null);
      setError(null);
    }
  }, [open, initialQuery]);

  async function search() {
    if (!query.trim()) return;
    setBusy(true);
    setError(null);
    const res = await api<KbSearchResponse>("/v1/knowledge/search", {
      method: "POST",
      body: JSON.stringify({
        query: query.trim(),
        collections: collection ? [collection] : null,
        include_sources: includeSources,
        simulate_group_turn: simulateGroup,
        limit: 12,
      }),
    });
    setBusy(false);
    if (res.ok && res.data) setResult(res.data);
    else
      setError(
        res.error
          ? `${res.error.message}${res.error.next_action ? ` — ${res.error.next_action}` : ""}`
          : tr("Search failed"),
      );
  }

  const cliCommand = `coffer kb search ${JSON.stringify(query.trim())}${collection ? ` --collection ${collection}` : ""}${includeSources ? " --include-sources" : ""}${simulateGroup ? " --simulate-group-turn" : ""} --json`;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[82vh] max-w-[660px] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>{tr("Search as agent")}</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <div className="flex gap-2">
            <Input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={tr("recovery approval")}
              onKeyDown={(event) => {
                if (event.key === "Enter") void search();
              }}
            />
            <Button loading={busy} onClick={() => void search()}>
              <Search /> {tr("Search")}
            </Button>
          </div>
          <div className="flex flex-wrap items-center gap-3 text-xs">
            <label className="flex items-center gap-1.5">
              {tr("Collection")}
              <select
                value={collection}
                onChange={(event) => setCollection(event.target.value)}
                className="h-7 rounded-md border border-border bg-surface-raised px-2 text-xs"
              >
                <option value="">{tr("All")}</option>
                {collections.map((col) => (
                  <option key={col.name} value={col.name}>
                    {col.title || col.name}
                  </option>
                ))}
              </select>
            </label>
            <label className="flex items-center gap-1.5">
              <input
                type="checkbox"
                checked={includeSources}
                onChange={(event) => setIncludeSources(event.target.checked)}
              />
              {tr("Include sources")}
            </label>
            <label
              className="flex items-center gap-1.5"
              title={tr("Simulates a group-chat turn to verify collection privacy rules; grants no permissions.")}
            >
              <input
                type="checkbox"
                checked={simulateGroup}
                onChange={(event) => setSimulateGroup(event.target.checked)}
              />
              {tr("As group chat")}
            </label>
          </div>
          {error ? (
            <div className="rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger">
              {error}
            </div>
          ) : null}
          {result ? (
            <>
              <div className="flex flex-wrap items-center justify-between gap-2 text-2xs text-text-muted">
                <span>
                  {tr("{hits} hits of {candidates} candidates · {ms} ms", {
                    hits: result.hits.length,
                    candidates: result.total_candidates,
                    ms: result.elapsed_ms,
                  })}
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    void copyText(cliCommand).then((ok) =>
                      toast.success(ok ? tr("CLI command copied") : tr("Copy failed")),
                    )
                  }
                >
                  <Copy /> {tr("Copy CLI")}
                </Button>
              </div>
              <div className="grid gap-2">
                {result.hits.map((hit, index) => (
                  <button
                    type="button"
                    key={`${hit.path}-${index}`}
                    onClick={() => {
                      onOpen(String(hit.path ?? ""));
                      onOpenChange(false);
                    }}
                    className="rounded-lg border border-border px-3 py-2 text-left text-xs hover:bg-surface-hover"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="truncate font-label">
                        {index + 1}. {String(hit.title ?? hit.path ?? tr("Hit"))}
                      </span>
                      <span className="shrink-0 font-mono text-2xs text-text-muted">
                        {typeof hit.score === "number" ? hit.score.toFixed(2) : ""}
                      </span>
                    </div>
                    <div className="mono-wrap mt-0.5 text-2xs text-text-muted">
                      {String(hit.path ?? "")} {hit.collection ? `· ${hit.collection}` : ""}
                    </div>
                    <div className="mt-1 flex flex-wrap gap-1">
                      {(hit.matched_by ?? []).map((signal) => (
                        <span key={signal} className="rounded bg-surface-sunken px-1.5 py-0.5 text-2xs text-text-muted">
                          {signal}
                        </span>
                      ))}
                      {hit.stale ? <StatusPill tone="warn" label={tr("stale")} /> : null}
                    </div>
                    {hit.summary ? (
                      <div className="mt-1 line-clamp-2 text-2xs text-text-muted">{hit.summary}</div>
                    ) : null}
                  </button>
                ))}
                {result.hits.length === 0 ? <div className="text-xs text-text-muted">{tr("No hits.")}</div> : null}
              </div>
              {result.excluded_collections?.length ? (
                <div className="text-2xs text-text-muted">
                  {tr("Excluded by group-chat privacy: {collections}", {
                    collections: result.excluded_collections.join(", "),
                  })}
                </div>
              ) : null}
            </>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            {tr("Close")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

function CollectionPage({ collection }: { collection: string }) {
  const { toast } = useToast();
  const openVault = useOpenVault();
  const [q, setQ] = useQueryState("q");
  const collections = useApi<{ collections: KbCollectionSummary[] }>("/v1/knowledge/collections");
  const docsApi = useApi<KbDocsResponse>(`/v1/knowledge/docs?collection=${encodeURIComponent(collection)}&kind=all`);
  const [tab, setTab] = useState<"docs" | "sources" | "problems">("docs");
  const [folder, setFolder] = useState("");
  const [statusFilter, setStatusFilter] = useState("all");
  const [typeFilter, setTypeFilter] = useState("all");
  const [sortBy, setSortBy] = useState("updated");
  const [uncitedOnly, setUncitedOnly] = useState(false);
  const [expandedGroups, setExpandedGroups] = useState<Record<string, boolean>>({});
  const [deletePath, setDeletePath] = useState<string | null>(null);
  const [newDocOpen, setNewDocOpen] = useState(false);
  const [testOpen, setTestOpen] = useState(false);
  const [lintData, setLintData] = useState<KbLintResponse | null>(null);
  const [lintError, setLintError] = useState<{ error_code: string; message: string; next_action?: string } | null>(
    null,
  );
  const [lintLoading, setLintLoading] = useState(false);

  const runLint = useCallback(async () => {
    setLintLoading(true);
    setLintError(null);
    const res = await api<KbLintResponse>("/v1/knowledge/lint", {
      method: "POST",
      body: JSON.stringify({ collection }),
    });
    setLintLoading(false);
    if (res.ok && res.data) setLintData(res.data);
    else setLintError(res.error ?? { error_code: "lint_failed", message: tr("Lint failed") });
  }, [collection]);

  useEffect(() => {
    setFolder("");
    setTab("docs");
    void runLint();
  }, [collection, runLint]);

  useEffect(() => {
    const onFocus = () => {
      void docsApi.reload();
      void collections.reload();
      void runLint();
    };
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [docsApi.reload, collections.reload, runLint]);
  useKnowledgeChanged(() => {
    void docsApi.reload();
    void collections.reload();
    void runLint();
  });

  const info = collections.data?.collections.find((item) => item.name === collection);
  const allDocs = docsApi.data?.docs ?? [];
  const docItems = useMemo(() => allDocs.filter((doc) => !doc.is_source), [allDocs]);
  const sourceItems = useMemo(() => allDocs.filter((doc) => doc.is_source), [allDocs]);
  const findings = useMemo(
    () => (lintData?.findings ?? []).filter((f) => f.collection === collection),
    [lintData, collection],
  );
  const groups = lintData?.groups ?? [];
  const errorCount = lintData?.error_count ?? findings.filter((f) => f.severity === "error").length;
  const warningCount = lintData?.warning_count ?? findings.filter((f) => f.severity === "warning").length;

  const terms = q.trim().toLowerCase().split(/\s+/).filter(Boolean);
  function matchesQuery(doc: KnowledgeDocItem): boolean {
    if (terms.length === 0) return true;
    const haystack = [doc.title, doc.path, doc.description ?? "", doc.aliases.join(" "), doc.type ?? ""]
      .join(" ")
      .toLowerCase();
    return terms.every((term) => haystack.includes(term));
  }

  const folders = useMemo(() => {
    const counts = new Map<string, number>();
    for (const doc of docItems) {
      const key = doc.folder || "(root)";
      counts.set(key, (counts.get(key) ?? 0) + 1);
    }
    return Array.from(counts.entries()).sort((a, b) => {
      if (a[0] === "(root)") return -1;
      if (b[0] === "(root)") return 1;
      return a[0].localeCompare(b[0]);
    });
  }, [docItems]);
  const allTypes = useMemo(
    () => Array.from(new Set(docItems.map((doc) => doc.type).filter((value): value is string => !!value))).sort(),
    [docItems],
  );

  const visibleDocs = useMemo(() => {
    const filtered = docItems.filter((doc) => {
      if (!matchesQuery(doc)) return false;
      if (folder) {
        if (folder === "(root)") {
          if (doc.folder) return false;
        } else if (doc.folder !== folder && !doc.folder.startsWith(`${folder}/`)) {
          return false;
        }
      }
      if (statusFilter === "stale" && doc.verification !== "stale") return false;
      if (statusFilter === "broken" && doc.errors === 0) return false;
      if (statusFilter === "unverified" && doc.verification !== "unverified") return false;
      if (statusFilter === "malformed" && !doc.malformed) return false;
      if (statusFilter === "warnings" && doc.warnings === 0) return false;
      if (typeFilter !== "all" && (doc.type ?? "") !== typeFilter) return false;
      return true;
    });
    const pinned = (doc: KnowledgeDocItem) => (doc.role ? 0 : 1);
    return [...filtered].sort((a, b) => {
      const pin = pinned(a) - pinned(b);
      if (pin !== 0) return pin;
      if (sortBy === "title") return a.title.localeCompare(b.title);
      if (sortBy === "path") return a.path.localeCompare(b.path);
      if (sortBy === "verified") {
        return (a.verified_at ?? "9999").localeCompare(b.verified_at ?? "9999");
      }
      return b.mtime - a.mtime;
    });
  }, [docItems, terms, folder, statusFilter, typeFilter, sortBy]); // eslint-disable-line react-hooks/exhaustive-deps

  const visibleSources = useMemo(
    () =>
      sourceItems.filter((doc) => {
        if (!matchesQuery(doc)) return false;
        if (uncitedOnly && doc.in_links.length > 0) return false;
        return true;
      }),
    [sourceItems, terms, uncitedOnly], // eslint-disable-line react-hooks/exhaustive-deps
  );

  async function deleteDoc() {
    if (!deletePath) return;
    const target = deletePath;
    const res = await api<{ ok: boolean; trash_id: string }>(`/v1/knowledge?path=${encodeURIComponent(target)}`, {
      method: "DELETE",
    });
    setDeletePath(null);
    if (res.ok && res.data) {
      const trashId = res.data.trash_id;
      toast.success(tr("Moved {path} to trash", { path: target }), {
        description: tr("Recoverable from vault/.trash for 30 days"),
        undo: () => {
          void (async () => {
            const restored = await api("/v1/knowledge/restore", {
              method: "POST",
              body: JSON.stringify({ trash_id: trashId }),
            });
            if (restored.ok) {
              toast.success(tr("Document restored"));
              await docsApi.reload();
              await collections.reload();
              await runLint();
            } else {
              toast.error(restored.error?.message ?? tr("Restore failed"), {
                description: restored.error?.next_action,
              });
            }
          })();
        },
      });
      await docsApi.reload();
      await collections.reload();
      await runLint();
    } else {
      toast.error(res.error?.message ?? tr("Delete failed"), { description: res.error?.next_action });
    }
  }

  const tidyPrompt = `Tidy the Coffer knowledge collection "${collection}" under ~/.coffer/vault/knowledge/${collection}: fix stale docs and broken links, keep frontmatter consistent with README rules, and do not delete content. Finish by running \`coffer kb lint ${collection} --json\`.`;

  const folderOptions = Array.from(
    new Set(docItems.map((doc) => doc.folder).filter((value): value is string => !!value)),
  );
  const knownTypes = allTypes;

  return (
    <div>
      <DetailHeader
        icon={<BookOpen className="size-4" />}
        title={info?.title || collection}
        subtitle={`vault/knowledge/${collection}`}
        pill={info ? collectionPill(info) : null}
        onBack={() => navigate("/knowledge")}
        actions={
          <Button size="sm" onClick={() => setNewDocOpen(true)}>
            <Plus /> {tr("New document")}
          </Button>
        }
        toolbar={
          <>
            <SearchField value={q} onChange={setQ} placeholder={tr("Search in collection…")} />
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                void copyText(tidyPrompt).then((ok) =>
                  toast.success(ok ? tr("Tidy prompt copied") : tr("Copy failed")),
                );
              }}
            >
              <Copy /> {tr("Copy tidy prompt")}
            </Button>
          </>
        }
      />
      <ErrorCallout error={docsApi.error ?? collections.error} onRetry={() => void docsApi.reload()} />

      {info?.config_error ? (
        <div className="mb-4 rounded-xl border border-danger/30 bg-danger-soft p-3 text-xs text-danger">
          <div className="font-label">{tr("README invalid")}</div>
          <div className="mt-1">{info.config_error}</div>
          <div className="mt-1 text-text-muted">
            {tr("Privacy could not be parsed; group-chat retrieval is treated as not allowed (fail-closed).")}
          </div>
          <div className="mt-2 flex gap-2">
            <Button size="sm" variant="outline" onClick={() => void openVault(`knowledge/${collection}/README.md`)}>
              {tr("Open README")}
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                void copyText(
                  `Fix the YAML frontmatter in ~/.coffer/vault/knowledge/${collection}/README.md. Parse error: ${info.config_error}. Keep existing rules/entry/visibility keys; run \`coffer kb lint ${collection} --json\` afterwards.`,
                ).then((ok) => toast.success(ok ? tr("Fix prompt copied") : tr("Copy failed")))
              }
            >
              <Copy /> {tr("Copy prompt for agent")}
            </Button>
          </div>
        </div>
      ) : null}

      {info ? (
        <Panel className="mb-4 p-4">
          {info.description ? (
            <p className="line-clamp-2 text-[12px] leading-[17px] text-text-muted">{info.description}</p>
          ) : null}
          <div className={info.description ? "mt-3 border-t border-border-subtle pt-3" : ""}>
            <InfoGrid
              items={[
                {
                  label: tr("Entry"),
                  value: (
                    <span className="font-mono text-[11.5px]">
                      {info.entry || "—"}
                      {info.entry && !info.entry_exists ? ` ${tr("(missing)")}` : ""}
                    </span>
                  ),
                },
                {
                  label: tr("Rules"),
                  value: (
                    <span className="font-mono text-[11.5px]">
                      {info.rules || "—"}
                      {info.rules && !info.rules_exists ? ` ${tr("(missing)")}` : ""}
                    </span>
                  ),
                },
                { label: tr("Uploads"), value: <span className="font-mono text-[11.5px]">{info.uploads || "—"}</span> },
                {
                  label: tr("Stale after"),
                  value: info.stale_days ? tr("{days}d", { days: info.stale_days }) : tr("90/180d"),
                },
                {
                  label: tr("Group chat"),
                  value: (
                    <span
                      title={tr(
                        "visibility: private or allow_group_chat: false hides this collection from group-chat turns",
                      )}
                    >
                      {groupChatLabel(info)}
                    </span>
                  ),
                },
              ]}
            />
          </div>
          <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t border-border-subtle pt-2.5">
            <Button size="sm" variant="ghost" onClick={() => void openVault(`knowledge/${collection}/README.md`)}>
              {tr("Open README")}
            </Button>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => void openVault(`knowledge/${collection}/README.md`, { reveal: true })}
            >
              {tr("Reveal in Finder")}
            </Button>
          </div>
        </Panel>
      ) : null}

      <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
        <div
          className="inline-flex max-w-full items-center gap-0.5 overflow-x-auto rounded-lg border border-border-subtle bg-surface-sunken/80 p-[3px]"
          role="tablist"
          aria-label={tr("Collection sections")}
        >
          {(
            [
              ["docs", tr("Documents {count}", { count: docItems.length })],
              ["sources", tr("Sources {count}", { count: sourceItems.length })],
              [
                "problems",
                warningCount
                  ? tr("Problems {errors} · {warnings}", { errors: errorCount, warnings: warningCount })
                  : tr("Problems {errors}", { errors: errorCount }),
              ],
            ] as const
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              role="tab"
              aria-selected={tab === key}
              onClick={() => setTab(key)}
              className={`h-[26px] shrink-0 whitespace-nowrap rounded-md px-2.5 text-xs transition-[background-color,color,box-shadow,transform] duration-base ease-out active:scale-[0.98] ${
                tab === key
                  ? "bg-surface-raised font-label text-text shadow-lifted"
                  : "font-book text-text-muted hover:text-text"
              }`}
            >
              {label}
            </button>
          ))}
        </div>
        {tab === "docs" ? (
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <select
              value={statusFilter}
              onChange={(event) => setStatusFilter(event.target.value)}
              className="select-inline"
              aria-label={tr("Status filter")}
            >
              <option value="all">{tr("Status: All")}</option>
              <option value="stale">{tr("Stale")}</option>
              <option value="broken">{tr("Has errors")}</option>
              <option value="unverified">{tr("Unverified")}</option>
              <option value="malformed">{tr("Malformed")}</option>
              <option value="warnings">{tr("Has warnings")}</option>
            </select>
            {allTypes.length > 0 ? (
              <select
                value={typeFilter}
                onChange={(event) => setTypeFilter(event.target.value)}
                className="select-inline"
                aria-label={tr("Type filter")}
              >
                <option value="all">{tr("Type: All")}</option>
                {allTypes.map((item) => (
                  <option key={item} value={item}>
                    {item}
                  </option>
                ))}
              </select>
            ) : null}
            <select
              value={sortBy}
              onChange={(event) => setSortBy(event.target.value)}
              className="select-inline"
              aria-label={tr("Sort documents")}
            >
              <option value="updated">{tr("Sort: Updated")}</option>
              <option value="title">{tr("Sort: Title")}</option>
              <option value="verified">{tr("Sort: Verified")}</option>
              <option value="path">{tr("Sort: Path")}</option>
            </select>
          </div>
        ) : null}
      </div>

      {tab === "docs" ? (
        <div className="flex gap-3">
          {folders.length >= 2 ? (
            <nav className="hidden w-[140px] shrink-0 md:block" aria-label={tr("Folders")}>
              <div className="mb-1 px-1.5 text-[11px] font-label text-text-subtle">{tr("Folders")}</div>
              <button
                type="button"
                onClick={() => setFolder("")}
                className={`flex h-7 w-full items-center justify-between rounded px-1.5 text-left text-xs ${
                  folder === "" ? "bg-surface-selected font-label" : "text-text-muted hover:bg-surface-hover"
                }`}
              >
                <span>{tr("All")}</span>
                <span className="text-2xs text-text-subtle">{docItems.length}</span>
              </button>
              {folders.map(([name, count]) => (
                <button
                  key={name}
                  type="button"
                  onClick={() => setFolder(folder === name ? "" : name)}
                  className={`flex h-7 w-full items-center gap-1 rounded px-1.5 text-left text-xs ${
                    folder === name ? "bg-surface-selected font-label" : "text-text-muted hover:bg-surface-hover"
                  }`}
                >
                  <Folder className="size-3 shrink-0 text-text-subtle" />
                  <span className="min-w-0 flex-1 truncate">{name === "(root)" ? tr("(root)") : name}</span>
                  <span className="text-2xs text-text-subtle">{count}</span>
                </button>
              ))}
            </nav>
          ) : null}
          <div className="min-w-0 flex-1">
            <div className="mb-1 flex items-center justify-between text-2xs text-text-subtle">
              <span>
                {visibleDocs.length === docItems.length
                  ? tr("{count} documents", { count: docItems.length })
                  : tr("{shown} of {total}", { shown: visibleDocs.length, total: docItems.length })}
              </span>
              {lintLoading ? <span>{tr("lint running…")}</span> : null}
            </div>
            <div className="list-panel">
              {visibleDocs.map((doc) => (
                <div
                  key={doc.path}
                  className="flex min-h-[48px] items-center gap-2 border-b border-border-subtle px-2.5 py-1.5 last:border-0 hover:bg-surface-hover"
                >
                  <button
                    type="button"
                    onClick={() => void openVault(`knowledge/${doc.path}`)}
                    className="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                    title={tr("Open in editor")}
                  >
                    <span className="flex size-6 shrink-0 items-center justify-center rounded border border-border-subtle bg-surface-sunken">
                      {docIcon(doc)}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="flex items-center gap-1.5">
                        <span className="truncate text-xs font-label text-text">{doc.title}</span>
                        {doc.type ? (
                          <span className="shrink-0 rounded bg-surface-sunken px-1 text-2xs text-text-muted">
                            {doc.type}
                          </span>
                        ) : null}
                        {doc.role ? (
                          <span className="shrink-0 rounded bg-surface-sunken px-1 text-2xs uppercase text-text-subtle">
                            {roleLabel(doc.role)}
                          </span>
                        ) : null}
                      </span>
                      <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-2xs text-text-muted">
                        {doc.description ? <span className="max-w-[420px] truncate">{doc.description}</span> : null}
                        <span className="mono-wrap truncate text-text-subtle">{doc.path}</span>
                      </span>
                    </span>
                    <span className="flex shrink-0 items-center gap-1.5">
                      {doc.errors > 0 ? (
                        <StatusPill
                          tone="error"
                          label={doc.errors === 1 ? tr("1 error") : tr("{count} errors", { count: doc.errors })}
                        />
                      ) : null}
                      {doc.errors === 0 && doc.warnings > 0 ? (
                        <span
                          title={tr("{count} warning(s)", { count: doc.warnings })}
                          className="size-1.5 rounded-full bg-text-subtle/60"
                        />
                      ) : null}
                      {verificationPill(doc)}
                      <span className="w-[58px] text-right text-2xs text-text-subtle">{formatRelative(doc.mtime)}</span>
                    </span>
                  </button>
                  <Button
                    size="icon-sm"
                    variant="ghost"
                    aria-label={tr("Delete {path}", { path: doc.path })}
                    onClick={() => setDeletePath(doc.path)}
                  >
                    <Trash2 />
                  </Button>
                </div>
              ))}
              {visibleDocs.length === 0 ? (
                <div className="px-3 py-6 text-center text-xs text-text-muted">
                  {q || statusFilter !== "all" || typeFilter !== "all" || folder ? (
                    <>
                      {tr("No documents match the current filters.")}{" "}
                      <button
                        type="button"
                        className="text-accent-text hover:underline"
                        onClick={() => {
                          setQ("");
                          setFolder("");
                          setStatusFilter("all");
                          setTypeFilter("all");
                        }}
                      >
                        {tr("Clear filters")}
                      </button>
                    </>
                  ) : (
                    <>
                      {tr("No documents in {collection} yet.", { collection })}{" "}
                      <button
                        type="button"
                        className="text-accent-text hover:underline"
                        onClick={() => setNewDocOpen(true)}
                      >
                        {tr("New document…")}
                      </button>
                    </>
                  )}
                </div>
              ) : null}
            </div>
          </div>
        </div>
      ) : null}

      {tab === "sources" ? (
        <div>
          <div className="mb-2 flex items-center justify-between text-xs text-text-muted">
            <span>
              {tr("{count} source(s) · not counted as docs and not subject to staleness", {
                count: visibleSources.length,
              })}
            </span>
            <label className="flex items-center gap-1.5">
              <input type="checkbox" checked={uncitedOnly} onChange={(event) => setUncitedOnly(event.target.checked)} />
              {tr("Uncited only")}
            </label>
          </div>
          <div className="list-panel">
            {visibleSources.map((doc) => (
              <button
                type="button"
                key={doc.path}
                onClick={() => void openVault(`knowledge/${doc.path}`)}
                className="flex w-full items-center gap-3 border-b border-border-subtle px-3 py-2 text-left text-xs last:border-0 hover:bg-surface-hover"
              >
                <FileText className="size-3.5 shrink-0 text-text-subtle" />
                <span className="min-w-0 flex-1">
                  <span className="block truncate font-label">{doc.title}</span>
                  <span className="mono-wrap block truncate text-2xs text-text-subtle">{doc.path}</span>
                </span>
                <span className="hidden max-w-[220px] truncate text-2xs text-text-muted sm:block">
                  {doc.origin ?? "—"}
                </span>
                <span className="w-[86px] shrink-0 text-right text-2xs text-text-subtle">
                  {doc.retrieved_at ?? "—"}
                </span>
                <span className="w-[86px] shrink-0 text-right text-2xs text-text-muted">
                  {tr("Cited by {count}", { count: doc.in_links.length })}
                </span>
                <span className="w-[86px] shrink-0 text-right text-2xs text-text-muted">
                  {tr("{count} file(s)", { count: doc.attachments })}
                </span>
              </button>
            ))}
            {visibleSources.length === 0 ? (
              <div className="px-3 py-6 text-center text-xs text-text-muted">
                {sourceItems.length === 0
                  ? tr(
                      "No sources yet. Ask an agent to import raw files into the collection's uploads folder with origin and retrieved_at frontmatter.",
                    )
                  : tr("No sources match the current filter.")}
              </div>
            ) : null}
          </div>
        </div>
      ) : null}

      {tab === "problems" ? (
        <div>
          {lintError ? (
            <ErrorCallout error={lintError} title={tr("Lint failed")} onRetry={() => void runLint()} />
          ) : null}
          <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs text-text-muted">
            <span>
              {tr("{errors} error(s) · {warnings} warning(s) ·", { errors: errorCount, warnings: warningCount })}{" "}
              <button type="button" className="text-accent-text hover:underline" onClick={() => void runLint()}>
                {lintLoading ? tr("running…") : tr("Re-run lint")}
              </button>
            </span>
            {groups.some((group) => group.severity === "error") ? (
              <Button
                size="sm"
                variant="outline"
                onClick={() =>
                  void copyText(
                    groups
                      .filter((group) => group.severity === "error")
                      .map((group) => group.agent_prompt)
                      .join("\n\n"),
                  ).then((ok) => toast.success(ok ? tr("Fix prompt copied") : tr("Copy failed")))
                }
              >
                <Copy /> {tr("Copy fix prompt")}
              </Button>
            ) : null}
          </div>
          {lintLoading && !lintData ? (
            <div className="rounded-xl border border-border bg-surface-raised p-4 text-xs text-text-muted">
              {tr("Checking collection…")}
            </div>
          ) : null}
          {!lintLoading && lintData && groups.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border p-6 text-center text-xs text-text-muted">
              {tr("No problems found in {collection}.", { collection })}
            </div>
          ) : null}
          <div className="grid gap-3">
            {(["error", "warning"] as const).map((severity) => {
              const severityGroups = groups.filter((group) => group.severity === severity);
              if (severityGroups.length === 0) return null;
              return (
                <div key={severity} className="rounded-xl border border-border bg-surface-raised">
                  <div className="border-b border-border-subtle px-3 py-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
                    {severity === "error"
                      ? tr("Errors · {count}", { count: errorCount })
                      : tr("Warnings · {count}", { count: warningCount })}
                  </div>
                  {severityGroups.map((group) => (
                    <ProblemGroup
                      key={`${group.kind}-${group.severity}`}
                      group={group}
                      findings={findings.filter(
                        (finding) => finding.kind === group.kind && finding.severity === group.severity,
                      )}
                      defaultOpen={severity === "error"}
                      open={expandedGroups[`${group.kind}-${group.severity}`] ?? severity === "error"}
                      onToggle={() =>
                        setExpandedGroups((prev) => ({
                          ...prev,
                          [`${group.kind}-${group.severity}`]: !(
                            prev[`${group.kind}-${group.severity}`] ?? severity === "error"
                          ),
                        }))
                      }
                      onOpenDoc={(path, line) => void openVault(`knowledge/${path}`, { line })}
                      onCopyPrompt={(prompt) =>
                        void copyText(prompt).then((ok) =>
                          toast.success(ok ? tr("Fix prompt copied") : tr("Copy failed")),
                        )
                      }
                    />
                  ))}
                </div>
              );
            })}
          </div>
        </div>
      ) : null}

      <ConfirmDialog
        open={!!deletePath}
        onOpenChange={(open) => {
          if (!open) setDeletePath(null);
        }}
        title={tr("Move {path} to trash?", { path: deletePath ?? tr("document") })}
        description={tr(
          "The file moves to vault/.trash and can be restored within 30 days from the Undo toast or `vault/.trash`.",
        )}
        confirmLabel={tr("Move to trash")}
        onConfirm={() => void deleteDoc()}
      />
      <NewDocumentDialog
        open={newDocOpen}
        onOpenChange={setNewDocOpen}
        collections={collections.data?.collections ?? []}
        defaultCollection={collection}
        knownFolders={folderOptions}
        knownTypes={knownTypes}
        onCreated={async (path) => {
          await docsApi.reload();
          await collections.reload();
          await runLint();
          await openVault(`knowledge/${path}`);
        }}
      />
      <TestSearchDialog
        open={testOpen}
        onOpenChange={setTestOpen}
        initialQuery={q}
        collections={collections.data?.collections ?? []}
        defaultCollection={collection}
        onOpen={(path) => void openVault(`knowledge/${path}`)}
      />
    </div>
  );
}

function ProblemGroup({
  group,
  findings,
  defaultOpen,
  open,
  onToggle,
  onOpenDoc,
  onCopyPrompt,
}: {
  group: KbLintGroup;
  findings: KbLintFinding[];
  defaultOpen: boolean;
  open: boolean;
  onToggle: () => void;
  onOpenDoc: (path: string, line?: number | null) => void;
  onCopyPrompt: (prompt: string) => void;
}) {
  const expanded = open;
  return (
    <div className="border-b border-border-subtle last:border-0">
      <div className="flex flex-wrap items-center gap-2 px-3 py-2 text-xs">
        <button
          type="button"
          onClick={onToggle}
          className="flex min-w-0 flex-1 items-center gap-2 text-left"
          aria-expanded={expanded}
        >
          {expanded ? (
            <ChevronDown className="size-3.5 text-text-subtle" />
          ) : (
            <ChevronRight className="size-3.5 text-text-subtle" />
          )}
          <span className="mono-wrap font-mono text-2xs text-text">{group.kind}</span>
          <span className="shrink-0 text-2xs text-text-subtle">{group.count}</span>
          <span className="truncate text-2xs text-text-muted">{group.message || defaultOpen}</span>
        </button>
        <Button size="sm" variant="ghost" onClick={() => onCopyPrompt(group.agent_prompt)}>
          <Copy /> {tr("Copy fix prompt")}
        </Button>
      </div>
      {expanded ? (
        <div className="border-t border-border-subtle bg-surface-sunken/40">
          {findings.slice(0, 100).map((finding, index) => (
            <button
              type="button"
              key={`${finding.path ?? "x"}-${finding.line ?? 0}-${index}`}
              onClick={() => {
                if (finding.path) onOpenDoc(finding.path, finding.line);
              }}
              className="flex w-full items-start gap-2 border-b border-border-subtle px-5 py-1.5 text-left text-2xs last:border-0 hover:bg-surface-hover"
            >
              <AlertTriangle className="mt-0.5 size-3 shrink-0 text-text-subtle" />
              <span className="mono-wrap min-w-0 flex-1 text-text">
                {finding.path ?? finding.collection ?? tr("collection")}
                {finding.line ? `:${finding.line}` : ""}
              </span>
              <span className="min-w-0 flex-[2] text-text-muted">{finding.message}</span>
            </button>
          ))}
          {findings.length > 100 ? (
            <div className="px-5 py-1.5 text-2xs text-text-subtle">
              {tr("+{count} more — use Copy fix prompt for the full list.", { count: findings.length - 100 })}
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
