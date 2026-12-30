import { useCallback, useEffect, useMemo, useState } from "react";
import { BookOpen, Copy, ExternalLink, Plus, RefreshCw, Search } from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { ConfirmDialog, DetailHeader, ErrorCallout, InfoGrid, Panel, SearchField } from "@/components/AppUi";
import { copyText, formatRelative, navigate, useApi, useKnowledgeChanged, useQueryState } from "@/lib/hooks";
import type { KbCollectionSummary, KbDocsResponse, KbLintResponse, KnowledgeDocItem } from "@/types";
import { collectionPill, groupChatLabel, useOpenVault } from "./helpers";
import { NewDocumentDialog, TestSearchDialog } from "./KnowledgeDialogs";
import { CollectionDocsTab, CollectionProblemsTab, CollectionSourcesTab } from "./CollectionTabs";

export function CollectionPage({ collection }: { collection: string }) {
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

  const terms = useMemo(() => q.trim().toLowerCase().split(/\s+/).filter(Boolean), [q]);
  const matchesQuery = useMemo(
    () => (doc: KnowledgeDocItem) => {
      if (terms.length === 0) return true;
      const haystack = [doc.title, doc.path, doc.description ?? "", doc.aliases.join(" "), doc.type ?? ""]
        .join(" ")
        .toLowerCase();
      return terms.every((term) => haystack.includes(term));
    },
    [terms],
  );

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
  }, [docItems, matchesQuery, folder, statusFilter, typeFilter, sortBy]);

  const visibleSources = useMemo(
    () =>
      sourceItems.filter((doc) => {
        if (!matchesQuery(doc)) return false;
        if (uncitedOnly && doc.in_links.length > 0) return false;
        return true;
      }),
    [sourceItems, matchesQuery, uncitedOnly],
  );

  async function deleteDoc(): Promise<boolean> {
    if (!deletePath) return false;
    const target = deletePath;
    const res = await api<{ ok: boolean; trash_id: string }>(`/v1/knowledge?path=${encodeURIComponent(target)}`, {
      method: "DELETE",
    });
    if (res.ok && res.data) {
      setDeletePath(null);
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
      return true;
    }
    toast.error(res.error?.message ?? tr("Delete failed"), { description: res.error?.next_action });
    return false;
  }

  const tidyPrompt = `Tidy the Axrel knowledge collection "${collection}" under ~/.axrel/vault/knowledge/${collection}: fix stale docs and broken links, keep frontmatter consistent with README rules, and do not delete content. Finish by running \`axrel kb lint ${collection} --json\`.`;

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
                  ok ? toast.success(tr("Tidy prompt copied")) : toast.error(tr("Copy failed")),
                );
              }}
            >
              <Copy /> {tr("Copy tidy prompt")}
            </Button>
          </>
        }
      />
      <ErrorCallout
        error={docsApi.error ?? collections.error}
        onRetry={() => void Promise.all([docsApi.reload(), collections.reload()])}
      />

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
                  `Fix the YAML frontmatter in ~/.axrel/vault/knowledge/${collection}/README.md. Parse error: ${info.config_error}. Keep existing rules/entry/visibility keys; run \`axrel kb lint ${collection} --json\` afterwards.`,
                ).then((ok) => (ok ? toast.success(tr("Fix prompt copied")) : toast.error(tr("Copy failed"))))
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
            <Button size="sm" variant="ghost" onClick={() => setTestOpen(true)}>
              {tr("Search as agent")}
            </Button>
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
        <CollectionDocsTab
          collection={collection}
          folders={folders}
          folder={folder}
          setFolder={setFolder}
          docItems={docItems}
          visibleDocs={visibleDocs}
          lintLoading={lintLoading}
          q={q}
          statusFilter={statusFilter}
          typeFilter={typeFilter}
          setQ={setQ}
          setStatusFilter={setStatusFilter}
          setTypeFilter={setTypeFilter}
          setDeletePath={setDeletePath}
          setNewDocOpen={setNewDocOpen}
          openVault={openVault}
        />
      ) : null}
      {tab === "sources" ? (
        <CollectionSourcesTab
          sourceItems={sourceItems}
          visibleSources={visibleSources}
          uncitedOnly={uncitedOnly}
          setUncitedOnly={setUncitedOnly}
          openVault={openVault}
        />
      ) : null}
      {tab === "problems" ? (
        <CollectionProblemsTab
          collection={collection}
          lintError={lintError}
          lintLoading={lintLoading}
          lintData={lintData}
          errorCount={errorCount}
          warningCount={warningCount}
          groups={groups}
          findings={findings}
          expandedGroups={expandedGroups}
          setExpandedGroups={setExpandedGroups}
          runLint={runLint}
          openVault={openVault}
        />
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
        onConfirm={deleteDoc}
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
