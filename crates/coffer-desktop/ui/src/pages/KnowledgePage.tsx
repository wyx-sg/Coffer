import { useEffect, useMemo, useState } from "react";
import { BookOpen, Copy, FileText, FolderOpen, Library, Plus, Search, Trash2 } from "lucide-react";
import { api } from "@/api";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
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
import { copyText, navigate, useApi, useFilter, useQueryState } from "@/lib/hooks";
import type {
  AgentHostStatus,
  GlobalMdStatus,
  KbCollectionSummary,
  KbLintResponse,
  KbSearchResponse,
  KnowledgeDocItem,
} from "@/types";

export function KnowledgePage({
  collection,
}: {
  collection?: string;
}) {
  if (collection) return <CollectionPage collection={collection} />;
  return <KnowledgeHome />;
}

function useOpenInEditor() {
  const { toast } = useToast();
  const status = useApi<{ home_dir: string }>("/v1/status");
  async function open(path: string) {
    const res = await api("/v1/os/open-file", {
      method: "POST",
      body: JSON.stringify({ path, reveal: false }),
    });
    if (!res.ok) {
      await copyText(path);
      toast.info("File path copied", { description: res.error?.message });
    }
  }
  return {
    open,
    home: status.data?.home_dir ?? "~/.coffer",
  };
}

function KnowledgeHome() {
  const { toast } = useToast();
  const [q, setQ] = useQueryState("q");
  const docs = useApi<{ docs: KnowledgeDocItem[] }>("/v1/knowledge");
  const collections = useApi<{ collections: KbCollectionSummary[] }>("/v1/knowledge/collections");
  const agents = useApi<{ agents: AgentHostStatus[]; global_md: GlobalMdStatus }>("/v1/agents");
  const [newOpen, setNewOpen] = useState(false);
  const [newCollection, setNewCollection] = useState("");
  const [fileName, setFileName] = useState("");
  const [title, setTitle] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [searchResult, setSearchResult] = useState<KbSearchResponse | null>(null);
  const [lintResult, setLintResult] = useState<KbLintResponse | null>(null);
  const { open, home } = useOpenInEditor();

  const allCollections = collections.data?.collections ?? [];
  const docsList = docs.data?.docs ?? [];
  const matchingCollections = useFilter(allCollections, q, (c) => [c.name, c.rules ?? "", c.visibility ?? ""]);
  const matchingDocs = useFilter(docsList, q, (d) => [d.title, d.path]);
  const globalMd = agents.data?.global_md;

  async function openGlobal() {
    if (!globalMd?.exists) {
      await copyText(`${home}/vault/instructions/`);
      toast.info("Instructions folder path copied");
      return;
    }
    await open(`${home}/vault/instructions/global.md`);
  }

  async function checkLinks() {
    const res = await api<KbLintResponse>("/v1/knowledge/lint", { method: "POST", body: "{}" });
    if (res.ok && res.data) {
      setLintResult(res.data);
      toast.success(res.data.error_count === 0 ? "No broken links" : `${res.data.error_count} broken link(s) found`);
    } else toast.error(res.error?.message ?? "Link check failed");
  }

  async function runSearch() {
    if (!searchQuery.trim()) return;
    const res = await api<KbSearchResponse>("/v1/knowledge/search", {
      method: "POST",
      body: JSON.stringify({ query: searchQuery.trim(), limit: 8 }),
    });
    if (res.ok && res.data) setSearchResult(res.data);
    else toast.error(res.error?.message ?? "Search failed");
  }

  async function createDoc() {
    const col = newCollection.trim() || "notes";
    const slug = fileName.trim().replace(/\.md$/i, "").replace(/[^A-Za-z0-9._-]/g, "-");
    if (!slug) {
      toast.error("File name is required");
      return;
    }
    const path = `${col}/${slug}.md`;
    const content = `---\ntitle: ${JSON.stringify(title.trim() || slug)}\nverified_at: ${new Date().toISOString().slice(0, 10)}\n---\n\n# ${title.trim() || slug}\n\n`;
    const res = await api("/v1/knowledge", { method: "POST", body: JSON.stringify({ path, content }) });
    if (res.ok) {
      setNewOpen(false);
      setNewCollection("");
      setFileName("");
      setTitle("");
      toast.success("Document created");
      await docs.reload();
      await collections.reload();
      await open(`${home}/vault/knowledge/${path}`);
    } else toast.error(res.error?.message ?? "Create failed", { description: res.error?.next_action });
  }

  const findings = lintResult?.findings ?? [];
  return (
    <div>
      <PageHeader
        title="Knowledge"
        subtitle="Pure Markdown collections indexed for agents; edit content in your editor or with an agent."
        actions={
          <>
            <SearchField value={q} onChange={setQ} placeholder="Search knowledge…" />
            <Button size="sm" onClick={() => setNewOpen(true)}><Plus /> New document</Button>
            <Button size="sm" variant="outline" onClick={() => setSearchOpen(true)}><Search /> Test search</Button>
            <Button size="sm" variant="outline" onClick={() => void checkLinks()}>Check links</Button>
          </>
        }
      />
      <ErrorCallout error={docs.error ?? collections.error ?? agents.error} onRetry={() => void docs.reload()} />

      <div className="mb-3 grid gap-1.5">
        <div className="mb-3 rounded-xl border border-border bg-surface-raised p-4 shadow-lifted">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="flex min-w-0 items-start gap-3">
              <span className="flex size-8 shrink-0 items-center justify-center rounded-lg border border-border-subtle bg-surface-sunken"><Library className="size-4" /></span>
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <span className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">Global instructions · Always loaded</span>
                  {globalMd?.too_long ? <StatusPill tone="warn" label={`${globalMd.line_count} lines`} title="Long always-loaded instructions cost tokens every turn" /> : null}
                  {globalMd && !globalMd.exists ? <StatusPill tone="off" label="Not created" /> : null}
                </div>
                <div className="mt-1 font-mono text-xs text-text-muted">
                  {globalMd?.path || `${home}/vault/instructions/global.md`}
                  {globalMd?.exists ? ` · ${globalMd.line_count} lines` : ""}
                </div>
                <div className="mt-2 flex flex-wrap gap-1.5">
                  {(agents.data?.agents ?? []).map((agent) => (
                    <span key={agent.id} className="inline-flex items-center gap-1 rounded bg-surface-sunken px-1.5 py-0.5 text-2xs text-text-muted">
                      {agent.id}
                      <StatusPill tone={toneForStatus(agent.global_instructions_status)} label={agent.global_instructions_status} />
                    </span>
                  ))}
                </div>
                {globalMd && !globalMd.exists ? (
                  <div className="mt-2 text-xs text-text-muted">Not created yet — create global.md in your editor, then Sync.</div>
                ) : null}
                {globalMd?.warning ? <div className="mt-1 text-xs text-warning">{globalMd.warning}</div> : null}
              </div>
            </div>
            <Button size="sm" variant="outline" onClick={() => void openGlobal()}>
              <FolderOpen /> {globalMd?.exists ? "Open in editor" : "Copy instructions folder"}
            </Button>
          </div>
        </div>
        {findings.length > 0 ? (
          <div className="rounded-xl border border-danger/30 bg-danger-soft p-3 text-xs text-danger">
            <div className="mb-1 font-label">{findings.filter((f) => f.severity === "error").length} broken link(s) found</div>
            {findings.slice(0, 6).map((finding, index) => (
              <div key={index} className="truncate">· {finding.path ?? finding.collection ?? "doc"}: {finding.message}</div>
            ))}
          </div>
        ) : null}
      </div>

      {docs.loading && !docs.data ? <SkeletonCards count={4} /> : null}
      <div className="mb-2 mt-5 flex items-center justify-between">
        <div className="text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
          Collections · {matchingCollections.length}
        </div>
        <Button size="sm" variant="ghost" onClick={() => void copyText(`Help me tidy my Coffer knowledge collections under ${home}/vault/knowledge: summarize stale docs, fix broken internal links and keep each README frontmatter accurate.`).then((ok) => toast.success(ok ? "Tidy prompt copied" : "Copy failed"))}>
          <Copy /> Copy tidy prompt
        </Button>
      </div>
      <EntityGrid>
        {matchingCollections.map((col) => {
          const broken = findings.filter((f) => f.collection === col.name && f.severity === "error").length;
          return (
            <EntityCard
              key={col.name}
              icon={<BookOpen className="size-4" />}
              title={col.name}
              subtitle={`vault/knowledge/${col.name}`}
              pill={<StatusPill tone={broken ? "error" : "ok"} label={broken ? `${broken} broken links` : "OK"} />}
              rows={[
                { label: "Docs", value: String(col.doc_count) },
                { label: "Visibility", value: col.visibility ?? (col.private_for_group ? "private" : "shared") },
                { label: "Stale after", value: col.stale_days ? `${col.stale_days}d` : "—" },
                { label: "Group chat", value: col.allow_group_chat === false || col.private_for_group ? "Off" : "On" },
              ]}
              onClick={() => navigate(`/knowledge/c/${encodeURIComponent(col.name)}`)}
            />
          );
        })}
        {matchingCollections.length === 0 && q ? (
          <EmptyState className="entity-grid-span" title={`No collections match "${q}"`} action={<Button size="sm" onClick={() => setQ("")}>Clear search</Button>} />
        ) : null}
        {allCollections.length === 0 && !collections.loading ? (
          <EmptyState
            className="entity-grid-span"
            icon={<BookOpen className="size-5" />}
            title="No knowledge collections"
            description="Create a Markdown file under vault/knowledge/<collection>/ or ask an agent to organize your notes."
            action={<Button size="sm" onClick={() => setNewOpen(true)}><Plus /> New document</Button>}
          />
        ) : null}
      </EntityGrid>

      {q && matchingDocs.length > 0 ? (
        <>
          <div className="mb-2 mt-6 text-2xs font-label uppercase tracking-[0.08em] text-text-subtle">
            Documents · {matchingDocs.length}
          </div>
          <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
            {matchingDocs.slice(0, 30).map((doc) => {
              const col = doc.path.split("/")[0] ?? "";
              return (
                <button
                  type="button"
                  key={doc.path}
                  onClick={() => void open(`${home}/vault/knowledge/${doc.path}`)}
                  className="flex w-full items-center gap-3 border-b border-border-subtle px-3 py-2 text-left text-xs last:border-0 hover:bg-surface-hover"
                >
                  <FileText className="size-3.5 shrink-0 text-text-subtle" />
                  <span className="w-[220px] shrink-0 truncate font-label">{doc.title}</span>
                  <span className="truncate text-text-muted">{col}</span>
                  <span className="mono-wrap ml-auto truncate text-2xs text-text-subtle">{doc.path}</span>
                </button>
              );
            })}
          </div>
        </>
      ) : null}

      <Dialog open={newOpen} onOpenChange={setNewOpen}>
        <DialogContent className="max-w-[480px]">
          <DialogHeader><DialogTitle>New knowledge document</DialogTitle></DialogHeader>
          <div className="grid gap-3">
            <FormRow label="Collection">
              <Input value={newCollection} onChange={(e) => setNewCollection(e.target.value)} placeholder="runbooks" list="kb-collections" />
              <datalist id="kb-collections">{allCollections.map((c) => <option key={c.name} value={c.name} />)}</datalist>
            </FormRow>
            <FormRow label="File name"><Input value={fileName} onChange={(e) => setFileName(e.target.value)} placeholder="deploy-checklist" /></FormRow>
            <FormRow label="Title"><Input value={title} onChange={(e) => setTitle(e.target.value)} placeholder="Deploy checklist" /></FormRow>
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setNewOpen(false)}>Cancel</Button>
            <Button onClick={() => void createDoc()}>Create & open</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={searchOpen} onOpenChange={setSearchOpen}>
        <DialogContent className="max-w-[620px] max-h-[80vh] overflow-y-auto">
          <DialogHeader><DialogTitle>Test knowledge search</DialogTitle></DialogHeader>
          <div className="flex gap-2">
            <Input value={searchQuery} onChange={(e) => setSearchQuery(e.target.value)} placeholder="query" onKeyDown={(e) => { if (e.key === "Enter") void runSearch(); }} />
            <Button onClick={() => void runSearch()}>Search</Button>
          </div>
          {searchResult ? (
            <div className="mt-3 grid gap-2">
              <div className="text-2xs text-text-muted">{searchResult.hits?.length ?? 0} hits · {searchResult.total_candidates} candidates</div>
              {(searchResult.hits ?? []).map((hit, index) => (
                <div key={index} className="rounded-lg border border-border px-3 py-2 text-xs">
                  <div className="font-label">{String(hit.title ?? hit.path ?? `Hit ${index + 1}`)}</div>
                  <div className="mono-wrap text-2xs text-text-muted">{String(hit.path ?? "")} {hit.collection ? `· ${hit.collection}` : ""}</div>
                  <pre className="mono-wrap mt-1 max-h-[120px] overflow-auto whitespace-pre-wrap text-2xs text-text-subtle">{JSON.stringify(hit.signals ?? hit, null, 2)}</pre>
                </div>
              ))}
            </div>
          ) : null}
          <DialogFooter><Button variant="ghost" onClick={() => setSearchOpen(false)}>Close</Button></DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function CollectionPage({ collection }: { collection: string }) {
  const { toast } = useToast();
  const [q, setQ] = useQueryState("q");
  const docs = useApi<{ docs: KnowledgeDocItem[] }>("/v1/knowledge");
  const collections = useApi<{ collections: KbCollectionSummary[] }>("/v1/knowledge/collections");
  const [deletePath, setDeletePath] = useState<string | null>(null);
  const [lintData, setLintData] = useState<KbLintResponse | null>(null);
  const { open, home } = useOpenInEditor();

  const info = collections.data?.collections.find((item) => item.name === collection);
  const collectionDocs = useMemo(
    () => (docs.data?.docs ?? []).filter((doc) => doc.path.startsWith(`${collection}/`)),
    [docs.data, collection],
  );
  const visible = useFilter(collectionDocs, q, (doc) => [doc.title, doc.path]);
  const findings = lintData?.findings?.filter((f) => f.collection === collection) ?? [];

  async function checkLinks() {
    const res = await api<KbLintResponse>("/v1/knowledge/lint", {
      method: "POST",
      body: JSON.stringify({ collection }),
    });
    if (res.ok && res.data) {
      setLintData(res.data);
      toast.success(res.data.error_count === 0 ? "No broken links" : `${res.data.error_count} broken link(s) found`);
    } else toast.error(res.error?.message ?? "Link check failed");
  }

  async function deleteDoc() {
    if (!deletePath) return;
    const res = await api(`/v1/knowledge?path=${encodeURIComponent(deletePath)}`, { method: "DELETE" });
    if (res.ok) {
      toast.success("Document deleted");
      setDeletePath(null);
      await docs.reload();
    } else toast.error(res.error?.message ?? "Delete failed");
  }

  return (
    <div>
      <DetailHeader
        icon={<BookOpen className="size-4" />}
        title={collection}
        subtitle={`vault/knowledge/${collection}`}
        pill={<StatusPill tone={findings.length ? "error" : "ok"} label={findings.length ? `${findings.length} broken links` : "OK"} />}
        onBack={() => navigate("/knowledge")}
        actions={
          <>
            <SearchField value={q} onChange={setQ} placeholder="Filter documents…" />
            <Button size="sm" variant="outline" onClick={() => void checkLinks()}>Check links</Button>
            <Button size="sm" variant="ghost" onClick={() => void copyText(`Help me open and tidy the Coffer knowledge collection "${collection}" under ${home}/vault/knowledge/${collection}: fix stale docs and broken links.`).then((ok) => toast.success(ok ? "Tidy prompt copied" : "Copy failed"))}><Copy /> Copy tidy prompt</Button>
          </>
        }
      />
      <ErrorCallout error={docs.error ?? collections.error} onRetry={() => void docs.reload()} />
      {info ? (
        <DetailSection title="Rules (from README frontmatter)">
          <div className="grid gap-2 rounded-xl border border-border bg-surface-raised p-3 text-xs sm:grid-cols-3">
            <div><span className="text-text-subtle">Entry</span><div className="font-mono">{info.entry ?? "—"}</div></div>
            <div><span className="text-text-subtle">Uploads</span><div className="font-mono">{info.uploads || "—"}</div></div>
            <div><span className="text-text-subtle">Stale after</span><div>{info.stale_days ? `${info.stale_days} days` : "—"}</div></div>
            <div><span className="text-text-subtle">Visibility</span><div>{info.visibility ?? (info.private_for_group ? "private" : "shared")}</div></div>
            <div><span className="text-text-subtle">Group chat</span><div>{info.allow_group_chat === false || info.private_for_group ? "Off" : "On"}</div></div>
            <div><span className="text-text-subtle">Documents</span><div>{collectionDocs.length}</div></div>
            {info.rules ? <div className="sm:col-span-3"><span className="text-text-subtle">Rules note</span><div className="mt-0.5 whitespace-pre-wrap text-text-muted">{info.rules}</div></div> : null}
          </div>
        </DetailSection>
      ) : null}
      <DetailSection title={`Documents · ${visible.length}`}>
        <div className="overflow-hidden rounded-xl border border-border bg-surface-raised">
          {visible.map((doc) => (
            <div key={doc.path} className="flex items-center gap-2 border-b border-border-subtle px-3 py-2 last:border-0">
              <button
                type="button"
                onClick={() => void open(`${home}/vault/knowledge/${doc.path}`)}
                className="flex min-w-0 flex-1 items-center gap-3 text-left"
              >
                <FileText className="size-3.5 shrink-0 text-text-subtle" />
                <span className="w-[240px] shrink-0 truncate text-xs font-label">{doc.title}</span>
                <span className="mono-wrap truncate text-xs text-text-muted">{doc.path}</span>
              </button>
              <PathLine value={`${home}/vault/knowledge/${doc.path}`} className="max-w-[160px]" />
              <Button size="icon-sm" variant="ghost" aria-label={`Delete ${doc.path}`} onClick={() => setDeletePath(doc.path)}>
                <Trash2 />
              </Button>
            </div>
          ))}
          {visible.length === 0 ? (
            <div className="px-3 py-5 text-center text-xs text-text-muted">
              {q ? `No documents match "${q}"` : "No documents in this collection yet."}
            </div>
          ) : null}
        </div>
      </DetailSection>
      <ConfirmDialog
        open={!!deletePath}
        onOpenChange={(open) => { if (!open) setDeletePath(null); }}
        title={`Delete ${deletePath ?? "document"}?`}
        description="The Markdown file is removed from the vault; recover it from vault git history or your editor backups if needed."
        confirmLabel="Delete document"
        onConfirm={() => void deleteDoc()}
      />
    </div>
  );
}

