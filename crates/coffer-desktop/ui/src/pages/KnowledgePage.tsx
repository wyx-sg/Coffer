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
  PageHeader,
  SearchField,
  SkeletonCards,
  StatusPill,
  toneForStatus,
  type StatusTone,
} from "@/components/AppUi";
import { copyText, formatRelative, navigate, useApi, useQueryState } from "@/lib/hooks";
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
  try {
    return localStorage.getItem("coffer.editor") ?? "system";
  } catch {
    return "system";
  }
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
        toast.error(res.error?.message ?? "Could not open file", {
          description: res.error?.next_action ?? "Vault-relative path copied instead",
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

function hostModeTitle(mode: string): string {
  if (mode === "reference") return "Linked by reference — edits apply immediately";
  if (mode === "inline_copy") return "Inline copy — re-sync after edits";
  return "This host does not support global instructions";
}

function collectionPill(col: KbCollectionSummary) {
  if (col.config_error) return <StatusPill tone="error" label="README invalid" />;
  if (col.broken_link_count > 0) return <StatusPill tone="error" label={`${col.broken_link_count} broken`} />;
  if (col.stale_count > 0) return <StatusPill tone="warn" label={`${col.stale_count} stale`} />;
  if (col.doc_count === 0) return <StatusPill tone="off" label="Empty" />;
  return <StatusPill tone="ok" label="Healthy" />;
}

function groupChatLabel(col: KbCollectionSummary): string {
  if (col.private_for_group) return "🔒 Off";
  if (col.allow_group_chat === true) return "On";
  if (col.allow_group_chat === false) return "Off";
  return "Default";
}

function verificationPill(doc: KnowledgeDocItem) {
  if (doc.is_source) return null;
  if (doc.malformed) return <StatusPill tone="error" label="Malformed" />;
  const age = doc.age_days;
  if (doc.verification === "fresh") {
    return <StatusPill tone="ok" label={age !== null && age !== undefined ? `Verified ${age}d` : "Verified"} />;
  }
  if (doc.verification === "stale") {
    return (
      <StatusPill
        tone="warn"
        label={age !== null && age !== undefined ? `Stale ${age}d` : "Stale"}
        title={`Stale after ${doc.stale_after_days}d`}
      />
    );
  }
  if (doc.verification === "invalid") return <StatusPill tone="error" label="Invalid date" />;
  return <StatusPill tone="off" label="Unverified" />;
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
  }, [collections, docs, global]);

  useEffect(() => {
    const onFocus = () => void reloadAll();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, [reloadAll]);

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
      const haystack = [
        doc.title,
        doc.path,
        doc.description ?? "",
        doc.aliases.join(" "),
        doc.type ?? "",
      ]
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
      toast.success("Global instructions synced to agents");
      await reloadAll();
    } else {
      toast.error(res.error?.message ?? "Sync to agents failed", { description: res.error?.next_action });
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
      if (res.data?.created) toast.success("Created global.md");
    } else {
      toast.error(res.error?.message ?? "Could not create global.md", { description: res.error?.next_action });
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
            ? "Knowledge looks healthy"
            : `No errors · ${res.data.warning_count} warning(s)`
          : `${res.data.error_count} error(s) found`,
      );
    } else {
      toast.error(res.error?.message ?? "Knowledge check failed", { description: res.error?.next_action });
    }
  }

  const tidyPrompt = `Tidy my Coffer knowledge collections under ~/.coffer/vault/knowledge: summarize stale docs, fix broken internal links, migrate frontmatter to verified_at (YYYY-MM-DD), and keep each collection README frontmatter accurate. Finish by running \`coffer kb lint --json\`.`;

  return (
    <div>
      <PageHeader
        title="Knowledge"
        subtitle="Pure Markdown collections indexed for agents; edit content in your editor or with an agent."
        actions={
          <>
            <SearchField value={q} onChange={setQ} placeholder="Search knowledge…" />
            <Button size="sm" onClick={() => setNewDocOpen(true)}>
              <Plus /> New document
            </Button>
            <Button size="sm" variant="outline" onClick={() => setNewColOpen(true)}>
              <Library /> New collection
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                setTestSeed(q);
                setTestOpen(true);
              }}
            >
              <Search /> Search as agent
            </Button>
            <Button size="sm" variant="outline" loading={lintLoading} onClick={() => void checkAll()}>
              <RefreshCw /> Check all
            </Button>
          </>
        }
      />
      <ErrorCallout
        error={collections.error ?? docs.error ?? global.error}
        onRetry={() => void reloadAll()}
      />

      <div className="mb-4 rounded-xl border border-border bg-surface-raised p-4 shadow-lifted">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="flex min-w-0 items-start gap-3">
            <span className="flex size-8 shrink-0 items-center justify-center rounded-lg border border-border-subtle bg-surface-sunken">
              <Library className="size-4" />
            </span>
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <span className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
                  Global instructions · Always loaded
                </span>
                {globalData?.too_long ? (
                  <StatusPill
                    tone="warn"
                    label={`${globalData.line_count} lines`}
                    title="Always-loaded instructions cost tokens every turn"
                  />
                ) : null}
                {globalData && !globalData.exists ? <StatusPill tone="off" label="Not created" /> : null}
                {globalData?.exists && !globalData.too_long ? (
                  <StatusPill tone="ok" label={`${globalData.line_count} lines`} />
                ) : null}
              </div>
              <div className="mono-wrap mt-1 text-xs text-text-muted">
                {globalData?.path || "~/.coffer/vault/instructions/global.md"}
                {globalData?.exists && globalData.mtime ? ` · edited ${formatRelative(globalData.mtime)}` : ""}
              </div>
              <div className="mt-2 flex flex-wrap gap-1.5">
                {visibleHosts.map((host) => (
                  <button
                    key={host.id}
                    type="button"
                    title={`${hostModeTitle(host.mode)}${host.reason ? ` — ${host.reason}` : ""}`}
                    onClick={() => {
                      if (host.status === "malformed" || host.status === "outdated" || host.status === "missing") {
                        navigate(`/agents/${encodeURIComponent(host.id)}`);
                      }
                    }}
                    className="inline-flex items-center gap-1.5 rounded bg-surface-sunken px-1.5 py-0.5 text-2xs text-text-muted hover:bg-surface-hover"
                  >
                    {host.display_name}
                    {host.enabled ? (
                      <StatusPill tone={hostTone(host.status)} label={host.status} />
                    ) : (
                      <StatusPill tone="off" label="Off" />
                    )}
                  </button>
                ))}
                {visibleHosts.length === 0 ? (
                  <span className="text-2xs text-text-muted">No agent hosts detected yet.</span>
                ) : null}
              </div>
              {globalData?.warning ? <div className="mt-1 text-xs text-warning">{globalData.warning}</div> : null}
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            {needsSync ? (
              <Button size="sm" variant="outline" loading={busy === "sync-agents"} onClick={() => void syncToAgents()}>
                <RefreshCw /> Sync to agents
              </Button>
            ) : null}
            {globalData && !globalData.exists ? (
              <Button size="sm" loading={busy === "create-global"} onClick={() => void createGlobal()}>
                <Plus /> Create global.md
              </Button>
            ) : (
              <Button size="sm" variant="outline" onClick={() => void openVault("instructions/global.md")}>
                <ExternalLink /> Open in editor
              </Button>
            )}
          </div>
        </div>
      </div>

      {lintResult ? (
        <div
          className={`mb-4 rounded-xl border p-3 text-xs ${
            lintResult.error_count > 0 ? "border-danger/30 bg-danger-soft text-danger" : "border-border bg-surface-raised text-text-muted"
          }`}
        >
          <div className="mb-1 flex flex-wrap items-center justify-between gap-2">
            <span className="font-label">
              Check result · {lintResult.error_count} error(s) · {lintResult.warning_count} warning(s) across {lintResult.docs_checked} docs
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
                  ).then((ok) => toast.success(ok ? "Fix prompt copied" : "Copy failed"))
                }
              >
                <Copy /> Copy fix prompt
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setLintResult(null)}>
                Dismiss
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
      <div className="mb-2 mt-5 flex items-center justify-between gap-2">
        <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
          Collections · {matchingCollections.length}
        </div>
        <Button
          size="sm"
          variant="ghost"
          onClick={() =>
            void copyText(tidyPrompt).then((ok) => toast.success(ok ? "Tidy prompt copied" : "Copy failed"))
          }
        >
          <Copy /> Copy tidy prompt
        </Button>
      </div>
      <EntityGrid>
        {matchingCollections.map((col) => {
          const title = col.title?.trim() || col.name;
          const footerText =
            col.entry || col.rules
              ? [col.entry ? `Entry ${col.entry}` : "", col.rules ? `Rules ${col.rules}` : ""]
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
                { label: "Docs", value: `${col.doc_count}${col.source_count ? ` · ${col.source_count} src` : ""}` },
                { label: "Updated", value: col.updated_at ? formatRelative(col.updated_at) : "—" },
                { label: "Stale", value: col.stale_count > 0 ? `${col.stale_count} / ${col.doc_count}` : "—" },
                { label: "Group chat", value: groupChatLabel(col) },
              ]}
              footerLeft={<span className="truncate">{footerText}</span>}
              onClick={() => navigate(`/knowledge/c/${encodeURIComponent(col.name)}`)}
            />
          );
        })}
        {matchingCollections.length === 0 && q ? (
          <EmptyState
            className="entity-grid-span"
            title={`No collections match "${q}"`}
            action={
              <Button size="sm" onClick={() => setQ("")}>
                Clear search
              </Button>
            }
          />
        ) : null}
        {allCollections.length === 0 && !collections.loading ? (
          <EmptyState
            className="entity-grid-span"
            icon={<BookOpen className="size-5" />}
            title="No knowledge collections yet"
            description="Create a collection folder with a README under vault/knowledge/, or ask an agent to organize your notes."
            action={
              <>
                <Button size="sm" onClick={() => setNewColOpen(true)}>
                  <Plus /> New collection
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  onClick={() =>
                    void copyText(tidyPrompt).then((ok) =>
                      toast.success(ok ? "Prompt copied — paste it into your agent" : "Copy failed"),
                    )
                  }
                >
                  <Copy /> Copy prompt for agent
                </Button>
              </>
            }
          />
        ) : null}
      </EntityGrid>

      {q && matchingDocs.length > 0 ? (
        <div className="mt-6">
          <div className="mb-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
            Documents · {matchingDocs.length} of {allDocs.length}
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
                    <span>Show all {list.length} in {collectionName}</span>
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
            <Search className="size-3.5" /> Search contents for "{q}" as an agent would →
          </button>
        </div>
      ) : null}
      {q && matchingDocs.length === 0 && matchingCollections.length === 0 ? (
        <div className="mt-6 rounded-xl border border-dashed border-border p-4 text-center text-xs text-text-muted">
          No collections or documents match "{q}".{" "}
          <button
            type="button"
            className="text-accent-text hover:underline"
            onClick={() => {
              setTestSeed(q);
              setTestOpen(true);
            }}
          >
            Search contents as an agent →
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
      setError("Choose a collection");
      return;
    }
    if (!fileName.trim()) {
      setError("File name is required");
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
      toast.success("Document created");
      await onCreated(res.data.path);
      return;
    }
    const message = res.error?.message ?? "Create failed";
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
          <DialogTitle>New knowledge document</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label="Collection">
            <select
              value={collection}
              onChange={(event) => setCollection(event.target.value)}
              className="h-control-md w-full rounded-md border border-border bg-surface-raised px-2.5 text-xs text-text"
            >
              {collections.length === 0 ? <option value="">No collections yet</option> : null}
              {collections.map((col) => (
                <option key={col.name} value={col.name}>
                  {col.title || col.name}
                </option>
              ))}
            </select>
          </FormRow>
          <FormRow label="Folder" hint="Leave empty for collection root; defaults to pages/ when it exists.">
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
          <FormRow label="Title">
            <Input value={title} onChange={(event) => setTitle(event.target.value)} placeholder="Deploy checklist" />
          </FormRow>
          <FormRow label="File name">
            <Input
              value={fileName}
              onChange={(event) => setFileName(event.target.value)}
              placeholder="deploy-checklist"
            />
          </FormRow>
          <FormRow label="Type" hint="Optional; e.g. how-to, concept, runbook.">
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
                  Open existing
                </button>
              ) : null}
            </div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button loading={busy} onClick={() => void create()}>
            Create & open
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
      setError("Name is required");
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
      toast.success("Collection created");
      await onCreated(res.data.name);
    } else {
      setError(res.error?.message ?? "Create failed");
    }
  }

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-[440px]">
        <DialogHeader>
          <DialogTitle>New collection</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <FormRow label="Name" hint="Directory name under vault/knowledge/ (letters, digits, - or _).">
            <Input value={name} onChange={(event) => setName(event.target.value)} placeholder="runbooks" />
          </FormRow>
          <FormRow label="Title">
            <Input value={title} onChange={(event) => setTitle(event.target.value)} placeholder="Runbooks" />
          </FormRow>
          <div className="flex items-center justify-between gap-3 text-xs">
            <div>
              <div className="font-label">Allow group chat retrieval</div>
              <div className="text-2xs text-text-muted">
                Off by default (fail-closed): group chat turns cannot retrieve this collection.
              </div>
            </div>
            <Switch checked={allowGroupChat} onCheckedChange={setAllowGroupChat} aria-label="Allow group chat retrieval" />
          </div>
          {error ? (
            <div className="rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger">{error}</div>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            Cancel
          </Button>
          <Button loading={busy} onClick={() => void create()}>
            Create collection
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
    else setError(res.error ? `${res.error.message}${res.error.next_action ? ` — ${res.error.next_action}` : ""}` : "Search failed");
  }

  const cliCommand = `coffer kb search ${JSON.stringify(query.trim())}${collection ? ` --collection ${collection}` : ""}${includeSources ? " --include-sources" : ""}${simulateGroup ? " --simulate-group-turn" : ""} --json`;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-h-[82vh] max-w-[660px] overflow-y-auto">
        <DialogHeader>
          <DialogTitle>Search as agent</DialogTitle>
        </DialogHeader>
        <div className="grid gap-3">
          <div className="flex gap-2">
            <Input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder="recovery approval"
              onKeyDown={(event) => {
                if (event.key === "Enter") void search();
              }}
            />
            <Button loading={busy} onClick={() => void search()}>
              <Search /> Search
            </Button>
          </div>
          <div className="flex flex-wrap items-center gap-3 text-xs">
            <label className="flex items-center gap-1.5">
              Collection
              <select
                value={collection}
                onChange={(event) => setCollection(event.target.value)}
                className="h-7 rounded-md border border-border bg-surface-raised px-2 text-xs"
              >
                <option value="">All</option>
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
              Include sources
            </label>
            <label
              className="flex items-center gap-1.5"
              title="Simulates a group-chat turn to verify collection privacy rules; grants no permissions."
            >
              <input
                type="checkbox"
                checked={simulateGroup}
                onChange={(event) => setSimulateGroup(event.target.checked)}
              />
              As group chat
            </label>
          </div>
          {error ? <div className="rounded-lg border border-danger/30 bg-danger-soft px-3 py-2 text-xs text-danger">{error}</div> : null}
          {result ? (
            <>
              <div className="flex flex-wrap items-center justify-between gap-2 text-2xs text-text-muted">
                <span>
                  {result.hits.length} hits of {result.total_candidates} candidates · {result.elapsed_ms} ms
                </span>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() =>
                    void copyText(cliCommand).then((ok) => toast.success(ok ? "CLI command copied" : "Copy failed"))
                  }
                >
                  <Copy /> Copy CLI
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
                        {index + 1}. {String(hit.title ?? hit.path ?? "Hit")}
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
                      {hit.stale ? <StatusPill tone="warn" label="stale" /> : null}
                    </div>
                    {hit.summary ? <div className="mt-1 line-clamp-2 text-2xs text-text-muted">{hit.summary}</div> : null}
                  </button>
                ))}
                {result.hits.length === 0 ? <div className="text-xs text-text-muted">No hits.</div> : null}
              </div>
              {result.excluded_collections?.length ? (
                <div className="text-2xs text-text-muted">
                  Excluded by group-chat privacy: {result.excluded_collections.join(", ")}
                </div>
              ) : null}
            </>
          ) : null}
        </div>
        <DialogFooter>
          <Button variant="ghost" onClick={() => onOpenChange(false)}>
            Close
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
  const [lintError, setLintError] = useState<{ error_code: string; message: string; next_action?: string } | null>(null);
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
    else setLintError(res.error ?? { error_code: "lint_failed", message: "Lint failed" });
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
  }, [docsApi, collections, runLint]);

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
    const haystack = [
      doc.title,
      doc.path,
      doc.description ?? "",
      doc.aliases.join(" "),
      doc.type ?? "",
    ]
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
    () =>
      Array.from(new Set(docItems.map((doc) => doc.type).filter((value): value is string => !!value))).sort(),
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
    const res = await api<{ ok: boolean; trash_id: string }>(
      `/v1/knowledge?path=${encodeURIComponent(target)}`,
      { method: "DELETE" },
    );
    setDeletePath(null);
    if (res.ok && res.data) {
      const trashId = res.data.trash_id;
      toast.success(`Moved ${target} to trash`, {
        description: "Recoverable from vault/.trash for 30 days",
        undo: () => {
          void (async () => {
            const restored = await api("/v1/knowledge/restore", {
              method: "POST",
              body: JSON.stringify({ trash_id: trashId }),
            });
            if (restored.ok) {
              toast.success("Document restored");
              await docsApi.reload();
              await collections.reload();
              await runLint();
            } else {
              toast.error(restored.error?.message ?? "Restore failed", { description: restored.error?.next_action });
            }
          })();
        },
      });
      await docsApi.reload();
      await collections.reload();
      await runLint();
    } else {
      toast.error(res.error?.message ?? "Delete failed", { description: res.error?.next_action });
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
          <>
            <SearchField value={q} onChange={setQ} placeholder="Search in collection…" />
            <Button size="sm" onClick={() => setNewDocOpen(true)}>
              <Plus /> New document
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => {
                void copyText(tidyPrompt).then((ok) => toast.success(ok ? "Tidy prompt copied" : "Copy failed"));
              }}
            >
              <Copy /> Copy tidy prompt
            </Button>
          </>
        }
      />
      <ErrorCallout error={docsApi.error ?? collections.error} onRetry={() => void docsApi.reload()} />

      {info?.config_error ? (
        <div className="mb-4 rounded-xl border border-danger/30 bg-danger-soft p-3 text-xs text-danger">
          <div className="font-label">README invalid</div>
          <div className="mt-1">{info.config_error}</div>
          <div className="mt-1 text-text-muted">
            Privacy could not be parsed; group-chat retrieval is treated as not allowed (fail-closed).
          </div>
          <div className="mt-2 flex gap-2">
            <Button size="sm" variant="outline" onClick={() => void openVault(`knowledge/${collection}/README.md`)}>
              Open README
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() =>
                void copyText(
                  `Fix the YAML frontmatter in ~/.coffer/vault/knowledge/${collection}/README.md. Parse error: ${info.config_error}. Keep existing rules/entry/visibility keys; run \`coffer kb lint ${collection} --json\` afterwards.`,
                ).then((ok) => toast.success(ok ? "Fix prompt copied" : "Copy failed"))
              }
            >
              <Copy /> Copy prompt for agent
            </Button>
          </div>
        </div>
      ) : null}

      {info ? (
        <div className="mb-4 rounded-xl border border-border bg-surface-raised p-4 shadow-lifted">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-0 flex-1">
              {info.description ? (
                <p className="line-clamp-2 text-xs text-text-muted">{info.description}</p>
              ) : null}
              <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1.5 text-2xs text-text-muted">
                <button
                  type="button"
                  className="inline-flex items-center gap-1 hover:text-text"
                  onClick={() => void openVault(`knowledge/${collection}/README.md`)}
                >
                  Open README
                </button>
                <button
                  type="button"
                  className="inline-flex items-center gap-1 hover:text-text"
                  onClick={() => void openVault(`knowledge/${collection}/README.md`, { reveal: true })}
                >
                  Reveal in Finder
                </button>
                {info.entry ? (
                  <span>
                    Entry <span className="font-mono text-text">{info.entry}</span>
                    {!info.entry_exists ? " (missing)" : ""}
                  </span>
                ) : null}
                {info.rules ? (
                  <span>
                    Rules <span className="font-mono text-text">{info.rules}</span>
                    {!info.rules_exists ? " (missing)" : ""}
                  </span>
                ) : null}
                <span>
                  Uploads <span className="font-mono text-text">{info.uploads || "—"}</span>
                </span>
                <span>
                  Stale after <span className="text-text">{info.stale_days ? `${info.stale_days}d` : "90/180d"}</span>
                </span>
                <span title="visibility: private or allow_group_chat: false hides this collection from group-chat turns">
                  Group chat <span className="text-text">{groupChatLabel(info)}</span>
                </span>
              </div>
            </div>
          </div>
        </div>
      ) : null}

      <div className="mb-3 flex flex-wrap items-center justify-between gap-2 border-b border-border-subtle pb-2">
        <div className="flex items-center gap-1" role="tablist" aria-label="Collection sections">
          {(
            [
              ["docs", `Documents ${docItems.length}`],
              ["sources", `Sources ${sourceItems.length}`],
              ["problems", `Problems ${errorCount}${warningCount ? ` · ${warningCount}` : ""}`],
            ] as const
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              role="tab"
              aria-selected={tab === key}
              onClick={() => setTab(key)}
              className={`h-7 rounded-md px-2.5 text-xs transition-colors ${
                tab === key
                  ? "bg-surface-selected font-label text-text"
                  : "text-text-muted hover:bg-surface-hover hover:text-text"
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
              className="h-7 rounded-md border border-border bg-surface-raised px-2 text-xs"
              aria-label="Status filter"
            >
              <option value="all">Status: All</option>
              <option value="stale">Stale</option>
              <option value="broken">Has errors</option>
              <option value="unverified">Unverified</option>
              <option value="malformed">Malformed</option>
              <option value="warnings">Has warnings</option>
            </select>
            {allTypes.length > 0 ? (
              <select
                value={typeFilter}
                onChange={(event) => setTypeFilter(event.target.value)}
                className="h-7 rounded-md border border-border bg-surface-raised px-2 text-xs"
                aria-label="Type filter"
              >
                <option value="all">Type: All</option>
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
              className="h-7 rounded-md border border-border bg-surface-raised px-2 text-xs"
              aria-label="Sort documents"
            >
              <option value="updated">Sort: Updated</option>
              <option value="title">Sort: Title</option>
              <option value="verified">Sort: Verified</option>
              <option value="path">Sort: Path</option>
            </select>
          </div>
        ) : null}
      </div>

      {tab === "docs" ? (
        <div className="flex gap-3">
          {folders.length >= 2 ? (
            <nav className="hidden w-[140px] shrink-0 md:block" aria-label="Folders">
              <div className="mb-1 px-1.5 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">Folders</div>
              <button
                type="button"
                onClick={() => setFolder("")}
                className={`flex h-7 w-full items-center justify-between rounded px-1.5 text-left text-xs ${
                  folder === "" ? "bg-surface-selected font-label" : "text-text-muted hover:bg-surface-hover"
                }`}
              >
                <span>All</span>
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
                  <span className="min-w-0 flex-1 truncate">{name}</span>
                  <span className="text-2xs text-text-subtle">{count}</span>
                </button>
              ))}
            </nav>
          ) : null}
          <div className="min-w-0 flex-1">
            <div className="mb-1 flex items-center justify-between text-2xs text-text-subtle">
              <span>
                {visibleDocs.length === docItems.length
                  ? `${docItems.length} documents`
                  : `${visibleDocs.length} of ${docItems.length}`}
              </span>
              {lintLoading ? <span>lint running…</span> : null}
            </div>
            <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
              {visibleDocs.map((doc) => (
                <div
                  key={doc.path}
                  className="flex min-h-[48px] items-center gap-2 border-b border-border-subtle px-2.5 py-1.5 last:border-0 hover:bg-surface-hover"
                >
                  <button
                    type="button"
                    onClick={() => void openVault(`knowledge/${doc.path}`)}
                    className="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                    title="Open in editor"
                  >
                    <span className="flex size-6 shrink-0 items-center justify-center rounded border border-border-subtle bg-surface-sunken">
                      {docIcon(doc)}
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="flex items-center gap-1.5">
                        <span className="truncate text-xs font-label text-text">{doc.title}</span>
                        {doc.type ? (
                          <span className="shrink-0 rounded bg-surface-sunken px-1 text-2xs text-text-muted">{doc.type}</span>
                        ) : null}
                        {doc.role ? (
                          <span className="shrink-0 rounded bg-surface-sunken px-1 text-2xs uppercase text-text-subtle">
                            {doc.role}
                          </span>
                        ) : null}
                      </span>
                      <span className="mt-0.5 flex min-w-0 items-center gap-1.5 text-2xs text-text-muted">
                        {doc.description ? (
                          <span className="max-w-[420px] truncate">{doc.description}</span>
                        ) : null}
                        <span className="mono-wrap truncate text-text-subtle">{doc.path}</span>
                      </span>
                    </span>
                    <span className="flex shrink-0 items-center gap-1.5">
                      {doc.errors > 0 ? <StatusPill tone="error" label={`${doc.errors} error${doc.errors > 1 ? "s" : ""}`} /> : null}
                      {doc.errors === 0 && doc.warnings > 0 ? (
                        <span title={`${doc.warnings} warning(s)`} className="size-1.5 rounded-full bg-text-subtle/60" />
                      ) : null}
                      {verificationPill(doc)}
                      <span className="w-[58px] text-right text-2xs text-text-subtle">
                        {formatRelative(doc.mtime)}
                      </span>
                    </span>
                  </button>
                  <Button
                    size="icon-sm"
                    variant="ghost"
                    aria-label={`Delete ${doc.path}`}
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
                      No documents match the current filters.{" "}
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
                        Clear filters
                      </button>
                    </>
                  ) : (
                    <>
                      No documents in {collection} yet.{" "}
                      <button
                        type="button"
                        className="text-accent-text hover:underline"
                        onClick={() => setNewDocOpen(true)}
                      >
                        New document…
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
            <span>{visibleSources.length} source(s) · not counted as docs and not subject to staleness</span>
            <label className="flex items-center gap-1.5">
              <input
                type="checkbox"
                checked={uncitedOnly}
                onChange={(event) => setUncitedOnly(event.target.checked)}
              />
              Uncited only
            </label>
          </div>
          <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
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
                  Cited by {doc.in_links.length}
                </span>
                <span className="w-[86px] shrink-0 text-right text-2xs text-text-muted">
                  {doc.attachments} file(s)
                </span>
              </button>
            ))}
            {visibleSources.length === 0 ? (
              <div className="px-3 py-6 text-center text-xs text-text-muted">
                {sourceItems.length === 0
                  ? "No sources yet. Ask an agent to import raw files into the collection's uploads folder with origin and retrieved_at frontmatter."
                  : "No sources match the current filter."}
              </div>
            ) : null}
          </div>
        </div>
      ) : null}

      {tab === "problems" ? (
        <div>
          {lintError ? (
            <ErrorCallout error={lintError} title="Lint failed" onRetry={() => void runLint()} />
          ) : null}
          <div className="mb-2 flex flex-wrap items-center justify-between gap-2 text-xs text-text-muted">
            <span>
              {errorCount} error(s) · {warningCount} warning(s) ·{" "}
              <button type="button" className="text-accent-text hover:underline" onClick={() => void runLint()}>
                {lintLoading ? "running…" : "Re-run lint"}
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
                  ).then((ok) => toast.success(ok ? "Fix prompt copied" : "Copy failed"))
                }
              >
                <Copy /> Copy fix prompt
              </Button>
            ) : null}
          </div>
          {lintLoading && !lintData ? (
            <div className="rounded-xl border border-border bg-surface-raised p-4 text-xs text-text-muted">Checking collection…</div>
          ) : null}
          {!lintLoading && lintData && groups.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border p-6 text-center text-xs text-text-muted">
              No problems found in {collection}.
            </div>
          ) : null}
          <div className="grid gap-3">
            {(["error", "warning"] as const).map((severity) => {
              const severityGroups = groups.filter((group) => group.severity === severity);
              if (severityGroups.length === 0) return null;
              return (
                <div key={severity} className="rounded-xl border border-border bg-surface-raised">
                  <div className="border-b border-border-subtle px-3 py-2 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
                    {severity === "error" ? `Errors · ${errorCount}` : `Warnings · ${warningCount}`}
                  </div>
                  {severityGroups.map((group) => (
                    <ProblemGroup
                      key={`${group.kind}-${group.severity}`}
                      group={group}
                      findings={findings.filter((finding) => finding.kind === group.kind && finding.severity === group.severity)}
                      defaultOpen={severity === "error"}
                      open={expandedGroups[`${group.kind}-${group.severity}`] ?? severity === "error"}
                      onToggle={() =>
                        setExpandedGroups((prev) => ({
                          ...prev,
                          [`${group.kind}-${group.severity}`]:
                            !(prev[`${group.kind}-${group.severity}`] ?? severity === "error"),
                        }))
                      }
                      onOpenDoc={(path, line) => void openVault(`knowledge/${path}`, { line })}
                      onCopyPrompt={(prompt) =>
                        void copyText(prompt).then((ok) => toast.success(ok ? "Fix prompt copied" : "Copy failed"))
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
        title={`Move ${deletePath ?? "document"} to trash?`}
        description="The file moves to vault/.trash and can be restored within 30 days from the Undo toast or `vault/.trash`."
        confirmLabel="Move to trash"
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
          {expanded ? <ChevronDown className="size-3.5 text-text-subtle" /> : <ChevronRight className="size-3.5 text-text-subtle" />}
          <span className="mono-wrap font-mono text-2xs text-text">{group.kind}</span>
          <span className="shrink-0 text-2xs text-text-subtle">{group.count}</span>
          <span className="truncate text-2xs text-text-muted">{group.message || defaultOpen}</span>
        </button>
        <Button size="sm" variant="ghost" onClick={() => onCopyPrompt(group.agent_prompt)}>
          <Copy /> Copy fix prompt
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
              <span className="mono-wrap min-w-0 flex-1 text-text">{finding.path ?? finding.collection ?? "collection"}{finding.line ? `:${finding.line}` : ""}</span>
              <span className="min-w-0 flex-[2] text-text-muted">{finding.message}</span>
            </button>
          ))}
          {findings.length > 100 ? (
            <div className="px-5 py-1.5 text-2xs text-text-subtle">+{findings.length - 100} more — use Copy fix prompt for the full list.</div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
