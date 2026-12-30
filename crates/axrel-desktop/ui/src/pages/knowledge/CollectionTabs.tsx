import { Copy, FileText, Folder, Trash2 } from "lucide-react";
import { tr } from "@/i18n";
import { useToast } from "@/components/ui/toast";
import { Button } from "@/components/ui/button";
import { ErrorCallout, StatusPill } from "@/components/AppUi";
import { copyText, formatRelative } from "@/lib/hooks";
import type { AgentError, KbLintFinding, KbLintGroup, KbLintResponse, KnowledgeDocItem } from "@/types";
import { ProblemGroup, docIcon, roleLabel, verificationPill } from "./helpers";

export function CollectionDocsTab({
  collection,
  folders,
  folder,
  setFolder,
  docItems,
  visibleDocs,
  lintLoading,
  q,
  statusFilter,
  typeFilter,
  setQ,
  setStatusFilter,
  setTypeFilter,
  setDeletePath,
  setNewDocOpen,
  openVault,
}: {
  collection: string;
  folders: [string, number][];
  folder: string;
  setFolder: (v: string) => void;
  docItems: KnowledgeDocItem[];
  visibleDocs: KnowledgeDocItem[];
  lintLoading: boolean;
  q: string;
  statusFilter: string;
  typeFilter: string;
  setQ: (v: string) => void;
  setStatusFilter: (v: string) => void;
  setTypeFilter: (v: string) => void;
  setDeletePath: (v: string | null) => void;
  setNewDocOpen: (v: boolean) => void;
  openVault: (vaultRel: string, options?: { line?: number | null; reveal?: boolean }) => Promise<void>;
}) {
  return (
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
  );
}

export function CollectionSourcesTab({
  sourceItems,
  visibleSources,
  uncitedOnly,
  setUncitedOnly,
  openVault,
}: {
  sourceItems: KnowledgeDocItem[];
  visibleSources: KnowledgeDocItem[];
  uncitedOnly: boolean;
  setUncitedOnly: (v: boolean) => void;
  openVault: (vaultRel: string, options?: { line?: number | null; reveal?: boolean }) => Promise<void>;
}) {
  return (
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
            <span className="hidden max-w-[220px] truncate text-2xs text-text-muted sm:block">{doc.origin ?? "—"}</span>
            <span className="w-[86px] shrink-0 text-right text-2xs text-text-subtle">{doc.retrieved_at ?? "—"}</span>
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
  );
}

export function CollectionProblemsTab({
  collection,
  lintError,
  lintLoading,
  lintData,
  errorCount,
  warningCount,
  groups,
  findings,
  expandedGroups,
  setExpandedGroups,
  runLint,
  openVault,
}: {
  collection: string;
  lintError: AgentError | null;
  lintLoading: boolean;
  lintData: KbLintResponse | null;
  errorCount: number;
  warningCount: number;
  groups: KbLintGroup[];
  findings: KbLintFinding[];
  expandedGroups: Record<string, boolean>;
  setExpandedGroups: (fn: (prev: Record<string, boolean>) => Record<string, boolean>) => void;
  runLint: () => Promise<void>;
  openVault: (vaultRel: string, options?: { line?: number | null; reveal?: boolean }) => Promise<void>;
}) {
  const { toast } = useToast();
  return (
    <div>
      {lintError ? <ErrorCallout error={lintError} title={tr("Lint failed")} onRetry={() => void runLint()} /> : null}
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
              ).then((ok) => (ok ? toast.success(tr("Fix prompt copied")) : toast.error(tr("Copy failed"))))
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
                      ok ? toast.success(tr("Fix prompt copied")) : toast.error(tr("Copy failed")),
                    )
                  }
                />
              ))}
            </div>
          );
        })}
      </div>
    </div>
  );
}
