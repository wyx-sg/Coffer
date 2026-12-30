import { useCallback, useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  BookOpen,
  ChevronRight,
  Copy,
  ExternalLink,
  FileText,
  Library,
  Plus,
  RefreshCw,
  Search,
} from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import {
  EmptyState,
  EntityCard,
  EntityGrid,
  ErrorCallout,
  PageHeader,
  Panel,
  SearchField,
  SkeletonCards,
  StatusPill,
} from "@/components/AppUi";
import { copyText, formatRelative, navigate, useApi, useKnowledgeChanged, useQueryState } from "@/lib/hooks";
import type { GlobalMdStatus, KbCollectionSummary, KbDocsResponse, KbLintResponse, KnowledgeDocItem } from "@/types";
import {
  GlobalInstructionsPanel,
  collectionPill,
  docIcon,
  groupChatLabel,
  useOpenVault,
  verificationPill,
} from "./helpers";
import { NewCollectionDialog, NewDocumentDialog, TestSearchDialog } from "./KnowledgeDialogs";

export function KnowledgeHome() {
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
    "Tidy my Axrel knowledge collections under ~/.axrel/vault/knowledge: summarize stale docs, fix broken internal links, migrate frontmatter to verified_at (YYYY-MM-DD), and keep each collection README frontmatter accurate. Finish by running `axrel kb lint --json`.";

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

      <GlobalInstructionsPanel
        globalData={globalData}
        visibleHosts={visibleHosts}
        needsSync={needsSync}
        busy={busy}
        onSync={syncToAgents}
        onCreate={createGlobal}
        onOpen={() => openVault("instructions/global.md")}
      />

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
              {lintResult.groups.length > 0 ? (
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => {
                    const targets =
                      lintResult.error_count > 0
                        ? lintResult.groups.filter((group) => group.severity === "error")
                        : lintResult.groups;
                    const text = targets.map((group) => group.agent_prompt).join("\n\n");
                    if (!text) return;
                    void copyText(text).then((ok) =>
                      ok ? toast.success(tr("Fix prompt copied")) : toast.error(tr("Copy failed")),
                    );
                  }}
                >
                  <Copy /> {tr("Copy fix prompt")}
                </Button>
              ) : null}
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
            void copyText(tidyPrompt).then((ok) =>
              ok ? toast.success(tr("Tidy prompt copied")) : toast.error(tr("Copy failed")),
            )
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
                      ok
                        ? toast.success(tr("Prompt copied — paste it into your agent"))
                        : toast.error(tr("Copy failed")),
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
