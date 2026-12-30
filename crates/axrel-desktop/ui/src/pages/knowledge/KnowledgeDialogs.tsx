import { useEffect, useState } from "react";
import { Copy, ExternalLink, Search } from "lucide-react";
import { api } from "@/api";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { ErrorCallout, FormRow, StatusPill } from "@/components/AppUi";
import { copyText } from "@/lib/hooks";
import type { KbCollectionSummary, KbSearchResponse } from "@/types";
import { preferredEditor } from "./helpers";

export function NewDocumentDialog({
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

export function NewCollectionDialog({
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

export function TestSearchDialog({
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

  const cliCommand = `axrel kb search ${JSON.stringify(query.trim())}${collection ? ` --collection ${collection}` : ""}${includeSources ? " --include-sources" : ""}${simulateGroup ? " --simulate-group-turn" : ""} --json`;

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
                      ok ? toast.success(tr("CLI command copied")) : toast.error(tr("Copy failed")),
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
